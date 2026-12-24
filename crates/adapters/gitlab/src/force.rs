//! `change action=push force=true`: replace a remote branch with the local one, safely.
//! Never `--force`: the push carries `--force-with-lease=refs/heads/<branch>:<sha>` pinned to the sha this code read
//! from the remote (and showed in the plan), so a push by someone else in between makes it fail. The dry run fetches
//! the branch, so the old commits are known and counted; a confirm is refused when the remote moved since that fetch.
//! `confirm=true` also needs `reason` (10 characters or more, audited). Before the push the remote's old head is saved
//! as `refs/gitforge/backup/<timestamp>-force-<branch>` (kind `force`); `action=undo id=<id>` plans the push back.
//! Not supported, refused by name: tags and other refs, `mirror`, `delete`, `all`, `tags`. The default branch and an
//! unrelated history are blocked until named in `accept` with a reason, like published commits in `rebase`.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::backup::{self, Entry};
use crate::change::{override_args, push_gate};
use crate::gate::{self, Finding};
use crate::git;
use crate::text::{cut_chars, find_secret, line, ok_ref};

const REASON_MIN: usize = 10;
const LIST_MAX: usize = 20;
const NET: Duration = Duration::from_secs(180);

/// What `git ls-remote` said about one branch and about the remote HEAD.
struct Remote {
    sha: Option<String>,
    default: Option<String>,
}

fn short(s: &str) -> &str {
    &s[..s.len().min(7)]
}

fn dry(lines: &[String], blocked: bool) -> String {
    let body = lines.join("\n");
    if blocked { format!("DRY RUN, nothing was changed.\n{body}") } else { format!("DRY RUN, nothing was changed.\n{body}\nTo do it, call again with confirm=true.") }
}

fn read_remote(dir: &Path, remote: &str, br: &str) -> Result<Remote, String> {
    ok_ref(remote)?;
    let want = format!("refs/heads/{br}");
    let o = git::run_for(dir, &["ls-remote", "--symref", remote, "HEAD", &want], Duration::from_secs(60))?;
    if !o.ok {
        return Err(format!("cannot read {remote}: {}", line(o.err.trim(), 200)));
    }
    let mut r = Remote { sha: None, default: None };
    for l in o.text.lines() {
        if let Some(rest) = l.strip_prefix("ref: ") {
            r.default = rest.split('\t').next().and_then(|x| x.strip_prefix("refs/heads/")).map(String::from);
        } else if let Some((sha, name)) = l.split_once('\t') {
            if name == want {
                r.sha = Some(sha.to_string());
            }
        }
    }
    Ok(r)
}

fn rev(dir: &Path, spec: &str) -> Option<String> {
    git::run(dir, &["rev-parse", "--verify", "-q", spec]).ok().filter(|o| o.ok).map(|o| o.text.trim().to_string()).filter(|s| !s.is_empty())
}

fn is_ancestor(dir: &Path, a: &str, b: &str) -> bool {
    git::run(dir, &["merge-base", "--is-ancestor", a, b]).map(|o| o.ok).unwrap_or(false)
}

fn count(dir: &Path, from: &str, not: &str) -> usize {
    git::ok(dir, &["rev-list", "--count", from, "--not", not, "--"]).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

fn subject(dir: &Path, sha: &str) -> String {
    git::run(dir, &["log", "-1", "--format=%s", sha, "--"]).ok().filter(|o| o.ok).map(|o| cut_chars(&line(&o.text, 100), 80)).unwrap_or_default()
}

/// The push itself: `--force-with-lease` pinned to `expect`, `src` is a ref or a sha. Returns git's own summary lines.
fn push_ref(dir: &Path, remote: &str, br: &str, src: &str, expect: &str) -> Result<String, String> {
    ok_ref(remote)?;
    let lease = format!("--force-with-lease=refs/heads/{br}:{expect}");
    let refspec = format!("{src}:refs/heads/{br}");
    let out = git::run_for(dir, &["-c", "push.followTags=false", "push", "--porcelain", "--no-verify", &lease, "--", remote, &refspec], NET)?;
    let text = format!("{}\n{}", out.text.trim(), out.err.trim());
    if !out.ok || text.lines().any(|l| l.starts_with('!')) {
        if text.contains("stale info") {
            return Err(format!("the lease failed: {remote}/{br} is no longer at {}, someone pushed in between. Nothing was changed on the remote.", short(expect)));
        }
        let why = text.lines().filter(|l| !l.trim().is_empty()).take(6).map(|l| line(l, 160)).collect::<Vec<_>>().join(" / ");
        return Err(format!("force push failed: {why}. Nothing was changed on the remote."));
    }
    Ok(text.lines().filter(|l| l.starts_with('+') || l.starts_with(' ') || l.starts_with("To ")).take(3).map(|l| line(l, 140)).collect::<Vec<_>>().join("\n"))
}

/// `git push --force-with-lease=<ref>:<expect>` of the local branch `br`.
pub fn lease_push(dir: &Path, remote: &str, br: &str, expect: &str) -> Result<String, String> {
    push_ref(dir, remote, br, &format!("refs/heads/{br}"), expect)
}

fn refused_arg(a: &crate::Args) -> Option<&'static str> {
    ["ref", "name", "mirror", "delete", "tags", "all"].into_iter().find(|k| a.0.get(*k).is_some_and(|v| !matches!(v, Value::Null | Value::Bool(false)) && v.as_str().is_none_or(|s| !s.trim().is_empty())))
}

fn remote_of(dir: &Path, br: &str) -> Result<(String, String), String> {
    let remote = git::run(dir, &["config", "--get", &format!("branch.{br}.remote")]).ok().filter(|o| o.ok).map(|o| o.text.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "origin".into());
    let url = git::remotes(dir).into_iter().find(|(n, _)| *n == remote).map(|x| x.1).ok_or_else(|| format!("remote {remote:?} does not exist: see repo remotes"))?;
    Ok((remote, url))
}

pub fn run(a: &crate::Args, go: bool) -> Result<String, String> {
    if let Some(k) = refused_arg(a) {
        return Err(format!("force=true replaces the current branch on its remote and nothing else; `{k}` (tags, other refs, mirror, delete, all) is not supported. Deleting a remote branch or tag stays unsupported."));
    }
    let dir = git::repo_dir(a.s("path"))?;
    let br = git::branch(&dir).ok_or("HEAD is detached: switch to the branch to force first")?;
    let (remote, url) = remote_of(&dir, &br)?;
    let ov = override_args(a)?;
    if let Some(k) = find_secret(&ov.reason) {
        return Err(format!("the reason looks like it contains a {k}; not sending it"));
    }
    let long_enough = ov.reason.trim().chars().count() >= REASON_MIN;
    if go && !long_enough {
        return Err(format!("a force push needs `reason`: why the rewrite is safe, {REASON_MIN} characters or more (stored in the audit log)"));
    }

    // 1. what the remote has now, and the same commit locally
    let rem = read_remote(&dir, &remote, &br)?;
    let seen = rem.sha.clone().ok_or_else(|| format!("branch {br} does not exist on {remote}: there is nothing to force, a plain push (without force) creates it"))?;
    let track = format!("refs/remotes/{remote}/{br}");
    let mut old = rev(&dir, &format!("{track}^{{commit}}"));
    if old.as_deref() != Some(seen.as_str()) {
        if go {
            return Err(format!("{remote}/{br} moved since the dry run: the remote is at {} and this clone last saw {}. Run the dry run again (it fetches), read what would disappear, then confirm.", short(&seen), old.as_deref().map(short).unwrap_or("nothing")));
        }
        let spec = format!("+refs/heads/{br}:{track}");
        let o = git::run_for(&dir, &["fetch", "--no-tags", "--no-recurse-submodules", &remote, &spec], NET)?;
        if !o.ok {
            return Err(format!("cannot fetch {remote}/{br}: {}", line(o.err.trim(), 200)));
        }
        old = rev(&dir, &format!("{track}^{{commit}}"));
    }
    let old = old.ok_or_else(|| format!("{remote}/{br} could not be read after the fetch"))?;
    let local = rev(&dir, "HEAD^{commit}").ok_or("the repository has no commit yet")?;
    if local == old {
        return Err(format!("nothing to force: {br} is already what {remote} has"));
    }
    if is_ancestor(&dir, &old, &local) {
        return Err(format!("{br} only adds commits to {remote}/{br}: a plain push (action=push without force) does it, force is not needed"));
    }

    // 2. what the push would do
    let behind = is_ancestor(&dir, &local, &old);
    let base = git::run(&dir, &["merge-base", &old, &local]).ok().filter(|o| o.ok).map(|o| o.text.trim().to_string()).filter(|s| !s.is_empty());
    let gone = count(&dir, &old, &local);
    let added = count(&dir, &local, &old);
    let gone_list = git::ok(&dir, &["log", "--format=%h %s", &format!("-n{LIST_MAX}"), &old, "--not", &local, "--"]).unwrap_or_default();
    let same = git::run(&dir, &["cherry", &old, &local]).ok().filter(|o| o.ok).map(|o| o.text.lines().filter(|l| l.starts_with('-')).count()).unwrap_or(0);
    let mine = git::run(&dir, &["config", "--get", "user.email"]).ok().filter(|o| o.ok).map(|o| o.text.trim().to_lowercase()).unwrap_or_default();
    let authors = git::ok(&dir, &["log", "--format=%ae%x1f%an", &old, "--not", &local, "--"]).unwrap_or_default();
    let mut others: Vec<String> = Vec::new();
    let mut n_others = 0;
    for l in authors.lines() {
        if let Some((e, n)) = l.split_once('\x1f') {
            if e.to_lowercase() != mine {
                n_others += 1;
                if !others.iter().any(|x| x == n) && others.len() < 5 {
                    others.push(line(n, 40));
                }
            }
        }
    }
    let dirty = git::ok(&dir, &["status", "--porcelain=v1", "-uno", "-z"]).map(|s| s.split('\0').filter(|x| !x.is_empty()).count()).unwrap_or(0);
    let (is_default, guessed) = match &rem.default {
        Some(d) => (*d == br, false),
        None => (br == "main" || br == "master", true),
    };

    let relation = if behind {
        format!("relation: rollback: {br} is {gone} commit(s) behind the remote head and adds nothing; the push removes them from the remote")
    } else if base.is_none() {
        "relation: no common ancestor: the two histories are unrelated, every commit on the remote branch is replaced".to_string()
    } else if same > 0 {
        format!("relation: rewrite: common ancestor {}, {same} of {added} added commit(s) carry the same change as a removed one (amend, reword, rebase)", short(base.as_deref().unwrap_or("")))
    } else {
        format!("relation: diverged: common ancestor {}, no added commit repeats a removed change", short(base.as_deref().unwrap_or("")))
    };

    let mut findings = Vec::new();
    if is_default {
        findings.push(Finding { kind: "name".into(), id: format!("default-branch:{br}"), text: format!("{br} is the default branch of {remote}; replacing it changes what everyone clones") });
    }
    if base.is_none() {
        findings.push(Finding { kind: "name".into(), id: format!("unrelated-history:{br}"), text: format!("no common ancestor with {remote}/{br}: the whole remote history would be replaced") });
    }
    let sp = gate::split(findings, &ov.accept);
    let mut g = push_gate(&dir, &url, &ov);
    g.notes.retain(|n| !(n.starts_with("accept entry \"default-branch:") || n.starts_with("accept entry \"unrelated-history:")));
    let mut blocks: Vec<String> = Vec::new();
    if !sp.blocking.is_empty() {
        blocks.push(format!("{}\nTo go on, name {}: accept=[{}] and reason=why (echoed and audited).", gate::list(&sp.blocking, 4), if sp.blocking.len() == 1 { "it" } else { "them" }, sp.blocking.iter().map(|f| format!("{:?}", f.id)).collect::<Vec<_>>().join(", ")));
    }
    if let Some(b) = &g.block {
        blocks.push(b.clone());
    }
    let mut accepted = sp.accepted.clone();
    accepted.extend(g.accepted.iter().cloned());
    let mut extra = ov.json(&accepted);
    extra["force"] = json!(true);
    extra["branch"] = json!(br);
    extra["remote"] = json!(remote);
    extra["old"] = json!(old);
    extra["new"] = json!(local);
    extra["removed"] = json!(gone);
    extra["added"] = json!(added);
    extra["default_branch"] = json!(is_default);
    extra["blocked"] = json!(!blocks.is_empty());
    if !go || !blocks.is_empty() {
        gate::audit("force-push", &dir, !go, extra.clone());
    }

    if !go {
        let mut l = vec![
            format!("FORCE push {br} to {remote} ({url}): the remote branch is replaced, not extended"),
            format!("remote now: {} {}", short(&old), subject(&dir, &old)),
            format!("local head: {} {}", short(&local), subject(&dir, &local)),
            format!("commits that disappear from the remote: {gone}"),
        ];
        l.extend(gone_list.lines().map(|x| format!("  {}", line(x, 100))));
        if gone > LIST_MAX {
            l.push(format!("  (+{} more)", gone - LIST_MAX));
        }
        l.push(format!("commits added to the remote: {added}"));
        l.push(relation);
        if n_others > 0 {
            l.push(format!("warning: {n_others} of the disappearing commit(s) are by other authors ({}): their work leaves the remote branch", others.join(", ")));
        }
        l.push(format!("target is the default branch of the remote: {}{}", if is_default { "yes" } else { "no" }, if guessed { " (the remote did not say; guessed from the name)" } else { "" }));
        l.push(format!("lease: --force-with-lease=refs/heads/{br}:{old} (never --force: it fails if the remote moved after this plan)"));
        l.push(format!("backup: the remote head {} is saved first as refs/gitforge/backup/<timestamp>-force-{}; action=undo lists it and plans the push back", short(&old), br.replace('/', "-")));
        if dirty > 0 {
            l.push(format!("warning: {dirty} uncommitted file(s) in the work tree; they are not part of the push"));
        }
        l.extend(g.notes.iter().cloned());
        l.extend(ov.echo(&sp.accepted));
        for b in &blocks {
            l.push(format!("BLOCKED: {b}"));
        }
        l.push(format!("confirm=true needs reason=<why the rewrite is safe, {REASON_MIN} characters or more> as well"));
        return Ok(dry(&l, !blocks.is_empty()));
    }
    if !blocks.is_empty() {
        return Err(format!("not force-pushed: {}", blocks.join("\n")));
    }
    let note = format!("remote head of {br} before a force push; reason: {}", ov.reason);
    let b = backup::record_force(&dir, &br, &remote, &old, &local, &note)?;
    let summary = lease_push(&dir, &remote, &br, &old).map_err(|e| format!("{e}\nbackup {} of the old remote head was kept (action=undo id={}).", b.id, b.id))?;
    let mut done = extra;
    done["backup"] = json!(b.id);
    gate::audit("force-push", &dir, false, done);
    let mut r = format!("force-pushed {br} to {remote}: {} -> {} ({gone} commit(s) removed, {added} added)\nbackup {} holds the old remote head; action=undo id={} plans the push back", short(&old), short(&local), b.id, b.id);
    if !summary.is_empty() {
        r.push('\n');
        r.push_str(&summary);
    }
    for n in &g.notes {
        r.push('\n');
        r.push_str(n);
    }
    r.extend(ov.echo(&sp.accepted).map(|e| format!("\n{e}")));
    Ok(r)
}

/// `undo` of a `force` backup: push the saved head back, with a lease on the sha the force push left there.
pub fn undo(dir: &Path, e: &Entry, go: bool) -> Result<String, String> {
    let (remote, br) = (e.remote.as_str(), e.branch.as_str());
    if remote.is_empty() || br.is_empty() || e.new.is_empty() {
        return Err(format!("backup {} has no remote, branch or pushed sha in its log line: restore it by hand with `git push --force-with-lease=<ref>:<sha> <remote> {}:refs/heads/<branch>`", e.id, e.sha));
    }
    let cur = read_remote(dir, remote, br)?.sha.ok_or_else(|| format!("branch {br} no longer exists on {remote}: nothing to restore over; push {} to it with a plain push if wanted", short(&e.sha)))?;
    if cur == e.sha {
        return Err(format!("{br} on {remote} is already at {}, not at the state this force push left ({}): nothing to restore", short(&e.sha), short(&e.new)));
    }
    if cur != e.new {
        return Err(format!("{br} on {remote} moved after the force push: it is at {}, the force push left {}. Restoring {} would delete the commits pushed since; fetch and look at them first.", short(&cur), short(&e.new), short(&e.sha)));
    }
    let have_cur = rev(dir, &format!("{cur}^{{commit}}")).is_some();
    let gone = if have_cur { count(dir, &cur, &e.sha) } else { 0 };
    let back = count(dir, &e.sha, &cur);
    let mut l = vec![
        format!("force-push {} back to {remote} {br} (backup {}, made before the force push; replaces {} {})", short(&e.sha), e.id, short(&cur), subject(dir, &cur)),
        if have_cur { format!("commits that disappear from the remote: {gone}; commits that come back: {back}") } else { "the replaced commits are not in this clone: fetch to count them".to_string() },
        format!("lease: --force-with-lease=refs/heads/{br}:{cur}"),
        "the local branch is not moved: afterwards it differs from the remote (reset or pull by hand)".to_string(),
        if have_cur { "the state that is replaced is saved first as a backup, so this can be undone too".to_string() } else { "the replaced state is not in this clone, so no backup of it can be made".to_string() },
    ];
    if !go {
        l.push("hooks do not run".into());
        return Ok(dry(&l, false));
    }
    let saved = if have_cur { Some(backup::record_force(dir, br, remote, &cur, &e.sha, &format!("remote head before restoring {}", e.id))?) } else { None };
    let summary = push_ref(dir, remote, br, &e.sha, &cur)?;
    gate::audit("undo", dir, false, json!({"restored": e.id, "saved_as": saved.as_ref().map(|s| s.id.clone()), "force": true, "reason": format!("undo of {}", e.id), "branch": br, "remote": remote, "old": cur, "new": e.sha}));
    let mut r = format!("restored {remote} {br} to {}\n{}", short(&e.sha), summary);
    if let Some(s) = saved {
        r.push_str(&format!("\nthe state before is saved as {}; action=undo id={} goes back", s.id, s.id));
    }
    Ok(r)
}
