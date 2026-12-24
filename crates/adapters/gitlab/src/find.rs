//! Tool `find`: search the code now (`code`) or the history (`added`, `changed`, `msg`, `author`, `path`).

use std::path::Path;

use crate::git;
use crate::repo::{tidy, ONE_LINE};
use crate::text::{cut_chars, ok_ref, ok_rel, sanitize};

const ACTIONS: &str = "code, added, changed, msg, author, path";

pub fn run(a: &crate::Args) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let q = a.raw("q").ok_or("`q` is required: the text to look for")?;
    if q.contains('\0') || q.len() > 300 {
        return Err("`q` is too long or has a NUL".into());
    }
    let file = a.s("file").map(ok_rel).transpose()?;
    let rf = a.s("ref").filter(|r| *r != "all").map(ok_ref).transpose()?;
    let all = a.s("ref") == Some("all");
    let n = a.n("n").unwrap_or(20).clamp(1, 200);
    match a.s("action").unwrap_or("code") {
        "code" => code(&dir, q, file, rf, n),
        act @ ("added" | "changed" | "msg" | "author" | "path") => history(&dir, act, q, file, rf, all, n),
        x => Err(format!("unknown action {x:?}; use {ACTIONS}")),
    }
}

/// `git grep -n` output (`path:line:text`, or `ref:path:line:text` when a ref is given) grouped by file.
pub fn group_grep(raw: &str, prefix: &str, n: usize) -> String {
    let mut files: Vec<(String, Vec<String>)> = Vec::new();
    let mut total = 0;
    for l in raw.lines() {
        let l = l.strip_prefix(prefix).unwrap_or(l);
        let mut p = l.splitn(3, ':');
        let (Some(f), Some(no), Some(t)) = (p.next(), p.next(), p.next()) else { continue };
        total += 1;
        if total > n {
            continue;
        }
        let item = format!("  {no}: {}", cut_chars(sanitize(t).trim(), 120));
        match files.last_mut() {
            Some((lf, v)) if lf == f => v.push(item),
            _ => files.push((f.to_string(), vec![item])),
        }
    }
    if total == 0 {
        return "no matches".into();
    }
    let mut o = vec![if total > n { format!("{total} matches, first {n}") } else { format!("{total} matches in {} files", files.len()) }];
    for (f, v) in files {
        o.push(f);
        o.extend(v);
    }
    o.join("\n")
}

fn code(dir: &Path, q: &str, file: Option<&str>, rf: Option<&str>, n: usize) -> Result<String, String> {
    // fixed string; case is ignored when the query has no capital letter
    let mut args = vec!["grep", "-n", "-I", "-F", "--no-color", "--max-count=10"];
    if !q.chars().any(char::is_uppercase) {
        args.push("-i");
    }
    args.extend(["-e", q]);
    let prefix = rf.map(|r| format!("{r}:")).unwrap_or_default();
    if let Some(r) = rf {
        args.push(r);
    }
    args.push("--");
    if let Some(f) = file {
        args.push(f);
    }
    let o = git::run(dir, &args)?;
    // exit 1 with no message means "no match"
    if !o.ok && !o.err.trim().is_empty() {
        return Err(format!("git grep: {}", o.err.trim()));
    }
    Ok(group_grep(&o.text, &prefix, n))
}

fn history(dir: &Path, how: &str, q: &str, file: Option<&str>, rf: Option<&str>, all: bool, n: usize) -> Result<String, String> {
    let ns = format!("-n{n}");
    let mut args: Vec<String> = vec!["log".into(), "--no-color".into(), "--no-ext-diff".into(), "--no-textconv".into(), "-s".into(), ONE_LINE.into(), ns];
    match how {
        "added" => args.extend(["-S".into(), q.to_string()]),
        "changed" => args.extend(["-G".into(), q.to_string()]),
        "msg" => args.extend(["--grep".into(), q.to_string(), "-i".into(), "-F".into()]),
        "author" => args.extend(["--author".into(), q.to_string(), "-i".into(), "-F".into()]),
        _ => {}
    }
    if all {
        args.push("--all".into());
    }
    if let Some(r) = rf {
        args.push(r.into());
    }
    args.push("--".into());
    if how == "path" {
        ok_rel(q.trim_end_matches('/'))?;
        args.push(q.to_string());
    } else if let Some(f) = file {
        args.push(f.into());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let o = git::ok(dir, &refs)?;
    if o.trim().is_empty() {
        return Ok("no commits".into());
    }
    let c = o.lines().count();
    Ok(format!("{c} commits{}\n{}", if c >= n { format!(" (limit {n})") } else { String::new() }, tidy(&o, 160)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testutil::*;

    fn call(v: serde_json::Value) -> Result<String, String> {
        run(&crate::Args(v.as_object().unwrap()))
    }

    #[test]
    fn groups_grep_output() {
        let raw = "a.rs:3:let x = 1;\na.rs:9:let x = 2;\nb/c.rs:1:x\n";
        assert_eq!(group_grep(raw, "", 10), "3 matches in 2 files\na.rs\n  3: let x = 1;\n  9: let x = 2;\nb/c.rs\n  1: x");
        assert_eq!(group_grep(raw, "", 2), "3 matches, first 2\na.rs\n  3: let x = 1;\n  9: let x = 2;");
        assert_eq!(group_grep("main:a.rs:3:hi\n", "main:", 5), "1 matches in 1 files\na.rs\n  3: hi");
        assert_eq!(group_grep("", "", 5), "no matches");
    }

    #[test]
    fn code_and_history_search_on_a_real_repo() {
        let d = repo("find");
        commit(&d, "src/a.rs", "fn needle_one() {}\nfn other() {}\n", "add needle_one");
        commit(&d, "b.txt", "nothing here\n", "add b");
        commit(&d, "src/a.rs", "fn other() {}\n", "drop the first function");
        let p = d.to_str().unwrap();
        let c = call(serde_json::json!({"action": "code", "path": p, "q": "OTHER"})).unwrap();
        assert_eq!(c, "no matches", "capital letter makes it case sensitive");
        let c = call(serde_json::json!({"action": "code", "path": p, "q": "other"})).unwrap();
        assert_eq!(c, "1 matches in 1 files\nsrc/a.rs\n  1: fn other() {}");
        let c = call(serde_json::json!({"action": "code", "path": p, "q": "needle_one", "ref": "HEAD~2"})).unwrap();
        assert!(c.contains("src/a.rs\n  1: fn needle_one() {}"), "{c}");
        let s = call(serde_json::json!({"action": "added", "path": p, "q": "needle_one"})).unwrap();
        assert!(s.starts_with("2 commits") && s.contains("drop the first function") && s.contains("add needle_one"), "{s}");
        let g = call(serde_json::json!({"action": "changed", "path": p, "q": "needle_.*\\("})).unwrap();
        assert!(g.starts_with("2 commits"), "{g}");
        let m = call(serde_json::json!({"action": "msg", "path": p, "q": "DROP the"})).unwrap();
        assert!(m.starts_with("1 commits") && m.contains("drop the first function"), "{m}");
        let au = call(serde_json::json!({"action": "author", "path": p, "q": "test user", "n": 2})).unwrap();
        assert!(au.starts_with("2 commits (limit 2)"), "{au}");
        let pa = call(serde_json::json!({"action": "path", "path": p, "q": "b.txt"})).unwrap();
        assert!(pa.starts_with("1 commits") && pa.contains("add b"), "{pa}");
        assert!(call(serde_json::json!({"action": "code", "path": p})).unwrap_err().contains("`q` is required"));
        assert_eq!(call(serde_json::json!({"action": "msg", "path": p, "q": "zzz"})).unwrap(), "no commits");
    }
}
