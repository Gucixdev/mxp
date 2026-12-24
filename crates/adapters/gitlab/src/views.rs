//! Local views of `repo` beyond status and log: the commit graph, branches with ahead/behind, compare, conflicts, stash,
//! and the hunk list. Each answers in short lines, or (`as=json`) as one JSON object with a `view` field.

use std::path::Path;

use serde_json::{Value, json};

use crate::git;
use crate::hunks;
use crate::repo::{format_numstat, parse_branches, tidy};
use crate::text::{cut_chars, line, ok_ref};

/// ASCII lanes of the commit graph, `n` commits of every branch, newest first.
pub fn graph(dir: &Path, n: usize) -> Result<String, String> {
    let ns = format!("-n{n}");
    let o = git::ok(dir, &["log", "--graph", "--all", "--decorate=short", "--no-color", "--no-ext-diff", ns.as_str(), "--format=%h%d %s"])?;
    if o.trim().is_empty() {
        return Ok("no commits".into());
    }
    Ok(tidy(&o, 140))
}

/// The branch other branches are compared with: `origin/HEAD`, else `main`, else `master`.
fn default_base(dir: &Path) -> Option<String> {
    if let Ok(o) = git::run(dir, &["symbolic-ref", "--short", "-q", "refs/remotes/origin/HEAD"]) {
        let b = o.text.trim();
        if o.ok && !b.is_empty() {
            return Some(b.to_string());
        }
    }
    ["main", "master"].iter().find(|b| git::run(dir, &["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")]).map(|o| o.ok).unwrap_or(false)).map(|b| b.to_string())
}

/// `(ahead, behind)` of `b` against `a`: commits only in `b`, commits only in `a`.
fn ahead_behind(dir: &Path, a: &str, b: &str) -> Option<(u64, u64)> {
    let o = git::run(dir, &["rev-list", "--left-right", "--count", &format!("{a}...{b}")]).ok().filter(|o| o.ok)?;
    let mut it = o.text.split_whitespace().filter_map(|x| x.parse::<u64>().ok());
    let behind = it.next()?;
    let ahead = it.next()?;
    Some((ahead, behind))
}

pub fn branches(dir: &Path, n: usize, jm: bool) -> Result<String, String> {
    let f = "--format=%(HEAD)%1f%(refname)%1f%(refname:short)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(objectname:short)%1f%(committerdate:short)%1f%(subject)";
    let raw = git::ok(dir, &["for-each-ref", "--sort=-committerdate", f, "refs/heads", "refs/remotes"])?;
    let base = default_base(dir);
    let mut rows = Vec::new();
    for l in raw.lines() {
        let c: Vec<&str> = l.splitn(8, '\x1f').collect();
        if c.len() < 8 || c[1].starts_with("refs/remotes/") {
            continue;
        }
        let (ahead, behind) = match &base {
            Some(b) if b != c[2] && rows.len() < 40 => ahead_behind(dir, b, c[2]).unzip(),
            _ => (None, None),
        };
        rows.push((c[2].to_string(), c[0] == "*", c[3].to_string(), c[4].to_string(), c[5].to_string(), c[6].to_string(), line(c[7], 100), ahead, behind));
    }
    if jm {
        let bs: Vec<Value> = rows
            .iter()
            .map(|r| json!({"name": r.0, "current": r.1, "upstream": r.2, "track": r.3, "sha": r.4, "date": r.5, "subject": r.6, "ahead": r.7, "behind": r.8, "base": r.7.map(|_| base.clone())}))
            .collect();
        return Ok(json!({"view": "branches", "base": base, "branches": bs}).to_string());
    }
    let mut text = parse_branches(&raw, n);
    if let Some(b) = &base {
        let lines: Vec<String> = text
            .lines()
            .map(|l| {
                let name = l.trim_start_matches(['*', ' ']).split_whitespace().next().unwrap_or("");
                match rows.iter().find(|r| r.0 == name) {
                    Some(r) if r.7.is_some() && !l.starts_with("remote ") && !l.starts_with("local ") => l.replacen("  ", &format!(" ahead {} behind {} vs {b}  ", r.7.unwrap_or(0), r.8.unwrap_or(0)), 1),
                    _ => l.to_string(),
                }
            })
            .collect();
        text = lines.join("\n");
    }
    Ok(text)
}

/// `a..b` or `a...b` (default base `...ref`): commits, ahead and behind, and the files that differ since the fork point.
pub fn compare(dir: &Path, rf: Option<&str>, n: usize, jm: bool) -> Result<String, String> {
    let r = rf.ok_or("`ref` is required: a..b (or a...b), or one branch to compare with the default branch")?;
    let (a, b) = match r.split_once("...").or_else(|| r.split_once("..")) {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (default_base(dir).ok_or("no main or master branch to compare with; pass a..b")?, r.to_string()),
    };
    ok_ref(&a)?;
    ok_ref(&b)?;
    let (ahead, behind) = ahead_behind(dir, &a, &b).ok_or_else(|| format!("cannot compare {a} and {b}: unknown ref or no common history"))?;
    let ns = format!("-n{n}");
    let range = format!("{a}..{b}");
    let commits = git::ok(dir, &["log", "--no-color", "--no-ext-diff", ns.as_str(), "--format=%h%x1f%as%x1f%an%x1f%s", range.as_str()])?;
    let three = format!("{a}...{b}");
    let stat = git::ok(dir, &["diff", "--numstat", "-z", "--no-ext-diff", "--no-textconv", three.as_str(), "--"])?;
    if jm {
        let cs: Vec<Value> = commits.lines().filter_map(|l| {
            let f: Vec<&str> = l.splitn(4, '\x1f').collect();
            (f.len() == 4).then(|| json!({"short": f[0], "date": f[1], "author": line(f[2], 60), "subject": line(f[3], 200)}))
        }).collect();
        let files: Vec<Value> = stat.split('\0').filter_map(|e| {
            let p: Vec<&str> = e.splitn(3, '\t').collect();
            (p.len() == 3 && !p[2].is_empty()).then(|| json!({"file": p[2], "added": p[0].parse::<u64>().ok(), "removed": p[1].parse::<u64>().ok()}))
        }).collect();
        return Ok(json!({"view": "compare", "from": a, "to": b, "ahead": ahead, "behind": behind, "commits": cs, "files": files}).to_string());
    }
    let mut o = vec![format!("{a}..{b}: {ahead} commits ahead, {behind} behind")];
    for l in commits.lines() {
        let f: Vec<&str> = l.splitn(4, '\x1f').collect();
        if f.len() == 4 {
            o.push(format!("{} {} {}  {}", f[0], f[1], line(f[2], 30), line(f[3], 100)));
        }
    }
    if ahead as usize > n {
        o.push(format!("(+{} more commits)", ahead as usize - n));
    }
    o.push(format_numstat(&stat));
    Ok(o.join("\n"))
}

/// Files with unresolved merge conflicts and the lines of their `<<<<<<<`, `=======`, `>>>>>>>` markers.
pub fn conflicts(dir: &Path, jm: bool) -> Result<String, String> {
    let o = git::ok(dir, &["diff", "--name-only", "--diff-filter=U", "-z", "--no-ext-diff"])?;
    let names: Vec<&str> = o.split('\0').filter(|s| !s.is_empty()).collect();
    let mut files = Vec::new();
    for f in &names {
        let mut marks = Vec::new();
        let p = dir.join(f);
        if std::fs::metadata(&p).map(|m| m.is_file() && m.len() < 2_000_000).unwrap_or(false) {
            if let Ok(t) = std::fs::read_to_string(&p) {
                for (i, l) in t.lines().enumerate() {
                    if l.starts_with("<<<<<<<") || l.starts_with("=======") || l.starts_with(">>>>>>>") || l.starts_with("|||||||") {
                        marks.push((i + 1, cut_chars(&crate::text::sanitize(l), 60)));
                    }
                }
            }
        }
        let hunks = marks.iter().filter(|(_, t)| t.starts_with("<<<<<<<")).count();
        files.push((f.to_string(), marks, hunks));
    }
    if jm {
        let v: Vec<Value> = files.iter().map(|(f, m, h)| json!({"file": f, "hunks": h, "markers": m.iter().map(|(n, t)| json!({"line": n, "text": t})).collect::<Vec<_>>()})).collect();
        return Ok(json!({"view": "conflicts", "files": v}).to_string());
    }
    if files.is_empty() {
        return Ok("no conflicts".into());
    }
    let mut out = vec![format!("{} conflicted file{}", files.len(), if files.len() == 1 { "" } else { "s" })];
    for (f, m, h) in files.iter().take(30) {
        out.push(format!("{f}: {h} hunk{}, {} marker lines", if *h == 1 { "" } else { "s" }, m.len()));
        for (n, t) in m.iter().take(24) {
            out.push(format!("  {f}:{n} {t}"));
        }
    }
    Ok(out.join("\n"))
}

/// The stash list, or (`id`) one entry with its files.
pub fn stash(dir: &Path, id: Option<&str>, n: usize, jm: bool) -> Result<String, String> {
    let o = git::ok(dir, &["stash", "list", "--format=%gd%x1f%as%x1f%s"])?;
    let all: Vec<Vec<&str>> = o.lines().map(|l| l.splitn(3, '\x1f').collect::<Vec<_>>()).filter(|f| f.len() == 3).collect();
    if let Some(id) = id {
        let k: usize = id.parse().map_err(|_| "`id` of a stash is its number, 0 for the newest")?;
        let name = format!("stash@{{{k}}}");
        let e = all.iter().find(|f| f[0] == name).ok_or_else(|| format!("no {name}: the repository has {} stash entries", all.len()))?;
        let stat = git::ok(dir, &["stash", "show", "--numstat", "-z", name.as_str()])?;
        if jm {
            let files: Vec<Value> = stat.split('\0').filter_map(|e| {
                let p: Vec<&str> = e.splitn(3, '\t').collect();
                (p.len() == 3 && !p[2].is_empty()).then(|| json!({"file": p[2], "added": p[0].parse::<u64>().ok(), "removed": p[1].parse::<u64>().ok()}))
            }).collect();
            return Ok(json!({"view": "stash", "name": name, "date": e[1], "subject": e[2], "files": files}).to_string());
        }
        return Ok(format!("{name} {} {}\n{}", e[1], line(e[2], 120), format_numstat(&stat)));
    }
    if jm {
        let v: Vec<Value> = all.iter().take(n).map(|f| json!({"name": f[0], "date": f[1], "subject": line(f[2], 160)})).collect();
        return Ok(json!({"view": "stashes", "total": all.len(), "stashes": v}).to_string());
    }
    if all.is_empty() {
        return Ok("no stashes".into());
    }
    let mut v = vec![format!("{} stashes", all.len())];
    v.extend(all.iter().take(n).map(|f| line(&format!("{} {} {}", f[0], f[1], f[2]), 140)));
    Ok(v.join("\n"))
}

/// Hunks with their ids; `staged` lists the index instead of the working tree; `file` limits to one path.
pub fn hunks(dir: &Path, staged: bool, file: Option<&str>, n: usize, jm: bool) -> Result<String, String> {
    let all: Vec<hunks::Hunk> = hunks::list(dir, staged)?.into_iter().filter(|h| file.is_none_or(|f| h.file == f || h.file.starts_with(&format!("{f}/")))).collect();
    let state = if staged { "staged" } else { "unstaged" };
    if jm {
        let v: Vec<Value> = all.iter().take(n * 5).map(|h| json!({"id": h.id, "file": h.file, "at": h.at, "added": h.added(), "removed": h.removed(), "preview": h.preview()})).collect();
        return Ok(json!({"view": "hunks", "staged": staged, "total": all.len(), "hunks": v}).to_string());
    }
    if all.is_empty() {
        return Ok(format!("no {state} hunks"));
    }
    let mut o = vec![format!("{} hunks {state}", all.len())];
    for h in all.iter().take(n * 5) {
        let at = h.at.split(" @@").next().unwrap_or("").trim_start_matches("@@ ");
        o.push(format!("{}  {at}  +{} -{}  {}", h.id, h.added(), h.removed(), crate::text::sanitize(&h.preview())));
    }
    if all.len() > n * 5 {
        o.push(format!("(+{} more hunks)", all.len() - n * 5));
    }
    o.push("stage one: change action=stage id=<id>; unstage: action=unstage".into());
    Ok(o.join("\n"))
}
