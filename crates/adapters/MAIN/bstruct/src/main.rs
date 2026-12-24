//! bstruct for MXP: typed, versioned, indexed records of how to work - skills, playbooks, hooks, evals - that
//! the model loads lazily. `find` is a one-line index, `get` returns the digest and an outline and then any
//! one part on request, `put` saves a new version or imports SKILL.md folders, `rate` keeps scores and the
//! notes that explain them. One SQLite file with FTS5; no model and no network inside.

mod doc;
mod store;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rmcp::{ServerHandler, ServiceExt, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router, transport::stdio};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use store::{Hit, New, Rec, Store};

const MAX_OUT: usize = 20_000;

fn sch(s: &str) -> Arc<serde_json::Map<String, Value>> {
    Arc::new(serde_json::from_str(s).expect("static schema"))
}
fn text(s: String) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s)])
}
fn fail(s: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(s)])
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}...", s.chars().take(n).collect::<String>()) }
}

fn stars(avg: Option<f64>, votes: i64) -> String {
    avg.map(|a| format!(" *{a:.1}({votes})")).unwrap_or_default()
}

fn head(r: &Rec, avg: Option<f64>, votes: i64) -> String {
    format!("{} {} v{} p{}{}", r.name, r.kind, r.version, r.priority, stars(avg, votes))
}

#[derive(Deserialize, JsonSchema)]
struct FindArgs {
    query: Option<String>,
    kind: Option<String>,
    tag: Option<String>,
    limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
struct GetArgs {
    name: String,
    part: Option<String>,
    version: Option<i64>,
}
#[derive(Deserialize, JsonSchema)]
struct PutArgs {
    action: Option<String>,
    name: Option<String>,
    kind: Option<String>,
    about: Option<String>,
    tags: Option<String>,
    requires: Option<String>,
    priority: Option<i64>,
    body: Option<String>,
    path: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
struct RateArgs {
    name: String,
    score: Option<i64>,
    note: Option<String>,
    who: Option<String>,
}

struct Bstruct {
    db: Store,
}

/// What a record says it needs, checked now: programs on PATH and records of this store.
fn needs_line(db: &Store, requires: &str) -> Option<String> {
    let ns = doc::needs(requires);
    if ns.is_empty() {
        return None;
    }
    let (mut ok, mut bad, mut other) = (0, Vec::new(), Vec::new());
    for (opt, n) in &ns {
        let (label, good) = match n {
            doc::Need::Cmd(c) => (format!("cmd:{c}"), doc::on_path(c)),
            doc::Need::Rec(r) => (r.clone(), db.exists(r)),
            doc::Need::Other(o) => {
                other.push(o.clone());
                continue;
            }
        };
        if good {
            ok += 1;
        } else {
            bad.push(format!("{label}{}", if *opt { " (optional)" } else { "" }));
        }
    }
    let mut s = format!("requires: {ok} ok");
    if !bad.is_empty() {
        s += &format!(", missing: {}", bad.join(", "));
    }
    if !other.is_empty() {
        s += &format!(", not checked: {}", other.join(", "));
    }
    Some(s)
}

fn first_line(body: &str) -> String {
    body.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

impl Bstruct {
    /// The record `name/part` for a part given as its last word(s), or the first one whose name contains it.
    fn child(&self, name: &str, part: &str) -> Option<Rec> {
        let p = part.to_lowercase();
        let ch = self.db.children(name);
        let hit = ch.iter().find(|(n, _)| n.to_lowercase().ends_with(&format!("/{p}"))).or_else(|| ch.iter().find(|(n, _)| n.to_lowercase().contains(&p)))?;
        self.db.get(&hit.0, None)
    }

    /// One SKILL.md (or a single .md file): the record, plus a record per file in `references/`.
    fn import_one(&self, file: &Path, tally: &mut [usize; 3], log: &mut Vec<String>) {
        let Ok(raw) = std::fs::read_to_string(file) else {
            log.push(format!("skip {}: not readable text", file.display()));
            return;
        };
        let f = doc::parse_front(&raw);
        let dir_name = file.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("");
        let stem = file.file_stem().and_then(|n| n.to_str()).unwrap_or("");
        let name = if !f.name.is_empty() { f.name.clone() } else if stem.eq_ignore_ascii_case("SKILL") { dir_name.to_string() } else { stem.to_string() };
        let about = if f.about.is_empty() { first_line(&f.body) } else { f.about.clone() };
        let priority = f.priority.unwrap_or(5);
        let mut save = |n: New| match self.db.put(n) {
            Ok((_, true)) => tally[0] += 1,
            Ok((_, false)) => tally[1] += 1,
            Err(e) => {
                tally[2] += 1;
                log.push(format!("{}: {e}", file.display()));
            }
        };
        save(New { name: name.clone(), kind: "skill".into(), about, tags: f.tags.clone(), requires: f.requires.clone(), priority, body: f.body.clone() });
        let Some(parent) = file.parent() else { return };
        let Ok(rd) = std::fs::read_dir(parent.join("references")) else { return };
        let mut parts: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "md")).collect();
        parts.sort();
        for p in parts {
            let Ok(t) = std::fs::read_to_string(&p) else { continue };
            let pf = doc::parse_front(&t);
            let ps = p.file_stem().and_then(|n| n.to_str()).unwrap_or("part");
            let pabout = if pf.about.is_empty() { first_line(&pf.body) } else { pf.about.clone() };
            save(New { name: format!("{name}/{ps}"), kind: "skill".into(), about: pabout, tags: f.tags.clone(), requires: String::new(), priority: 9, body: pf.body });
        }
    }

    fn import(&self, path: &str) -> Result<String, String> {
        let p = PathBuf::from(path);
        let mut files = Vec::new();
        if p.is_file() {
            files.push(p);
        } else if p.is_dir() {
            if p.join("SKILL.md").is_file() {
                files.push(p.join("SKILL.md"));
            } else {
                let mut subs: Vec<PathBuf> = std::fs::read_dir(&p).map_err(|e| e.to_string())?.flatten().map(|e| e.path().join("SKILL.md")).filter(|f| f.is_file()).collect();
                subs.sort();
                files = subs;
            }
        } else {
            return Err(format!("{path}: no such file or folder"));
        }
        if files.is_empty() {
            return Err(format!("{path}: no SKILL.md found"));
        }
        let (mut tally, mut log) = ([0usize; 3], Vec::new());
        for f in &files {
            self.import_one(f, &mut tally, &mut log);
        }
        let mut s = format!("imported from {} file(s): {} new or changed, {} unchanged, {} refused\n", files.len(), tally[0], tally[1], tally[2]);
        for l in log.iter().take(5) {
            s += &format!("{l}\n");
        }
        Ok(s)
    }
}

#[tool_router]
impl Bstruct {
    #[tool(description = "Find skills, playbooks, hooks and evals by words, kind or tag. One line each: name kind version priority score - about. No words lists by priority. Load one with get.", input_schema = sch(r#"{"type":"object","properties":{"query":{"type":"string","description":"Words; BM25 over name, about, tags, text."},"kind":{"type":"string","description":"skill, playbook, hook or eval."},"tag":{"type":"string"},"limit":{"type":"integer","description":"Default 10."}}}"#))]
    async fn find(&self, Parameters(a): Parameters<FindArgs>) -> CallToolResult {
        let limit = a.limit.unwrap_or(10).clamp(1, 50);
        let hits: Vec<Hit> = self.db.find(a.query.as_deref().unwrap_or(""), a.kind.as_deref(), a.tag.as_deref(), limit);
        let mut s = format!("{} of {} records\n", hits.len(), self.db.count());
        for h in &hits {
            s += &format!("{} - {}\n", head(&h.rec, h.avg, h.votes), cut(&h.rec.about, 110));
        }
        if let Some(h) = hits.first() {
            s += &format!("next: get {}\n", h.rec.name);
        }
        text(s)
    }

    #[tool(description = "Load a record. Default: its digest (the text before the digest mark), what it requires and what is missing, and an outline of its parts with their sizes. part=<title words> returns that section, part=all the whole text. version=N reads an older version.", input_schema = sch(r#"{"type":"object","properties":{"name":{"type":"string"},"part":{"type":"string","description":"Words of a section title, or all."},"version":{"type":"integer"}},"required":["name"]}"#))]
    async fn get(&self, Parameters(a): Parameters<GetArgs>) -> CallToolResult {
        let Some(r) = self.db.get(&a.name, a.version) else { return fail(format!("no record {}; find lists them", a.name)) };
        let (avg, votes) = self.db.rating(&r.name);
        let mut s = head(&r, avg, votes) + &format!(" {}\n", r.ts);
        if let Some(l) = needs_line(&self.db, &r.requires) {
            s += &(l + "\n");
        }
        match a.part.as_deref() {
            Some("all") => s += &cut(&r.body, MAX_OUT),
            Some(p) => match doc::section(&r.body, p) {
                Some(t) => s += &cut(&t, MAX_OUT),
                None if self.child(&r.name, p).is_some() => {
                    let c = self.child(&r.name, p).unwrap_or(r.clone());
                    s += &format!("[{}]\n{}", c.name, cut(&c.body, MAX_OUT));
                }
                None => return fail(format!("no part with `{p}` in {}; parts: {}", r.name, doc::outline(&r.body).iter().map(|l| l.trim().split(" (").next().unwrap_or("").to_string()).collect::<Vec<_>>().join(", "))),
            },
            None => {
                s += &doc::digest(&r.body);
                s.push('\n');
                let o = doc::outline(&r.body);
                if !o.is_empty() {
                    s += &format!("--- parts, get with part=<title>:\n{}\n", o.join("\n"));
                }
                let ch = self.db.children(&r.name);
                if !ch.is_empty() {
                    s += "--- records under this one, get with part=<name>:\n";
                    for (n, about) in ch.iter().take(20) {
                        s += &format!("  {} - {}\n", n.rsplit('/').next().unwrap_or(n), cut(about, 70));
                    }
                }
                let low: Vec<_> = self.db.notes(&r.name, 8).into_iter().filter(|n| n.0 <= 2).take(3).collect();
                for (sc, who, note) in low {
                    s += &format!("--- rated {sc} by {who}: {}\n", cut(&note, 200));
                }
            }
        }
        text(s)
    }

    #[tool(description = "Save a record (action save, default): a changed text becomes a new version, the same text again changes nothing. action import: path of a SKILL.md, or a folder of skill folders; references/*.md become records name/part. action history: the versions of name. action delete: takes name out of find and get; versions stay.", input_schema = sch(r#"{"type":"object","properties":{"action":{"type":"string","description":"save, import, history or delete."},"name":{"type":"string"},"kind":{"type":"string","description":"skill (default), playbook, hook or eval."},"about":{"type":"string","description":"One line."},"tags":{"type":"string"},"requires":{"type":"string","description":"Words: cmd:x, skill:x, a record name, ? before an optional one."},"priority":{"type":"integer","description":"0 first; default 5."},"body":{"type":"string","description":"Markdown. Text before a line <!-- digest --> is what get shows first."},"path":{"type":"string","description":"import: file or folder."}}}"#))]
    async fn put(&self, Parameters(a): Parameters<PutArgs>) -> CallToolResult {
        let need = |v: &Option<String>, what: &str| v.clone().ok_or_else(|| format!("{what} is needed"));
        match a.action.as_deref().unwrap_or("save") {
            "import" => match need(&a.path, "path").and_then(|p| self.import(&p)) {
                Ok(s) => text(s),
                Err(e) => fail(e),
            },
            "history" => {
                let name = match need(&a.name, "name") {
                    Ok(n) => n,
                    Err(e) => return fail(e),
                };
                let v = self.db.versions(&name);
                if v.is_empty() {
                    return fail(format!("no record {name}"));
                }
                text(v.iter().map(|(n, ts, len, del)| format!("v{n} {ts} {len} bytes{}", if *del { " deleted" } else { "" })).collect::<Vec<_>>().join("\n") + "\n")
            }
            "delete" => match need(&a.name, "name").and_then(|n| self.db.delete(&n).map(|_| format!("deleted {n}; versions stay, `get` with version reads them\n"))) {
                Ok(s) => text(s),
                Err(e) => fail(e),
            },
            "save" => {
                let (name, body) = match (need(&a.name, "name"), need(&a.body, "body")) {
                    (Ok(n), Ok(b)) => (n, b),
                    (Err(e), _) | (_, Err(e)) => return fail(e),
                };
                let f = doc::parse_front(&body);
                let body = if f.name.is_empty() && f.about.is_empty() { body } else { f.body.clone() };
                let n = New {
                    about: a.about.clone().or(Some(f.about.clone()).filter(|s| !s.is_empty())).unwrap_or_else(|| first_line(&body)),
                    kind: a.kind.clone().unwrap_or_else(|| "skill".into()),
                    tags: doc::plain_tags(&a.tags.clone().unwrap_or(f.tags.clone())),
                    requires: a.requires.clone().unwrap_or(f.requires.clone()),
                    priority: a.priority.or(f.priority).unwrap_or(5),
                    name: name.clone(),
                    body,
                };
                match self.db.put(n) {
                    Ok((v, true)) => text(format!("saved {name} v{v}\n")),
                    Ok((v, false)) => text(format!("{name} v{v} unchanged\n")),
                    Err(e) => fail(e),
                }
            }
            x => fail(format!("action: save, import, history or delete, not {x}")),
        }
    }

    #[tool(description = "Score a record 1..5 after using it, with a note saying why (a low score with a note is shown by get). Without score: the average and the latest notes. find moves well-rated records up.", input_schema = sch(r#"{"type":"object","properties":{"name":{"type":"string"},"score":{"type":"integer","description":"1..5."},"note":{"type":"string"},"who":{"type":"string","description":"model or user (default model)."}},"required":["name"]}"#))]
    async fn rate(&self, Parameters(a): Parameters<RateArgs>) -> CallToolResult {
        if let Some(sc) = a.score {
            return match self.db.rate(&a.name, sc, a.note.as_deref().unwrap_or(""), a.who.as_deref().unwrap_or("model")) {
                Ok(()) => {
                    let (avg, votes) = self.db.rating(&a.name);
                    text(format!("rated {}{}\n", a.name, stars(avg, votes)))
                }
                Err(e) => fail(e),
            };
        }
        if !self.db.exists(&a.name) {
            return fail(format!("no record {}", a.name));
        }
        let (avg, votes) = self.db.rating(&a.name);
        let mut s = format!("{}{}\n", a.name, if votes == 0 { " not rated".into() } else { stars(avg, votes) });
        for (sc, who, note) in self.db.notes(&a.name, 5) {
            s += &format!("{sc} {who}: {}\n", cut(&note, 200));
        }
        text(s)
    }
}

#[tool_handler(name = "bstruct", version = "0.0.1", instructions = "Skills, playbooks, hooks and evals as versioned records: find, then get (digest and outline first, then one part), put to save or import, rate after use.")]
impl ServerHandler for Bstruct {}

fn db_path() -> PathBuf {
    if let Some(p) = std::env::var_os("MXP_BSTRUCT_DIR") {
        return PathBuf::from(p).join("bstruct.db");
    }
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).unwrap_or_default().join("mxp/bstruct/bstruct.db")
}

#[tokio::main(worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    Bstruct { db: Store::open(&db_path())? }.serve(stdio()).await?.waiting().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b() -> Bstruct {
        Bstruct { db: Store::open(Path::new(":memory:")).unwrap() }
    }
    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bstruct-test-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn import_reads_skill_folders_and_their_references() {
        let root = dir("import");
        let s = root.join("code");
        std::fs::create_dir_all(s.join("references")).unwrap();
        std::fs::write(s.join("SKILL.md"), "---\nname: code\ndescription: Say less.\nmetadata:\n  priority: \"0\"\n  tags: \"#dev\"\n  requires: \"?cmd:no-such-program-xyz skill:rules\"\n---\n\n# code\n\nDigest text.\n\n<!-- digest -->\n\n## Parts\n").unwrap();
        std::fs::write(s.join("references/debug.md"), "# Debug\n\nStart from the log.\n").unwrap();
        let x = b();
        let out = x.import(root.to_str().unwrap()).unwrap();
        assert!(out.contains("2 new or changed"), "{out}");
        let again = x.import(root.to_str().unwrap()).unwrap();
        assert!(again.contains("0 new or changed, 2 unchanged"), "{again}");
        let r = x.db.get("code", None).unwrap();
        assert_eq!((r.priority, r.tags.as_str()), (0, "dev"));
        assert_eq!(x.db.get("code/debug", None).unwrap().about, "Debug");
        assert_eq!(x.db.children("code").len(), 1);
        assert_eq!(x.child("code", "debug").unwrap().name, "code/debug");
        assert!(x.child("code", "nothing").is_none());
        let line = needs_line(&x.db, &r.requires).unwrap();
        assert!(line.contains("missing: cmd:no-such-program-xyz (optional), rules"), "{line}");
        assert!(x.import("/no/such/path").is_err());
    }

    #[test]
    fn save_takes_frontmatter_from_the_body_when_there_is_no_argument() {
        let x = b();
        let t = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let r = t.block_on(x.put(Parameters(PutArgs { action: None, name: Some("k".into()), kind: Some("playbook".into()), about: None, tags: None, requires: None, priority: None, body: Some("---\ndescription: From front.\nmetadata:\n  tags: \"#a #b\"\n---\n# k\ntext".into()), path: None })));
        assert_eq!(r.is_error, Some(false));
        let k = x.db.get("k", None).unwrap();
        assert_eq!((k.about.as_str(), k.tags.as_str(), k.kind.as_str()), ("From front.", "a b", "playbook"));
        assert!(!k.body.contains("description:"));
    }
}
