//! Backups and `undo`. Every write that rewrites or moves something first saves where it was under
//! `refs/gitforge/backup/<timestamp>-<what>` and adds a line to `.git/gitforge/backups.jsonl`. Nothing here deletes a
//! ref: `undo` lists them (default) and restores one by id with `confirm=true`, after saving the state it replaces.
//! Three kinds: `head` (a commit the branch pointed at: restored with `reset --keep`), `stash` (a stash commit:
//! restored with `stash store`, so it shows up in `repo stash` again) and `force` (the head a remote branch had before
//! a force push: restored by pushing it back, see `force.rs`).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::git;
use crate::text::{cut_chars, date, line, now};

const NS: &str = "refs/gitforge/backup/";

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub ts: i64,
    pub what: String,
    pub kind: String,
    pub sha: String,
    pub branch: String,
    pub note: String,
    /// `force` entries only: the remote the old head came from and the sha the force push put there.
    pub remote: String,
    pub new: String,
}

/// `20261224T101530` of a unix time (UTC).
pub fn stamp(secs: i64) -> String {
    let t = secs.rem_euclid(86400);
    format!("{}T{:02}{:02}{:02}", date(secs).replace('-', ""), t / 3600, t % 3600 / 60, t % 60)
}

fn log_path(dir: &Path) -> Result<PathBuf, String> {
    let o = git::ok(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    Ok(PathBuf::from(o.trim()).join("gitforge"))
}

/// Private folder inside the git folder for the log, backups of files and generated scripts.
pub fn state_folder(dir: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;
    let d = log_path(dir)?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&d).map_err(|e| format!("cannot create {}: {e}", d.display()))?;
    Ok(d)
}

/// Saves `sha` under a new backup ref and logs it. `what` is a fixed word (`amend`, `reset`, `rebase`, ...).
pub fn record(dir: &Path, what: &str, kind: &str, sha: &str, note: &str) -> Result<Entry, String> {
    record_with(dir, what, kind, sha, note, None, "", "")
}

/// The head a remote branch had before a force push (`sha`), under `<timestamp>-force-<branch>`; `new` is what the push put there.
pub fn record_force(dir: &Path, branch: &str, remote: &str, sha: &str, new: &str, note: &str) -> Result<Entry, String> {
    record_with(dir, &format!("force-{}", branch.replace('/', "-")), "force", sha, note, Some(branch), remote, new)
}

#[allow(clippy::too_many_arguments)]
fn record_with(dir: &Path, what: &str, kind: &str, sha: &str, note: &str, branch: Option<&str>, remote: &str, new: &str) -> Result<Entry, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let ts = now();
    let base = format!("{}-{what}", stamp(ts));
    let (mut id, mut k) = (base.clone(), 1);
    while git::run(dir, &["show-ref", "--verify", "--quiet", &format!("{NS}{id}")])?.ok {
        k += 1;
        id = format!("{base}-{k}");
    }
    git::ok(dir, &["update-ref", "-m", &format!("gitforge backup before {what}"), &format!("{NS}{id}"), sha])?;
    let e = Entry { id, ts, what: what.into(), kind: kind.into(), sha: sha.into(), branch: branch.map(String::from).unwrap_or_else(|| git::branch(dir).unwrap_or_default()), note: line(note, 200), remote: remote.into(), new: new.into() };
    let mut row = json!({"id": e.id, "ts": e.ts, "what": e.what, "kind": e.kind, "sha": e.sha, "branch": e.branch, "note": e.note});
    if !remote.is_empty() {
        row["remote"] = json!(e.remote);
        row["new"] = json!(e.new);
    }
    let f = state_folder(dir)?.join("backups.jsonl");
    std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(&f).and_then(|mut f| writeln!(f, "{row}")).map_err(|e| format!("cannot write {}: {e}", f.display()))?;
    Ok(e)
}

/// Backup of the commit HEAD points at (a no-op error on a repository without commits).
pub fn record_head(dir: &Path, what: &str, note: &str) -> Result<Entry, String> {
    let sha = git::ok(dir, &["rev-parse", "--verify", "HEAD"]).map_err(|_| "the repository has no commit yet".to_string())?;
    record(dir, what, "head", sha.trim(), note)
}

/// The uncommitted tracked changes as a stash-shaped commit (`git stash create`), saved as a backup; `None` when clean.
pub fn record_worktree(dir: &Path, what: &str, note: &str) -> Result<Option<Entry>, String> {
    let sha = git::ok(dir, &["stash", "create", "gitforge backup of uncommitted changes"])?;
    let sha = sha.trim();
    if sha.is_empty() {
        return Ok(None);
    }
    record(dir, what, "stash", sha, note).map(Some)
}

/// Every backup ref, newest first, with the log line where there is one (a ref without a log line is still listed).
pub fn list(dir: &Path) -> Result<Vec<Entry>, String> {
    let o = git::ok(dir, &["for-each-ref", "--sort=-refname", "--format=%(refname)%1f%(objectname)", "refs/gitforge/backup"])?;
    let logged: Vec<Value> = log_path(dir)
        .ok()
        .and_then(|d| std::fs::read_to_string(d.join("backups.jsonl")).ok())
        .map(|t| t.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
        .unwrap_or_default();
    let mut v = Vec::new();
    for l in o.lines() {
        let Some((r, sha)) = l.split_once('\x1f') else { continue };
        let id = r.trim_start_matches(NS).to_string();
        let row = logged.iter().find(|j| j["id"] == id.as_str());
        let s = |k: &str| row.and_then(|j| j[k].as_str()).unwrap_or("").to_string();
        let what = if s("what").is_empty() { id.split_once('-').map(|x| x.1.to_string()).unwrap_or_default() } else { s("what") };
        let pos = logged.iter().position(|j| j["id"] == id.as_str()).map(|p| p as i64).unwrap_or(-1);
        v.push((pos, Entry { ts: row.and_then(|j| j["ts"].as_i64()).unwrap_or(0), kind: if s("kind").is_empty() { "head".into() } else { s("kind") }, branch: s("branch"), note: s("note"), remote: s("remote"), new: s("new"), what, sha: sha.to_string(), id }));
    }
    // newest first; the second only has a resolution of one second, so the position in the log breaks ties
    v.sort_by(|a, b| (b.1.ts, b.0).cmp(&(a.1.ts, a.0)));
    Ok(v.into_iter().map(|(_, e)| e).collect())
}

fn subject(dir: &Path, sha: &str) -> String {
    git::run(dir, &["log", "-1", "--format=%s", sha, "--"]).ok().filter(|o| o.ok).map(|o| line(&o.text, 100)).unwrap_or_default()
}

fn when(e: &Entry) -> String {
    if e.ts == 0 { "?".into() } else { format!("{} {:02}:{:02}", date(e.ts), e.ts.rem_euclid(86400) / 3600, e.ts.rem_euclid(3600) / 60) }
}

pub fn undo(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let jm = a.s("as") == Some("json");
    let all = list(&dir)?;
    let Some(id) = a.s("id") else { return Ok(listing(&dir, &all, a.n("n").unwrap_or(20).clamp(1, 200), jm)) };
    let e = if id == "last" { all.first() } else { all.iter().find(|e| e.id == id) }.ok_or_else(|| format!("no backup {id:?}: list them with action=undo (no id)"))?.clone();
    match e.kind.as_str() {
        "stash" => undo_stash(&dir, &e, go),
        "force" => crate::force::undo(&dir, &e, go),
        _ => undo_head(&dir, &e, go),
    }
}

fn listing(dir: &Path, all: &[Entry], n: usize, jm: bool) -> String {
    if jm {
        let rows: Vec<Value> = all.iter().take(n).map(|e| json!({"id": e.id, "when": when(e), "what": e.what, "kind": e.kind, "sha": e.sha, "branch": e.branch, "subject": subject(dir, &e.sha), "note": e.note})).collect();
        return json!({"view": "undo", "total": all.len(), "entries": rows}).to_string();
    }
    if all.is_empty() {
        return "no backups: nothing that rewrites or moves history has run here yet".into();
    }
    let mut o = vec![format!("{} backup{} (newest first); restore one with action=undo id=<id> confirm=true", all.len(), if all.len() == 1 { "" } else { "s" })];
    for e in all.iter().take(n) {
        o.push(format!("{}  {}  {}{}  {}", e.id, e.what, &e.sha[..e.sha.len().min(7)], if e.branch.is_empty() { String::new() } else { format!(" on {}", e.branch) }, cut_chars(&subject(dir, &e.sha), 70)));
    }
    if all.len() > n {
        o.push(format!("[cut: {n} of {}: n=<more> for the rest]", all.len()));
    }
    o.join("\n")
}

fn plan(lines: Vec<String>, go: bool) -> String {
    if go { lines.join("\n") } else { format!("DRY RUN, nothing was changed.\n{}\nTo do it, call again with confirm=true.", lines.join("\n")) }
}

fn undo_head(dir: &Path, e: &Entry, go: bool) -> Result<String, String> {
    crate::state::require_idle(dir)?;
    let cur_branch = git::branch(dir).unwrap_or_default();
    if !e.branch.is_empty() && e.branch != cur_branch {
        return Err(format!("this backup was made on {}, HEAD is on {}: switch to {} first", e.branch, if cur_branch.is_empty() { "no branch".into() } else { cur_branch }, e.branch));
    }
    let cur = git::ok(dir, &["rev-parse", "HEAD"])?.trim().to_string();
    if cur == e.sha {
        return Err(format!("HEAD is already at {}: nothing to restore", &e.sha[..7]));
    }
    let leaving = git::ok(dir, &["log", "--format=%h %s", "-n6", &format!("{}..HEAD", e.sha)]).unwrap_or_default();
    let coming = git::ok(dir, &["log", "--format=%h %s", "-n6", &format!("HEAD..{}", e.sha)]).unwrap_or_default();
    let stat = git::ok(dir, &["diff", "--shortstat", "--no-ext-diff", &e.sha, "HEAD", "--"]).unwrap_or_default();
    let mut l = vec![format!("restore {} to {} {} (backup {}, {}, made before {})", if cur_branch.is_empty() { "HEAD" } else { &cur_branch }, &e.sha[..7], cut_chars(&subject(dir, &e.sha), 80), e.id, when(e), e.what)];
    if !leaving.trim().is_empty() {
        l.push(format!("leaves the branch (kept under a new backup): {}", leaving.lines().map(|x| line(x, 80)).collect::<Vec<_>>().join(" | ")));
    }
    if !coming.trim().is_empty() {
        l.push(format!("comes back: {}", coming.lines().map(|x| line(x, 80)).collect::<Vec<_>>().join(" | ")));
    }
    if !stat.trim().is_empty() {
        l.push(format!("files: {}", stat.trim()));
    }
    l.push("uncommitted changes stay; if they touch a file that differs the restore stops (reset --keep)".into());
    if !go {
        return Ok(plan(l, false));
    }
    let now_b = record_head(dir, "undo", &format!("before restoring {}", e.id))?;
    git::ok(dir, &["reset", "--keep", "-q", &e.sha])?;
    crate::gate::audit("undo", dir, false, json!({"restored": e.id, "saved_as": now_b.id}));
    Ok(format!("restored {} to {} {}\nthe state before is saved as {}; action=undo id={} goes back", if cur_branch.is_empty() { "HEAD" } else { &cur_branch }, &e.sha[..7], cut_chars(&subject(dir, &e.sha), 80), now_b.id, now_b.id))
}

fn undo_stash(dir: &Path, e: &Entry, go: bool) -> Result<String, String> {
    let have = git::ok(dir, &["stash", "list", "--format=%H"])?;
    if let Some(i) = have.lines().position(|h| h == e.sha) {
        return Err(format!("stash@{{{i}}} already is this backup: nothing to restore"));
    }
    let stat = git::ok(dir, &["show", "--shortstat", "--format=", &e.sha, "--"]).unwrap_or_default();
    let l = vec![format!("put backup {} ({}, made before {}) back into the stash list as stash@{{0}}", e.id, when(e), e.what), format!("files: {}", stat.trim()), "the working tree is not touched; `stash` step=apply or pop brings the changes back".into()];
    if !go {
        return Ok(plan(l, false));
    }
    git::ok(dir, &["stash", "store", "-m", &format!("gitforge restored {}", e.id), &e.sha])?;
    crate::gate::audit("undo", dir, false, json!({"restored": e.id}));
    Ok(format!("stored {} as stash@{{0}}: use action=stash step=apply (or pop) to get the changes back", e.id))
}
