//! refs for MXP: lookups in outside references. Two tools talk to Context7 (current library docs), one is SPDX license data (src/license.rs).
//! Context7: current library docs from the hosted Context7 API (https://context7.com).
//! Only the client is open source upstream; the index, parsing and ranking run on their servers, so this
//! is a thin client of two GET endpoints (`/v2/libs/search`, `/v2/context`) and nothing is indexed locally.
//! The query text leaves the machine. `CONTEXT7_API_KEY` raises the rate limit, `CONTEXT7_API_URL` points
//! at another compatible API. The HTTP is done by `curl` (no TLS stack in the build).
//! Long answers keep head and tail and the whole goes to a file.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rmcp::{ServerHandler, ServiceExt, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router, transport::stdio};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio::process::Command;

mod license;

#[derive(Deserialize, JsonSchema)]
struct ResolveArgs {
    /// The library name to look for, as people write it: `react`, `next.js`, `tokio`.
    name: String,
    /// What you want to do with it. It ranks the matches, so give the task, not the name again.
    query: String,
}

#[derive(Deserialize, JsonSchema)]
struct DocsArgs {
    /// Context7 library id from `resolve`, like `/vercel/next.js` or `/vercel/next.js/v14.3.0`.
    library_id: String,
    /// One question or topic. Narrow beats broad: `how to set up auth with JWT`, not `auth`.
    query: String,
    /// Programming language, to rank code examples in it first.
    language: Option<String>,
    /// Library version, when it is not the latest.
    version: Option<String>,
    /// Size limit of the reply in bytes (default 20000): longer text keeps head and tail, the whole goes to a file.
    max: Option<usize>,
}

struct Refs {
    dir: PathBuf,
}

fn text(s: impl ToString) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s.to_string())])
}
fn fail(s: impl ToString) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(s.to_string())])
}

/// GET base/path with the query pairs; the body, or the reason it failed.
async fn get(path: &str, q: &[(&str, &str)]) -> Result<String, String> {
    let base = std::env::var("CONTEXT7_API_URL").unwrap_or_else(|_| "https://context7.com/api".into());
    let mut c = Command::new("curl");
    c.args(["-sS", "-G", "--fail-with-body", "-m", "40", "-H", "X-Context7-Source: mxp"]);
    if let Ok(k) = std::env::var("CONTEXT7_API_KEY") {
        if !k.is_empty() {
            c.arg("-H").arg(format!("Authorization: Bearer {k}"));
        }
    }
    for (k, v) in q {
        c.arg("--data-urlencode").arg(format!("{k}={v}"));
    }
    c.arg(format!("{}{path}", base.trim_end_matches('/')));
    c.kill_on_drop(true).stdin(std::process::Stdio::null());
    let o = match tokio::time::timeout(Duration::from_secs(45), c.output()).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Err(format!("could not start curl: {e}")),
        Err(_) => return Err("context7 did not answer in 45 s".into()),
    };
    let body = String::from_utf8_lossy(&o.stdout).to_string();
    if o.status.success() {
        return Ok(body);
    }
    let why = if body.trim().is_empty() { String::from_utf8_lossy(&o.stderr).trim().to_string() } else { body.chars().take(400).collect() };
    Err(format!("context7: {why}"))
}

fn cut(full: &str, max: usize, dir: &Path) -> String {
    if full.len() <= max {
        return full.to_string();
    }
    let fix = |mut i: usize, up: bool| {
        while !full.is_char_boundary(i) {
            if up { i += 1 } else { i -= 1 }
        }
        i
    };
    let h = fix(max * 6 / 10, false);
    let t = fix(full.len() - (max - max * 6 / 10), true);
    let id = full.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let p = dir.join(format!("{id:016x}.md"));
    let note = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&p, full)).map(|_| format!(", all of it in {}", p.display())).unwrap_or_default();
    format!("{}\n\n... {} bytes cut{note} ...\n\n{}", &full[..h], t - h, &full[t..])
}

fn clip(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n { s } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

#[tool_router]
impl Refs {
    #[tool(description = "Find the Context7 id of a library, to pass to `docs`. Returns one line per match: id, title, snippets, trust and benchmark score, description. Pick by name match, then more snippets and higher scores. The query text is sent to context7.com.")]
    async fn resolve(&self, Parameters(a): Parameters<ResolveArgs>) -> CallToolResult {
        let body = match get("/v2/libs/search", &[("libraryName", &a.name), ("query", &a.query)]).await {
            Ok(b) => b,
            Err(e) => return fail(e),
        };
        let v: serde_json::Value = match serde_json::from_str(&body) {
            Ok(v) => v,
            Err(_) => return fail(format!("context7 sent something that is not JSON: {}", clip(&body, 200))),
        };
        if let Some(e) = v["error"].as_str() {
            return fail(format!("context7: {e}"));
        }
        let Some(rs) = v["results"].as_array().filter(|r| !r.is_empty()) else {
            return fail(format!("no library matches {:?}", a.name));
        };
        let mut out = String::from("id\ttitle\tsnippets\ttrust\tbench\tdescription\n");
        for r in rs.iter().take(10) {
            let n = |k: &str| r[k].as_f64().map(|x| format!("{x}")).unwrap_or_else(|| "-".into());
            out.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\n", r["id"].as_str().unwrap_or("?"), r["title"].as_str().unwrap_or("?"), n("totalSnippets"), n("trustScore"), n("benchmarkScore"), clip(r["description"].as_str().unwrap_or(""), 110)));
        }
        text(out)
    }

    #[tool(description = "Current documentation and code examples of a library for one question, from Context7. Needs the id from `resolve` (skip `resolve` when the user already gave one like /org/project). One topic per call. The query text is sent to context7.com.")]
    async fn docs(&self, Parameters(a): Parameters<DocsArgs>) -> CallToolResult {
        let mut q = vec![("libraryId", a.library_id.as_str()), ("query", a.query.as_str())];
        if let Some(l) = a.language.as_deref() {
            q.push(("language", l));
        }
        if let Some(v) = a.version.as_deref() {
            q.push(("version", v));
        }
        match get("/v2/context", &q).await {
            Ok(b) if b.trim().is_empty() => fail("context7 returned nothing for this id and query"),
            Ok(b) => text(cut(&b, a.max.unwrap_or(20000).max(500), &self.dir)),
            Err(e) => fail(e),
        }
    }
    #[tool(description = "SPDX license data and a quick license check, offline except `text`. action: lookup (one id), search (words, family, osi), check (validate and normalize an SPDX expression), choose (recommend a license for your code from a few answers), compat (can inbound licenses go into your outbound license; static or process linking), text (full LICENSE text with holder and year, fetched once from spdx/license-list-data, only the id leaves the machine). Not legal advice.")]
    async fn license(&self, Parameters(a): Parameters<license::Args>) -> CallToolResult {
        match license::run(a).await {
            Ok(s) => text(s),
            Err(e) => fail(e),
        }
    }
}

#[tool_handler(name = "refs", version = "0.0.1", instructions = "Outside references: library docs from Context7 (resolve a name, then docs for one question) and SPDX license data (license).")]
impl ServerHandler for Refs {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let dir = std::env::var_os("MXP_CONTEXT7_DIR").map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).unwrap_or_default().join("mxp/context7")
    });
    Refs { dir }.serve(stdio()).await?.waiting().await?;
    Ok(())
}
