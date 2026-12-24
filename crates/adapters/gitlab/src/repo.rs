//! Tool `repo`: the state of a local repository in a few short lines each.

use std::path::Path;

use crate::git;
use crate::views;
use crate::text::{cut_chars, line, ok_ref, ok_rel};

const ACTIONS: &str = "status, log, graph, diff, show, branches, compare, conflicts, hunks, tags, remotes, stash, audit, scan";

pub fn run(a: &crate::Args) -> Result<String, String> {
    let n = a.n("n").unwrap_or(20).clamp(1, 200);
    let limit = a.n("limit").unwrap_or(n).clamp(1, 200);
    let page = a.n("page").unwrap_or(1).max(1);
    // the audit log belongs to the server, not to a repository: it needs no work tree (`path` only filters)
    if a.s("action") == Some("audit") {
        return crate::audit::view(a.s("path"), limit, page, a.s("as") == Some("json"));
    }
    let dir = git::repo_dir(a.s("path"))?;
    let file = a.s("file").map(ok_rel).transpose()?;
    let rf = a.s("ref").map(|r| if r == "staged" { Ok(r) } else { ok_ref(r) }).transpose()?;
    let jm = a.s("as") == Some("json");
    match a.s("action").unwrap_or("status") {
        "status" => status(&dir, jm),
        "log" => log(&dir, rf, file, n, jm),
        "graph" => views::graph(&dir, n),
        "diff" => diff(&dir, rf, file, jm),
        "show" => show(&dir, rf.unwrap_or("HEAD"), file, jm),
        "branches" => views::branches(&dir, n, jm),
        "compare" => views::compare(&dir, rf, n, jm),
        "conflicts" => views::conflicts(&dir, jm),
        "hunks" => views::hunks(&dir, rf == Some("staged"), file, n, jm),
        "tags" => tags(&dir, n, jm),
        "remotes" => Ok(remotes(&dir, jm)),
        "stash" => views::stash(&dir, a.s("id"), n, jm),
        "scan" => crate::scan::view(&dir, limit, page, jm),
        x => Err(format!("unknown action {x:?}; use {ACTIONS}")),
    }
}

#[derive(Default, Debug, PartialEq)]
pub struct Status {
    pub head: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: Vec<String>,
    pub changed: Vec<String>,
    pub untracked: Vec<String>,
    pub conflicts: Vec<String>,
}

/// Parses `git status --porcelain=v2 --branch -z`.
pub fn parse_status(raw: &str) -> Status {
    let mut s = Status::default();
    let mut it = raw.split('\0');
    while let Some(e) = it.next() {
        if let Some(h) = e.strip_prefix("# ") {
            match h.split_once(' ') {
                Some(("branch.head", v)) => s.head = v.to_string(),
                Some(("branch.oid", v)) if s.head.is_empty() => s.head = format!("({})", &v[..v.len().min(7)]),
                Some(("branch.upstream", v)) => s.upstream = Some(v.to_string()),
                Some(("branch.ab", v)) => {
                    let mut p = v.split(' ');
                    s.ahead = p.next().and_then(|x| x.trim_start_matches('+').parse().ok()).unwrap_or(0);
                    s.behind = p.next().and_then(|x| x.trim_start_matches('-').parse().ok()).unwrap_or(0);
                }
                _ => {}
            }
            continue;
        }
        let kind = e.as_bytes().first().copied().unwrap_or(0);
        match kind {
            b'1' | b'2' | b'u' => {
                let (fields, idx) = match kind {
                    b'1' => (9, 8),
                    b'2' => (10, 9),
                    _ => (11, 10),
                };
                let p: Vec<&str> = e.splitn(fields, ' ').collect();
                if p.len() < fields {
                    continue;
                }
                let xy = p[1].as_bytes();
                let path = p[idx];
                if kind == b'2' {
                    it.next(); // the original path of a rename
                }
                if kind == b'u' {
                    s.conflicts.push(path.to_string());
                    continue;
                }
                if xy[0] != b'.' {
                    s.staged.push(format!("{} {path}", xy[0] as char));
                }
                if xy[1] != b'.' {
                    s.changed.push(format!("{} {path}", xy[1] as char));
                }
            }
            b'?' => s.untracked.push(e[2..].to_string()),
            _ => {}
        }
    }
    s
}

fn group(name: &str, items: &[String], out: &mut Vec<String>) {
    if items.is_empty() {
        return;
    }
    const SHOW: usize = 12;
    let mut l = format!("{name} {}: {}", items.len(), items.iter().take(SHOW).map(|s| cut_chars(s, 80)).collect::<Vec<_>>().join(", "));
    if items.len() > SHOW {
        l.push_str(&format!(" (+{} more)", items.len() - SHOW));
    }
    out.push(l);
}

pub fn format_status(s: &Status) -> String {
    let mut o = Vec::new();
    let mut head = s.head.clone();
    if head == "(detached)" || head.starts_with('(') {
        head = format!("detached {head}");
    }
    match &s.upstream {
        Some(u) => o.push(format!("{head} -> {u}, ahead {} behind {}", s.ahead, s.behind)),
        None => o.push(format!("{head}, no upstream")),
    }
    group("conflicts", &s.conflicts, &mut o);
    group("staged", &s.staged, &mut o);
    group("changed", &s.changed, &mut o);
    group("untracked", &s.untracked, &mut o);
    if o.len() == 1 {
        o.push("clean".into());
    }
    o.join("\n")
}

fn status(dir: &Path, jm: bool) -> Result<String, String> {
    let raw = git::ok(dir, &["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=normal"])?;
    let s = parse_status(&raw);
    let prog = crate::state::in_progress(dir);
    if jm {
        return Ok(serde_json::json!({"view": "status", "head": s.head, "upstream": s.upstream, "ahead": s.ahead, "behind": s.behind, "staged": s.staged, "changed": s.changed, "untracked": s.untracked, "conflicts": s.conflicts, "state": prog.as_ref().map(|p| p.op), "state_detail": prog.as_ref().map(|p| p.detail.clone())}).to_string());
    }
    let mut t = format_status(&s);
    if let Some(p) = prog {
        t.push_str(&format!("\nin progress: {}{}", p.op, if p.detail.is_empty() { String::new() } else { format!(" ({})", p.detail) }));
    }
    Ok(t)
}

pub const ONE_LINE: &str = "--format=%h %as %an  %s";

/// Trims every line of a log to a readable width.
pub fn tidy(s: &str, width: usize) -> String {
    s.lines().map(|l| line(l, width)).collect::<Vec<_>>().join("\n")
}

fn log(dir: &Path, rf: Option<&str>, file: Option<&str>, n: usize, jm: bool) -> Result<String, String> {
    let ns = format!("-n{n}");
    let mut args = vec!["log", "--no-color", "--no-ext-diff", ns.as_str(), if jm { "--format=%H%x1f%h%x1f%as%x1f%an%x1f%s" } else { ONE_LINE }];
    if let Some(r) = rf {
        args.push(r);
    }
    args.push("--");
    if let Some(f) = file {
        args.push(f);
    }
    let o = git::ok(dir, &args)?;
    if jm {
        let rows: Vec<serde_json::Value> = o.lines().filter_map(|l| {
            let f: Vec<&str> = l.splitn(5, '\x1f').collect();
            (f.len() == 5).then(|| serde_json::json!({"sha": f[0], "short": f[1], "date": f[2], "author": line(f[3], 60), "subject": line(f[4], 200)}))
        }).collect();
        return Ok(serde_json::json!({"view": "log", "commits": rows}).to_string());
    }
    if o.trim().is_empty() {
        return Ok("no commits".into());
    }
    Ok(tidy(&o, 160))
}

fn diff(dir: &Path, rf: Option<&str>, file: Option<&str>, jm: bool) -> Result<String, String> {
    let mut base = vec!["diff", "--no-color", "--no-ext-diff", "--no-textconv"];
    match rf {
        Some("staged") => base.push("--cached"),
        Some(r) => base.push(r),
        None => {
            if git::run(dir, &["rev-parse", "--verify", "-q", "HEAD"])?.ok {
                base.push("HEAD")
            }
        }
    }
    if let Some(f) = file {
        let mut args = base.clone();
        args.extend(["-U3", "--", f]);
        let o = git::ok(dir, &args)?;
        if jm {
            return Ok(serde_json::json!({"view": "diff", "file": f, "ref": rf, "patch": crate::text::cut_chars(&crate::text::sanitize(&o), 60000), "empty": o.trim().is_empty()}).to_string());
        }
        return Ok(if o.trim().is_empty() { "no changes in that file".into() } else { o });
    }
    let mut args = base;
    args.extend(["--numstat", "-z", "--"]);
    let o = git::ok(dir, &args)?;
    if jm {
        return Ok(numstat_json("diff", rf, &o));
    }
    Ok(format_numstat(&o))
}

/// `--numstat -z` as `(added, deleted, path)`; a binary file has `-` for both counts.
pub fn parse_numstat(raw: &str) -> Vec<(String, String, String)> {
    let mut files = Vec::new();
    let mut it = raw.split('\0');
    while let Some(e) = it.next() {
        let p: Vec<&str> = e.splitn(3, '\t').collect();
        if p.len() < 3 {
            continue;
        }
        let path = if p[2].is_empty() {
            let _old = it.next();
            it.next().unwrap_or("").to_string()
        } else {
            p[2].to_string()
        };
        files.push((p[0].to_string(), p[1].to_string(), path));
    }
    files
}

fn numstat_json(view: &str, rf: Option<&str>, raw: &str) -> String {
    let files = parse_numstat(raw);
    let add: u64 = files.iter().filter_map(|f| f.0.parse::<u64>().ok()).sum();
    let del: u64 = files.iter().filter_map(|f| f.1.parse::<u64>().ok()).sum();
    let rows: Vec<serde_json::Value> = files.iter().take(500).map(|(a, d, p)| serde_json::json!({"path": crate::text::sanitize(p), "added": a.parse::<u64>().ok(), "removed": d.parse::<u64>().ok(), "binary": a == "-"})).collect();
    serde_json::json!({"view": view, "ref": rf, "files_total": files.len(), "added": add, "removed": del, "files": rows}).to_string()
}

/// `--numstat -z`: `added\tdeleted\tpath\0`, renames as `added\tdeleted\t\0old\0new\0`.
pub fn format_numstat(raw: &str) -> String {
    let files = parse_numstat(raw);
    if files.is_empty() {
        return "no changes".into();
    }
    let add: u64 = files.iter().filter_map(|f| f.0.parse::<u64>().ok()).sum();
    let del: u64 = files.iter().filter_map(|f| f.1.parse::<u64>().ok()).sum();
    let mut o = vec![format!("{} files, +{add} -{del}", files.len())];
    const SHOW: usize = 40;
    for (a, d, p) in files.iter().take(SHOW) {
        o.push(if a == "-" { format!("bin {p}") } else { format!("+{a} -{d} {p}") });
    }
    if files.len() > SHOW {
        o.push(format!("(+{} more files)", files.len() - SHOW));
    }
    o.join("\n")
}

fn show(dir: &Path, rf: &str, file: Option<&str>, jm: bool) -> Result<String, String> {
    if jm {
        let head = git::ok(dir, &["show", "-s", "--no-color", "--format=%H%x1f%an%x1f%as%x1f%B", rf, "--"])?;
        let f: Vec<&str> = head.splitn(4, '\x1f').collect();
        let mut j = serde_json::json!({"view": "show", "ref": rf, "sha": f.first(), "author": f.get(1).map(|a| line(a, 60)), "date": f.get(2), "message": f.get(3).map(|m| cut_chars(&crate::text::sanitize(m.trim()), 4000))});
        match file {
            Some(file) => {
                let p = git::ok(dir, &["show", "--no-color", "--no-ext-diff", "--no-textconv", "--format=", "-U3", rf, "--", file])?;
                j["file"] = serde_json::json!(file);
                j["patch"] = serde_json::json!(cut_chars(&crate::text::sanitize(&p), 60000));
            }
            None => {
                let n = git::ok(dir, &["show", "--numstat", "-z", "--format=", "--no-ext-diff", "--no-textconv", rf, "--"])?;
                let mut v: serde_json::Value = serde_json::from_str(&numstat_json("show", Some(rf), &n)).unwrap_or_default();
                j["files_total"] = v["files_total"].take();
                j["added"] = v["added"].take();
                j["removed"] = v["removed"].take();
                j["files"] = v["files"].take();
            }
        }
        return Ok(j.to_string());
    }
    let fmt = "--format=%h %as %an%n%B";
    let mut args = vec!["show", "--no-color", "--no-ext-diff", "--no-textconv", fmt, "-U3"];
    if file.is_none() {
        args.push("--stat=100");
    }
    args.push(rf);
    args.push("--");
    if let Some(f) = file {
        args.push(f);
    }
    let o = git::ok(dir, &args)?;
    Ok(o.lines().map(|l| line(l, 200)).collect::<Vec<_>>().join("\n").replace("\n\n\n", "\n\n"))
}

pub fn parse_branches(raw: &str, n: usize) -> String {
    let mut local = Vec::new();
    let mut remote = Vec::new();
    for l in raw.lines() {
        let f: Vec<&str> = l.splitn(8, '\x1f').collect();
        if f.len() < 8 {
            continue;
        }
        if f[1].starts_with("refs/remotes/") {
            if !f[2].ends_with("/HEAD") {
                remote.push(f[2].to_string());
            }
            continue;
        }
        let mut s = format!("{} {} {} {}", if f[0] == "*" { "*" } else { " " }, f[2], f[5], f[6]);
        if !f[3].is_empty() {
            s.push_str(&format!(" [{}{}{}]", f[3], if f[4].is_empty() { "" } else { " " }, f[4]));
        }
        s.push_str(&format!("  {}", line(f[7], 80)));
        local.push(s);
    }
    let mut o = vec![format!("local {}", local.len())];
    o.extend(local.into_iter().take(n));
    if !remote.is_empty() {
        let shown: Vec<_> = remote.iter().take(n).cloned().collect();
        o.push(format!("remote {}: {}{}", remote.len(), shown.join(" "), if remote.len() > n { " ..." } else { "" }));
    }
    o.join("\n")
}

fn tags(dir: &Path, n: usize, jm: bool) -> Result<String, String> {
    let cnt = format!("--count={n}");
    if jm {
        let o = git::ok(dir, &["for-each-ref", "--sort=-creatordate", cnt.as_str(), "--format=%(refname:short)%1f%(objectname:short)%1f%(creatordate:short)%1f%(subject)", "refs/tags"])?;
        let rows: Vec<serde_json::Value> = o.lines().filter_map(|l| {
            let f: Vec<&str> = l.splitn(4, '\x1f').collect();
            (f.len() == 4).then(|| serde_json::json!({"name": line(f[0], 100), "sha": f[1], "date": f[2], "subject": line(f[3], 140)}))
        }).collect();
        return Ok(serde_json::json!({"view": "tags", "tags": rows}).to_string());
    }
    let o = git::ok(dir, &["for-each-ref", "--sort=-creatordate", cnt.as_str(), "--format=%(refname:short) %(objectname:short) %(creatordate:short) %(subject)", "refs/tags"])?;
    Ok(if o.trim().is_empty() { "no tags".into() } else { tidy(&o, 140) })
}

fn remotes(dir: &Path, jm: bool) -> String {
    let r = git::remotes(dir);
    if jm {
        let rows: Vec<serde_json::Value> = r.iter().map(|(n, u)| match crate::forge::parse_remote(u) {
            Some((host, path)) => serde_json::json!({"name": n, "url": u, "host": host, "path": path, "provider": crate::forge::provider_of(&host).map(|p| p.name())}),
            None => serde_json::json!({"name": n, "url": u, "host": null, "path": null, "provider": null}),
        }).collect();
        return serde_json::json!({"view": "remotes", "remotes": rows}).to_string();
    }
    if r.is_empty() {
        return "no remotes".into();
    }
    r.iter()
        .map(|(n, u)| match crate::forge::parse_remote(u) {
            Some((host, path)) => format!("{n} {u}  ({} {host} {path})", crate::forge::provider_of(&host).map(|p| p.name()).unwrap_or("unknown provider")),
            None => format!("{n} {u}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testutil::*;

    #[test]
    fn parses_status_v2() {
        let raw = "# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
1 M. N... 100644 100644 100644 a b src/a.rs\0\
1 .M N... 100644 100644 100644 a b my file.rs\0\
2 R. N... 100644 100644 100644 a b R100 new.rs\0old.rs\0\
u UU N... 1 2 3 4 a b c conflict.rs\0\
? new.txt\0! ignored\0";
        let s = parse_status(raw);
        assert_eq!(s.head, "main");
        assert_eq!((s.ahead, s.behind), (2, 1));
        assert_eq!(s.staged, vec!["M src/a.rs", "R new.rs"]);
        assert_eq!(s.changed, vec!["M my file.rs"]);
        assert_eq!(s.untracked, vec!["new.txt"]);
        assert_eq!(s.conflicts, vec!["conflict.rs"]);
        assert!(format_status(&s).starts_with("main -> origin/main, ahead 2 behind 1\nconflicts 1: conflict.rs"));
    }

    #[test]
    fn numstat_with_rename_and_binary() {
        let raw = "3\t1\ta.rs\0-\t-\timg.png\00\t0\t\0old.txt\0new.txt\0";
        let o = format_numstat(raw);
        assert_eq!(o, "3 files, +3 -1\n+3 -1 a.rs\nbin img.png\n+0 -0 new.txt");
    }

    #[test]
    fn status_log_diff_branches_on_a_real_repo() {
        let d = repo("repo");
        commit(&d, "a.txt", "one\n", "first");
        commit(&d, "b.txt", "two\n", "second: with colon");
        std::fs::write(d.join("a.txt"), "one\nchanged\n").unwrap();
        std::fs::write(d.join("new.txt"), "x").unwrap();
        sh(&d, &["tag", "v1"]);
        let p = d.to_str().unwrap();
        let args = |v: serde_json::Value| v;
        let call = |v: serde_json::Value| {
            let m = args(v);
            crate::repo::run(&crate::Args(m.as_object().unwrap()))
        };
        let st = call(serde_json::json!({"action": "status", "path": p})).unwrap();
        assert_eq!(st, "main, no upstream\nchanged 1: M a.txt\nuntracked 1: new.txt");
        let lg = call(serde_json::json!({"action": "log", "path": p, "n": 5})).unwrap();
        assert_eq!(lg.lines().count(), 2);
        assert!(lg.lines().next().unwrap().ends_with("Test User  second: with colon"), "{lg}");
        let df = call(serde_json::json!({"action": "diff", "path": p})).unwrap();
        assert_eq!(df, "1 files, +1 -0\n+1 -0 a.txt");
        let pf = call(serde_json::json!({"action": "diff", "path": p, "file": "a.txt"})).unwrap();
        assert!(pf.contains("+changed"), "{pf}");
        let sh_ = call(serde_json::json!({"action": "show", "path": p})).unwrap();
        assert!(sh_.contains("second: with colon") && sh_.contains("b.txt"), "{sh_}");
        let br = call(serde_json::json!({"action": "branches", "path": p})).unwrap();
        assert!(br.starts_with("local 1\n* main"), "{br}");
        let tg = call(serde_json::json!({"action": "tags", "path": p})).unwrap();
        assert!(tg.starts_with("v1 "), "{tg}");
        assert_eq!(call(serde_json::json!({"action": "stash", "path": p})).unwrap(), "no stashes");
        assert!(call(serde_json::json!({"action": "log", "path": p, "ref": "--output=/tmp/x"})).is_err());
        assert!(call(serde_json::json!({"action": "nope", "path": p})).unwrap_err().contains("unknown action"));
    }

    #[test]
    fn a_repo_hook_and_fsmonitor_never_run() {
        let d = repo("hook");
        commit(&d, "a.txt", "one\n", "first");
        let marker = d.join("hook-ran");
        let hook = d.join(".git/hooks/post-checkout");
        std::fs::write(&hook, format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
        std::fs::write(d.join(".git/hooks/pre-commit"), format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
        sh(&d, &["config", "core.fsmonitor", &format!("touch {}; echo", marker.display())]);
        {
            use std::os::unix::fs::PermissionsExt;
            for h in ["post-checkout", "pre-commit"] {
                std::fs::set_permissions(d.join(".git/hooks").join(h), std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        std::fs::write(d.join("a.txt"), "two\n").unwrap();
        let o = git::ok(&d, &["status", "--porcelain"]).unwrap();
        assert!(o.contains("a.txt"));
        git::ok(&d, &["add", "--", "a.txt"]).unwrap();
        git::ok(&d, &["commit", "-q", "-m", "x"]).unwrap();
        assert!(!marker.exists(), "a hook or fsmonitor program ran");
    }
}
