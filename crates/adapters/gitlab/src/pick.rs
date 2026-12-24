//! Writes that move HEAD or the stash: `reset`, `stash` (push, apply, pop, drop), `cherry-pick` and `revert`. Each is a
//! dry run until `confirm=true`, and each saves where it was first (see `backup`). A conflict is returned in the form
//! of `repo conflicts` with the next steps (`step=continue` or `step=abort`).

use std::path::Path;

use serde_json::json;

use crate::backup;
use crate::git;
use crate::state;
use crate::text::{cut_chars, line, ok_ref};

fn plan(lines: Vec<String>, go: bool) -> String {
    if go { lines.join("\n") } else { format!("DRY RUN, nothing was changed.\n{}\nTo do it, call again with confirm=true.", lines.join("\n")) }
}

/// The commit a ref names, or an error that says so.
pub fn commit_of(dir: &Path, r: &str) -> Result<String, String> {
    ok_ref(r)?;
    let spec = format!("{r}^{{commit}}");
    let o = git::run(dir, &["rev-parse", "--verify", "-q", spec.as_str()])?;
    if o.ok { Ok(o.text.trim().to_string()) } else { Err(format!("not a commit: {r:?}")) }
}

fn subjects(dir: &Path, range: &str, n: usize) -> Vec<String> {
    let ns = format!("-n{n}");
    git::ok(dir, &["log", "--format=%h %s", ns.as_str(), range, "--"]).unwrap_or_default().lines().map(|l| line(l, 90)).collect()
}

pub fn reset(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let target = a.s("ref").ok_or("`ref` is required: the commit to reset to (HEAD~1, a sha, a branch)")?;
    let kind = a.s("kind").unwrap_or("mixed");
    if !["soft", "mixed", "hard"].contains(&kind) {
        return Err(format!("`kind` is soft, mixed or hard, not {kind:?}"));
    }
    state::require_idle(&dir)?;
    let sha = commit_of(&dir, target)?;
    let cur = git::ok(&dir, &["rev-parse", "--verify", "HEAD"]).map_err(|_| "the repository has no commit yet".to_string())?.trim().to_string();
    if sha == cur && kind != "hard" {
        return Err("HEAD is already there: nothing to reset".into());
    }
    let br = git::branch(&dir).unwrap_or_else(|| "(detached HEAD)".into());
    let leaving = subjects(&dir, &format!("{sha}..HEAD"), 8);
    let coming = subjects(&dir, &format!("HEAD..{sha}"), 4);
    let lost = git::ok(&dir, &["diff", "--name-only", "-z", "--no-ext-diff", "HEAD", "--"])?;
    let lost: Vec<&str> = lost.split('\0').filter(|s| !s.is_empty()).collect();
    let mut l = vec![format!("{kind} reset of {br} from {} to {} {}", &cur[..7], &sha[..7], cut_chars(&line(&git::ok(&dir, &["log", "-1", "--format=%s", &sha, "--"])?, 80), 80))];
    if !leaving.is_empty() {
        l.push(format!("commits leaving the branch: {}", leaving.join(" | ")));
    }
    if !coming.is_empty() {
        l.push(format!("commits coming in: {}", coming.join(" | ")));
    }
    match kind {
        "soft" => l.push("the index and the files stay as they are".into()),
        "mixed" => l.push("the index follows the commit, the files stay as they are".into()),
        _ => l.push(if lost.is_empty() { "hard: the files follow the commit; no uncommitted tracked change to lose".into() } else { format!("hard: {} uncommitted tracked file(s) are overwritten: {}", lost.len(), lost.iter().take(10).map(|f| cut_chars(f, 60)).collect::<Vec<_>>().join(", ")) }),
    }
    l.push("a backup ref of HEAD is made first (action=undo lists it)".into());
    if kind == "hard" && !lost.is_empty() {
        l.push("the uncommitted changes are saved as a second backup and can be put into the stash by undo".into());
    }
    if !go {
        return Ok(plan(l, false));
    }
    let b = backup::record_head(&dir, "reset", &format!("{kind} reset to {}", &sha[..7]))?;
    let w = if kind == "hard" { backup::record_worktree(&dir, "reset-worktree", "uncommitted changes before a hard reset")? } else { None };
    git::ok(&dir, &["reset", &format!("--{kind}"), "-q", &sha])?;
    crate::gate::audit("reset", &dir, false, json!({"kind": kind, "to": sha, "backup": b.id}));
    Ok(format!("reset {br} to {} ({kind})\nbackup {}{}; action=undo id={} restores it", &sha[..7], b.id, w.map(|w| format!(" and {} (uncommitted changes)", w.id)).unwrap_or_default(), b.id))
}

fn stat(dir: &Path, args: &[&str]) -> String {
    let o = git::ok(dir, args).unwrap_or_default();
    let v: Vec<&str> = o.lines().filter(|l| !l.trim().is_empty()).collect();
    let n = v.len();
    let mut s: Vec<String> = v.iter().take(12).map(|l| line(l, 100)).collect();
    if n > 12 {
        s.push(format!("... and {} more", n - 12));
    }
    s.join("\n")
}

/// `stash step=push msg=... [files] | apply | pop | drop [id=N]`. Drop and pop first save the stash commit as a
/// backup (kind `stash`), so `undo` can put it back into the stash list.
pub fn stash(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let step = a.s("step").ok_or("`step` is required: push, apply, pop or drop")?;
    if !["push", "apply", "pop", "drop"].contains(&step) {
        return Err(format!("`step` of stash is push, apply, pop or drop, not {step:?}"));
    }
    if step == "push" {
        let msg = a.raw("msg").ok_or("`msg` is required: what the stash is for")?;
        if msg.len() > 200 || msg.contains('\n') {
            return Err("`msg` of a stash is one line of at most 200 bytes".into());
        }
        if let Some(k) = crate::text::find_secret(msg) {
            return Err(format!("the message looks like it contains a {k}; not using it"));
        }
        let files = a.list("files");
        for f in &files {
            crate::text::ok_rel(f)?;
        }
        let mut diff = vec!["diff", "--name-status", "--no-ext-diff", "HEAD", "--"];
        diff.extend(files.iter().map(String::as_str));
        let changed = git::ok(&dir, &diff).map_err(|_| "the repository has no commit yet: nothing to stash".to_string())?;
        if changed.trim().is_empty() {
            return Err("nothing to stash: no tracked file has uncommitted changes".into());
        }
        let n = changed.lines().count();
        if !go {
            return Ok(plan(vec![format!("stash {n} changed file(s) as {:?}, the files go back to HEAD", line(msg, 80)), stat(&dir, &diff)], false));
        }
        let mut args = vec!["stash", "push", "-q", "-m", msg];
        if !files.is_empty() {
            args.push("--");
            args.extend(files.iter().map(String::as_str));
        }
        git::ok(&dir, &args)?;
        crate::gate::audit("stash-push", &dir, false, json!({"files": n}));
        return Ok(format!("stashed {n} file(s) as stash@{{0}}: {}\naction=stash step=pop id=0 brings them back", line(msg, 80)));
    }
    let k = match a.s("id") {
        None => 0,
        Some(s) => s.parse::<usize>().map_err(|_| "`id` of a stash is its number, 0 for the newest")?,
    };
    let name = format!("stash@{{{k}}}");
    let sha = git::run(&dir, &["rev-parse", "--verify", "-q", &name])?;
    if !sha.ok {
        let have = git::ok(&dir, &["stash", "list", "--format=%gd"])?.lines().count();
        return Err(format!("no {name}: the repository has {have} stash entr{}", if have == 1 { "y" } else { "ies" }));
    }
    let sha = sha.text.trim().to_string();
    let subj = git::ok(&dir, &["log", "-1", "--format=%s", &sha, "--"])?;
    let files = stat(&dir, &["stash", "show", "--name-status", &name]);
    if step != "drop" {
        state::require_idle(&dir)?;
    }
    if !go {
        let what = match step {
            "apply" => "put the changes back, the stash stays",
            "pop" => "put the changes back and remove the entry (kept as a backup)",
            _ => "remove the entry; the stash commit is kept as a backup and `undo` restores it",
        };
        return Ok(plan(vec![format!("{step} {name} {}: {what}", line(&subj, 80)), files], false));
    }
    let b = if step != "apply" { Some(backup::record(&dir, &format!("stash-{step}"), "stash", &sha, &line(&subj, 120))?) } else { None };
    let o = git::run(&dir, &["-c", "user.useConfigOnly=true", "stash", step, "-q", &name])?;
    crate::gate::audit(&format!("stash-{step}"), &dir, false, json!({"stash": name}));
    let bl = b.map(|b| format!("\nbackup {} (action=undo id={} puts it back into the stash list)", b.id, b.id)).unwrap_or_default();
    if !o.ok {
        if state::in_progress(&dir).is_some() || git::ok(&dir, &["diff", "--name-only", "--diff-filter=U"]).map(|s| !s.trim().is_empty()).unwrap_or(false) {
            return state::stopped(&dir, &format!("{step} {name} conflicts with the files here")).map(|s| format!("{s}\nthe stash entry is kept{bl}"));
        }
        return Err(format!("stash {step} failed: {}{bl}", line(&format!("{} {}", o.err, o.text), 240)));
    }
    Ok(format!("{step} {name} done: {}{bl}", line(&subj, 80)))
}

/// `cherry-pick ref=<commit>` or `revert ref=<commit>`; `step=continue|abort|skip` for one that stopped. The dry run
/// shows the diffstat. Merge commits are refused.
pub fn pick(a: &crate::Args, go: bool, op: &'static str) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    if let Some(step) = a.s("step") {
        return crate::rebase::proceed(&dir, op, step, go);
    }
    state::require_idle(&dir)?;
    let r = a.s("ref").ok_or_else(|| format!("`ref` is required: the commit to {op}"))?;
    let sha = commit_of(&dir, r)?;
    let parents = git::ok(&dir, &["rev-list", "--parents", "-n", "1", &sha])?.split_whitespace().count() - 1;
    if parents > 1 {
        return Err(format!("{} is a merge commit: {op} of a merge needs a chosen parent and is not offered", &sha[..7]));
    }
    let head = git::ok(&dir, &["rev-parse", "--verify", "HEAD"]).map_err(|_| "the repository has no commit yet".to_string())?.trim().to_string();
    if op == "cherry-pick" && git::run(&dir, &["merge-base", "--is-ancestor", &sha, &head])?.ok {
        return Err(format!("{} is already in the history of HEAD: nothing to pick", &sha[..7]));
    }
    if op == "cherry-pick" {
        // `git cherry` marks a commit with `-` when an equal patch is already in the other branch
        let parent = format!("{sha}^");
        let c = git::ok(&dir, &["cherry", "HEAD", &sha, &parent]).unwrap_or_default();
        if c.lines().any(|l| l.starts_with("- ")) {
            return Err(format!("an equivalent change of {} is already in HEAD: nothing to pick", &sha[..7]));
        }
    }
    let br = git::branch(&dir).unwrap_or_else(|| "(detached HEAD)".into());
    let subj = git::ok(&dir, &["log", "-1", "--format=%h %s", &sha, "--"])?;
    let stats = stat(&dir, &["show", "--format=", "--stat", "--no-ext-diff", "--no-color", &sha]);
    let dirty = git::ok(&dir, &["status", "--porcelain=v1", "-uno", "-z"])?.split('\0').filter(|s| !s.is_empty()).count();
    if !go {
        let mut l = vec![format!("{op} {} onto {br}{}", line(&subj, 100), if op == "revert" { " (the new commit undoes it)" } else { "" }), stats];
        if dirty > 0 {
            l.push(format!("{dirty} uncommitted file(s) in the way: git refuses if the commit touches them"));
        }
        l.push("a backup ref of HEAD is made first; on a conflict the answer lists the files and `step=continue|abort` goes on".into());
        return Ok(plan(l, false));
    }
    let b = backup::record_head(&dir, op, &format!("HEAD on {br} before {op} of {}", &sha[..7]))?;
    crate::gate::audit(op, &dir, false, json!({"commit": sha}));
    let args: Vec<&str> = if op == "revert" { vec!["-c", "user.useConfigOnly=true", "revert", "--no-edit", &sha] } else { vec!["-c", "user.useConfigOnly=true", "cherry-pick", &sha] };
    let o = git::run_env(&dir, &args, &[], std::time::Duration::from_secs(120))?;
    crate::rebase::finish(&dir, &o, &format!("{op} of {}", &sha[..7]), Some(&b))
}
