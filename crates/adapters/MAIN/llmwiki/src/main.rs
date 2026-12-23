//! llmwiki for MXP: a wiki of Markdown files that the model keeps up to date (Karpathy's "LLM wiki" pattern).
//! The model reads sources once, writes and links pages, and later answers from the pages instead of
//! re-reading the sources. This server holds no model: it stores sources, writes pages, keeps the index and
//! log, searches, and lints (broken links, orphans, pages without sources, sources nobody cites).
//! Layout, one folder per wiki under $MXP_WIKI_DIR (default ~/.local/share/mxp/wiki):
//!   raw/<id>.md     sources as ingested, never edited
//!   pages/<name>.md the wiki; `[[name]]` or `[[name|text]]` links; frontmatter `sources: id, id`
//!   index.md        one line per page, rebuilt on every write
//!   log.md          what was ingested and written, newest last

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use rmcp::{ServerHandler, ServiceExt, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router, transport::stdio};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct IngestArgs {
    /// A file path to store as a source, or the source text itself (anything with a newline, or not an existing file).
    source: String,
    /// Short title of the source, used in the log and the id's listing.
    title: Option<String>,
    /// Wiki name (default `default`).
    wiki: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct WriteArgs {
    /// Page name: letters, digits, `-`, `_`, `.`, and `/` for folders (`rust/ownership`). The first `# ` heading is its title.
    page: String,
    /// The whole page in Markdown. Link other pages as `[[name]]`. Do not write the frontmatter, `sources` adds it.
    content: String,
    /// Ids of the raw sources this page rests on (from `ingest`). A page without sources is flagged by `lint`.
    sources: Option<Vec<String>>,
    wiki: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ReadArgs {
    /// A page name, or `index` / `log`, or `raw/<id>` for a source.
    page: String,
    wiki: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SearchArgs {
    /// Words to look for; a page scores for every word, titles count five times.
    query: String,
    /// How many pages to return (default 8).
    limit: Option<usize>,
    wiki: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct WikiArg {
    /// Wiki name (default `default`).
    wiki: Option<String>,
}

struct Wiki {
    root: PathBuf,
}

fn text(s: impl ToString) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s.to_string())])
}
fn fail(s: impl ToString) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(s.to_string())])
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325u64, |h, x| (h ^ *x as u64).wrapping_mul(0x100000001b3))
}

fn today() -> String {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86400).unwrap_or(0) as i64;
    let z = d + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", yoe + era * 400 + (m <= 2) as i64, m, day)
}

fn clip(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n { s } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

fn good_name(n: &str) -> bool {
    !n.is_empty() && !n.starts_with('/') && !n.ends_with('/') && !n.contains("..") && !n.contains("//") && n.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

/// (sources from the frontmatter, body)
fn split(page: &str) -> (Vec<String>, &str) {
    if let Some(rest) = page.strip_prefix("---\n") && let Some(end) = rest.find("\n---\n") {
        let src = rest[..end].lines().find_map(|l| l.strip_prefix("sources:")).map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
        return (src, &rest[end + 5..]);
    }
    (vec![], page)
}

fn links(body: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = body;
    while let Some(i) = rest.find("[[") {
        rest = &rest[i + 2..];
        let Some(j) = rest.find("]]") else { break };
        let t = rest[..j].split('|').next().unwrap_or("").trim().trim_end_matches(".md");
        if !t.is_empty() && !t.contains('\n') {
            out.push(t.to_string());
        }
        rest = &rest[j + 2..];
    }
    out
}

fn title(name: &str, body: &str) -> String {
    body.lines().find_map(|l| l.strip_prefix("# ")).map(|t| t.trim().to_string()).unwrap_or_else(|| name.to_string())
}

fn walk(dir: &Path, base: &Path, out: &mut BTreeMap<String, PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, base, out);
        } else if p.extension().is_some_and(|x| x == "md") && let Ok(r) = p.strip_prefix(base) {
            out.insert(r.with_extension("").to_string_lossy().to_string(), p);
        }
    }
}

impl Wiki {
    fn dir(&self, w: &Option<String>) -> Result<PathBuf, String> {
        let n = w.as_deref().unwrap_or("default");
        if !good_name(n) || n.contains('/') {
            return Err(format!("bad wiki name {n:?}"));
        }
        Ok(self.root.join(n))
    }

    fn pages(&self, d: &Path) -> BTreeMap<String, PathBuf> {
        let mut m = BTreeMap::new();
        walk(&d.join("pages"), &d.join("pages"), &mut m);
        m
    }

    fn log(&self, d: &Path, line: &str) {
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(d.join("log.md")) {
            let _ = writeln!(f, "- {} {line}", today());
        }
    }

    fn reindex(&self, d: &Path) {
        let mut s = String::from("# Index\n\n");
        for (n, p) in self.pages(d) {
            let raw = fs::read_to_string(&p).unwrap_or_default();
            let (_, body) = split(&raw);
            let sum = body.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("");
            s.push_str(&format!("- [[{n}]] {}: {}\n", title(&n, body), clip(sum, 110)));
        }
        let _ = fs::write(d.join("index.md"), s);
    }
}

#[tool_router]
impl Wiki {
    #[tool(description = "Store a source (a file, or pasted text) in the wiki's raw/ folder, unchanged, and return its id plus the pages that already mention its title words, so you know what to update. Convert PDFs and web pages to Markdown first (markitdown). After this, write or update the pages that the source changes with `write`, citing the id.")]
    async fn ingest(&self, Parameters(a): Parameters<IngestArgs>) -> CallToolResult {
        let d = match self.dir(&a.wiki) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        let body = if !a.source.contains('\n') && Path::new(&a.source).is_file() {
            match fs::read_to_string(&a.source) {
                Ok(t) => t,
                Err(e) => return fail(format!("{}: {e}", a.source)),
            }
        } else {
            a.source.clone()
        };
        if body.trim().is_empty() {
            return fail("empty source");
        }
        let id = format!("{:08x}", fnv(body.as_bytes()) as u32);
        let ttl = a.title.clone().unwrap_or_else(|| title(&id, &body));
        let p = d.join("raw").join(format!("{id}.md"));
        let known = p.exists();
        if !known && let Err(e) = fs::create_dir_all(d.join("raw")).and_then(|_| fs::write(&p, &body)) {
            return fail(e);
        }
        if !known {
            self.log(&d, &format!("ingest {id} {}", clip(&ttl, 80)));
        }
        let terms: Vec<String> = ttl.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3).map(String::from).collect();
        let hits: Vec<String> = self.pages(&d).into_iter().filter(|(n, p)| {
            let t = format!("{n} {}", fs::read_to_string(p).unwrap_or_default()).to_lowercase();
            terms.iter().any(|w| t.contains(w))
        }).map(|(n, _)| n).take(12).collect();
        text(format!("{} {id} ({} bytes, {})\npages that mention it: {}", if known { "already stored:" } else { "stored" }, body.len(), clip(&ttl, 60), if hits.is_empty() { "none".into() } else { hits.join(", ") }))
    }

    #[tool(description = "Create or replace a wiki page, with the ids of the sources it rests on. Rebuilds index.md and appends to log.md. Link related pages as [[name]]; one topic per page; prefer updating a page to making a near copy.")]
    async fn write(&self, Parameters(a): Parameters<WriteArgs>) -> CallToolResult {
        let d = match self.dir(&a.wiki) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        if !good_name(&a.page) || matches!(a.page.as_str(), "index" | "log") {
            return fail(format!("bad page name {:?}", a.page));
        }
        let (_, body) = split(&a.content);
        let src = a.sources.unwrap_or_default();
        let mut missing = vec![];
        for s in &src {
            if !d.join("raw").join(format!("{s}.md")).is_file() {
                missing.push(s.clone());
            }
        }
        if !missing.is_empty() {
            return fail(format!("no such source: {}", missing.join(", ")));
        }
        let p = d.join("pages").join(format!("{}.md", a.page));
        let existed = p.exists();
        let full = if src.is_empty() { body.to_string() } else { format!("---\nsources: {}\n---\n{body}", src.join(", ")) };
        if let Err(e) = p.parent().map(fs::create_dir_all).transpose().and_then(|_| fs::write(&p, &full)) {
            return fail(e);
        }
        self.log(&d, &format!("{} {}", if existed { "update" } else { "page" }, a.page));
        self.reindex(&d);
        let all = self.pages(&d);
        let dead: Vec<String> = links(body).into_iter().filter(|l| !all.contains_key(l)).collect();
        text(format!("{} {} ({} bytes){}", if existed { "updated" } else { "created" }, a.page, full.len(), if dead.is_empty() { String::new() } else { format!("\nlinks to pages that do not exist yet: {}", dead.join(", ")) }))
    }

    #[tool(description = "Read a page. `index` lists every page with a one-line summary (read it first to find pages), `log` is the history, `raw/<id>` a stored source.")]
    async fn read(&self, Parameters(a): Parameters<ReadArgs>) -> CallToolResult {
        let d = match self.dir(&a.wiki) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        if !good_name(&a.page) {
            return fail(format!("bad page name {:?}", a.page));
        }
        let p = match a.page.as_str() {
            "index" | "log" => d.join(format!("{}.md", a.page)),
            n if n.starts_with("raw/") => d.join(format!("{n}.md")),
            n => d.join("pages").join(format!("{n}.md")),
        };
        match fs::read_to_string(&p) {
            Ok(t) => text(t),
            Err(_) => fail(format!("no page {:?} (see `index`)", a.page)),
        }
    }

    #[tool(description = "Search the pages: ranked by how often the words occur, titles count more. Returns page, score and the first matching line. Use it before writing, to find the page to update instead of adding a copy.")]
    async fn search(&self, Parameters(a): Parameters<SearchArgs>) -> CallToolResult {
        let d = match self.dir(&a.wiki) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        let q = a.query.to_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();
        if terms.is_empty() {
            return fail("empty query");
        }
        let mut hits: Vec<(usize, String, String)> = vec![];
        for (n, p) in self.pages(&d) {
            let raw = fs::read_to_string(&p).unwrap_or_default();
            let (_, body) = split(&raw);
            let low = body.to_lowercase();
            let t = format!("{n} {}", title(&n, body)).to_lowercase();
            let score: usize = terms.iter().map(|w| low.matches(w).count() + 5 * t.matches(w).count()).sum();
            if score > 0 {
                let line = body.lines().find(|l| terms.iter().any(|w| l.to_lowercase().contains(w))).unwrap_or("");
                hits.push((score, n, clip(line, 120)));
            }
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        if hits.is_empty() {
            return text("no page matches");
        }
        text(hits.into_iter().take(a.limit.unwrap_or(8).max(1)).map(|(s, n, l)| format!("{n}\t{s}\t{l}")).collect::<Vec<_>>().join("\n"))
    }

    #[tool(description = "Check the wiki: links to pages that do not exist, pages nothing links to (orphans), pages with no sources, and sources no page cites. Run it after a batch of writes and fix what it lists.")]
    async fn lint(&self, Parameters(a): Parameters<WikiArg>) -> CallToolResult {
        let d = match self.dir(&a.wiki) {
            Ok(d) => d,
            Err(e) => return fail(e),
        };
        let pages = self.pages(&d);
        let (mut broken, mut inbound, mut nosrc, mut cited) = (vec![], BTreeSet::new(), vec![], BTreeSet::new());
        for (n, p) in &pages {
            let raw = fs::read_to_string(p).unwrap_or_default();
            let (src, body) = split(&raw);
            if src.is_empty() {
                nosrc.push(n.clone());
            }
            cited.extend(src);
            for l in links(body) {
                if pages.contains_key(&l) {
                    if &l != n {
                        inbound.insert(l);
                    }
                } else {
                    broken.push(format!("{n} -> {l}"));
                }
            }
        }
        let orphans: Vec<&String> = pages.keys().filter(|n| !inbound.contains(*n)).collect();
        let mut raws = BTreeMap::new();
        walk(&d.join("raw"), &d.join("raw"), &mut raws);
        let uncited: Vec<&String> = raws.keys().filter(|r| !cited.contains(*r)).collect();
        let sect = |t: &str, v: Vec<String>| if v.is_empty() { String::new() } else { format!("{t} ({}):\n  {}\n", v.len(), v.join("\n  ")) };
        let out = [
            sect("broken links", broken),
            sect("orphans, nothing links here", orphans.into_iter().cloned().collect()),
            sect("pages without sources", nosrc),
            sect("sources no page cites", uncited.into_iter().cloned().collect()),
        ].concat();
        text(if out.is_empty() { format!("clean: {} pages, {} sources", pages.len(), raws.len()) } else { out })
    }
}

#[tool_handler(name = "llmwiki", version = "0.0.1", instructions = "A wiki of Markdown pages you keep up to date: ingest a source, write pages that cite it, search before writing, lint after.")]
impl ServerHandler for Wiki {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let root = std::env::var_os("MXP_WIKI_DIR").map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).unwrap_or_default().join("mxp/wiki")
    });
    Wiki { root }.serve(stdio()).await?.waiting().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_links_and_names() {
        let (s, b) = split("---\nsources: a1, b2\n---\n# T\nsee [[x/y|why]] and [[z.md]]");
        assert_eq!(s, ["a1", "b2"]);
        assert_eq!(links(b), ["x/y", "z"]);
        assert_eq!(title("n", b), "T");
        assert!(good_name("rust/ownership") && !good_name("../x") && !good_name("/x") && !good_name("a//b"));
        assert_eq!(today().len(), 10);
    }
}
