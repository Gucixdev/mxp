//! Own tools of codemode: each one is a `.ts` or `.sh` file in a folder that is a git repo of its own.
//!
//! The first line of a file is its header, `// mxp-tool: {"about":"...","net":["host"],"tags":"a,b"}` (`#` in
//! a `.sh`). The body is an ordinary run: it reads `args` (ts) or `$ARGS` (bash, JSON), may call the gateway
//! (`tools.server.tool()`, `mx server.tool`), and prints its result (JSON when it can be parsed). `net` lists
//! the only hosts a ts tool may reach; Deno enforces it. A bash tool and a ts tool without `net` have no
//! network at all. Callers use `tools.own.NAME(args)` in ts or `tool action=run`.
//! A tool saves only after a test run exits 0, and every save is a commit in the store (never pushed).
//! The commit identity comes from MXP_GIT_NAME and MXP_GIT_EMAIL (set them in the server's env).

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::Command;

use crate::{bridge, exec};

const MARK: &str = "mxp-tool:";

pub fn dir() -> &'static PathBuf {
    static D: OnceLock<PathBuf> = OnceLock::new();
    D.get_or_init(|| {
        std::env::var_os("MXP_TOOLS_DIR").map(PathBuf::from).unwrap_or_else(|| {
            std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).unwrap_or_default().join("mxp/codemode/tools")
        })
    })
}

pub struct Meta {
    pub about: String,
    pub net: Vec<String>,
    pub tags: String,
}

fn host_ok(h: &str) -> bool {
    !h.is_empty() && h.len() < 100 && !h.starts_with(['-', '.']) && h.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b)) && (h.contains('.') || h.starts_with("localhost"))
}

fn name_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 40 && n.starts_with(|c: char| c.is_ascii_lowercase()) && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn meta(code: &str) -> Result<Meta, String> {
    let first = code.lines().next().unwrap_or("");
    let j = first.strip_prefix("//").or_else(|| first.strip_prefix('#')).map(str::trim_start).and_then(|f| f.strip_prefix(MARK)).ok_or_else(|| format!("the first line must be `// {MARK} {{\"about\":\"...\",\"net\":[\"host\"],\"tags\":\"a,b\"}}` (`#` in bash)"))?;
    let v: Value = serde_json::from_str(j.trim()).map_err(|e| format!("bad JSON in the header: {e}"))?;
    let about = v["about"].as_str().unwrap_or("").trim().to_string();
    if about.is_empty() {
        return Err("the header needs a non-empty \"about\"".into());
    }
    let net: Vec<String> = v["net"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    if let Some(h) = net.iter().find(|h| !host_ok(h)) {
        return Err(format!("net host {h:?} is not a plain host name (letters, digits, - . and :port; no wildcard)"));
    }
    Ok(Meta { about, net, tags: v["tags"].as_str().unwrap_or("").to_string() })
}

fn ident() -> (String, String) {
    (std::env::var("MXP_GIT_NAME").unwrap_or_else(|_| "mxp".into()), std::env::var("MXP_GIT_EMAIL").unwrap_or_else(|_| "mxp@localhost".into()))
}

async fn git(args: &[&str]) -> Result<String, String> {
    let (n, e) = ident();
    let o = Command::new("git")
        .arg("-C")
        .arg(dir())
        .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
        .args(args)
        .env("GIT_AUTHOR_NAME", &n)
        .env("GIT_AUTHOR_EMAIL", &e)
        .env("GIT_COMMITTER_NAME", &n)
        .env("GIT_COMMITTER_EMAIL", &e)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .await
        .map_err(|e| format!("git: {e}"))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).trim_end().to_string())
    } else {
        Err(format!("git {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&o.stderr).trim()))
    }
}

async fn ensure_repo() -> Result<(), String> {
    std::fs::create_dir_all(dir()).map_err(|e| format!("{}: {e}", dir().display()))?;
    if !dir().join(".git").exists() {
        git(&["init", "-q", "-b", "main"]).await?;
    }
    Ok(())
}

/// The file of a tool: its text and its language, `ts` or `sh`.
fn find(name: &str) -> Result<(String, &'static str), String> {
    if !name_ok(name) {
        return Err(format!("not a tool name: {name:?} (a-z, 0-9, _; starts with a letter)"));
    }
    for ext in ["ts", "sh"] {
        if let Ok(t) = std::fs::read_to_string(dir().join(format!("{name}.{ext}"))) {
            return Ok((t, ext));
        }
    }
    Err(format!("no own tool {name:?}; `tool` action=list shows them"))
}

fn read(name: &str) -> Result<String, String> {
    find(name).map(|f| f.0)
}

fn file(name: &str) -> Result<String, String> {
    find(name).map(|f| format!("{name}.{}", f.1))
}

pub fn names() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir()).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str().and_then(|f| f.strip_suffix(".ts").or_else(|| f.strip_suffix(".sh"))).map(String::from)).collect();
    v.sort();
    v.dedup();
    v
}

pub fn list(query: Option<&str>) -> String {
    let words: Vec<String> = query.unwrap_or("").to_lowercase().split_whitespace().map(String::from).collect();
    let mut out = String::new();
    for n in names() {
        let (code, lang) = find(&n).unwrap_or_default();
        let (about, net, tags) = match meta(&code) {
            Ok(m) => (m.about, m.net.join(","), m.tags),
            Err(_) => ("(no valid header)".into(), String::new(), String::new()),
        };
        let hay = format!("{n} {about} {tags} {net}").to_lowercase();
        if words.iter().all(|w| hay.contains(w)) {
            out.push_str(&format!("{n}\t{lang}\t{about}{}{}\n", if net.is_empty() { String::new() } else { format!("  [net: {net}]") }, if tags.is_empty() { String::new() } else { format!("  #{tags}") }));
        }
    }
    if out.is_empty() { "no own tools".into() } else { out }
}

/// `own` for the `tools` declarations, so that `check` accepts `tools.own.NAME(...)`.
pub fn dts_block() -> String {
    let mut s = String::from("  /** Own tools of codemode (see the `tool` tool): one call runs the saved TypeScript file in its own sandbox. */\n  own: {\n");
    for n in names() {
        let about = read(&n).ok().and_then(|c| meta(&c).ok()).map(|m| m.about).unwrap_or_default().replace("*/", "* /");
        s.push_str(&format!("    /** {about} */\n    {n}(args?: any): Promise<any>;\n"));
    }
    s.push_str("  };\n");
    s
}

pub async fn get(name: &str, version: Option<&str>) -> Result<String, String> {
    match version {
        None => read(name),
        Some(v) => {
            let f = file(name)?;
            if !v.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("version is a commit id from `history`".into());
            }
            git(&["show", &format!("{v}:{f}")]).await
        }
    }
}

pub async fn history(name: &str) -> Result<String, String> {
    let f = file(name)?;
    git(&["log", "--date=short", "--format=%h  %ad  %s", "--", &f]).await
}

pub async fn delete(name: &str) -> Result<String, String> {
    let f = file(name)?;
    git(&["rm", "-q", &f]).await?;
    git(&["commit", "-q", "-m", &format!("chore(tool): remove {name}")]).await?;
    Ok(format!("removed {name}; `history` and git keep every version"))
}

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// One run of a tool's code in its own sandbox, with only its own hosts reachable. `nested` tools may not call `own.*`.
async fn run_code(lang: &str, code: &str, m: &Meta, args: Value, gw: Option<Arc<bridge::Gateway>>, nested: bool) -> Result<Value, String> {
    let uses = if lang == "ts" { code.contains("tools.") || code.contains("tools[") || crate::omni::mentioned(code) } else { code.contains("mx ") };
    let br = if uses { Some(bridge::Bridge::start(gw, !nested).map_err(|e| format!("bridge: {e}"))?) } else { None };
    let cwd = std::env::temp_dir().join(format!("mxp-tool-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&cwd).map_err(|e| e.to_string())?;
    let o = exec::run(exec::Spec {
        bridge: br.as_ref().map(|b| b.dir.clone()),
        dts: None,
        lang: lang.replace("sh", "bash"),
        code: code.to_string(),
        args,
        timeout: Duration::from_secs(60),
        net: false,
        hosts: m.net.clone(),
        cwd: cwd.clone(),
    })
    .await;
    let _ = std::fs::remove_dir_all(&cwd);
    if o.timed_out {
        return Err("timeout after 60 s".into());
    }
    if o.exit != Some(0) {
        return Err(format!("exit {:?}: {}", o.exit, if o.stderr.trim().is_empty() { o.stdout.trim() } else { o.stderr.trim() }));
    }
    let t = o.stdout.trim();
    Ok(if t.starts_with(['{', '[']) { serde_json::from_str(t).unwrap_or_else(|_| Value::String(t.into())) } else { Value::String(t.into()) })
}

pub async fn run(name: &str, args: Value, gw: Option<Arc<bridge::Gateway>>, nested: bool) -> Result<Value, String> {
    let (code, lang) = find(name)?;
    // the dashboard switch (src/switch.rs); `find` came first, so a name that does not exist still says so
    if crate::switch::tool_off(name) {
        return Err(format!("own tool {name} is switched off in the dashboard"));
    }
    crate::switch::touch(&[crate::switch::tool_key(name)], std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0));
    let m = meta(&code)?;
    run_code(lang, &code, &m, args, gw, nested).await
}

/// Save after a test run that exits 0, then commit.
pub async fn save(name: &str, lang: &str, code: &str, test_args: Value, gw: Option<Arc<bridge::Gateway>>) -> Result<String, String> {
    if !name_ok(name) {
        return Err(format!("not a tool name: {name:?} (a-z, 0-9, _; starts with a letter)"));
    }
    let ext = match lang {
        "ts" => "ts",
        "bash" | "sh" => "sh",
        x => return Err(format!("lang is ts or bash, not {x:?}")),
    };
    let m = meta(code)?;
    if ext == "sh" && !m.net.is_empty() {
        return Err("a bash tool has no network (hosts can only be limited in ts); fetch in a ts tool".into());
    }
    if let Ok((_, other)) = find(name) {
        if other != ext {
            return Err(format!("{name} already exists as .{other}; delete it first to change the language"));
        }
    }
    run_code(ext, code, &m, test_args, gw, false).await.map_err(|e| format!("not saved, the test run failed (pass test_args if the tool needs input): {e}"))?;
    ensure_repo().await?;
    let fname = format!("{name}.{ext}");
    let f = dir().join(&fname);
    let old = std::fs::read_to_string(&f).ok();
    if old.as_deref() == Some(code) {
        return Ok(format!("{name}: unchanged"));
    }
    std::fs::write(&f, code).map_err(|e| e.to_string())?;
    git(&["add", &fname]).await?;
    let verb = if old.is_some() { "update" } else { "add" };
    git(&["commit", "-q", "-m", &format!("feat(tool): {verb} {name}: {}", m.about.chars().take(60).collect::<String>())]).await?;
    let rev = git(&["rev-parse", "--short", "HEAD"]).await?;
    Ok(json!({"saved": name, "commit": rev, "net": m.net}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_names() {
        assert_eq!(meta("# mxp-tool: {\"about\":\"b\"}\necho 1").unwrap().about, "b");
        let m = meta("// mxp-tool: {\"about\":\"x\",\"net\":[\"context7.com\",\"localhost:8080\"],\"tags\":\"docs\"}\nconsole.log(1)").unwrap();
        assert_eq!(m.net, ["context7.com", "localhost:8080"]);
        assert!(meta("console.log(1)").is_err());
        assert!(meta("// mxp-tool: {\"about\":\"\"}").is_err());
        assert!(meta("// mxp-tool: {\"about\":\"x\",\"net\":[\"*\"]}").is_err());
        assert!(meta("// mxp-tool: {\"about\":\"x\",\"net\":[\"a.com,b.com\"]}").is_err());
        assert!(name_ok("deepwiki") && name_ok("gh_pr2"));
        assert!(!name_ok("Bad") && !name_ok("../x") && !name_ok("") && !name_ok("1a"));
    }
}
