//! `rebase` as a plan. No editor ever opens: the plan is an argument (`plan=["pick abc1234", "reword def5678 new
//! subject", "fixup 9abcdef", "drop 1234abc"]`), turned into a todo file that a generated one-line script
//! (`GIT_SEQUENCE_EDITOR`) copies over git's own. Without `plan` every commit is a pick. A dry run shows the plan, with
//! `confirm=true` it runs: backup ref first, autostash, refuses commits that exist on a remote branch unless
//! `accept=["commit:abc1234"]` and `reason` name them, stops on a conflict and returns the conflict report.
//! `step=continue|abort|skip` goes on, or gives up. The same steps serve `cherry-pick` and `revert`.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::backup;
use crate::gate::{self, Finding};
use crate::git;
use crate::pick::commit_of;
use crate::state;
use crate::text::{cut_chars, find_secret, line};

const ACTIONS: [&str; 6] = ["pick", "reword", "squash", "fixup", "drop", "edit"];

pub struct Item {
    pub action: String,
    pub sha: String,
    pub subject: String,
    pub msg: Option<String>,
    pub published: bool,
}

fn plan_text(lines: Vec<String>, go: bool) -> String {
    if go { lines.join("\n") } else { format!("DRY RUN, nothing was changed.\n{}\nTo do it, call again with confirm=true.", lines.join("\n")) }
}

/// The commits of `onto..HEAD`, oldest first: (sha, subject, on a remote branch).
fn range(dir: &Path, onto: &str) -> Result<Vec<(String, String, bool)>, String> {
    let r = format!("{onto}..HEAD");
    if git::ok(dir, &["rev-list", "--merges", "--count", &r, "--"])?.trim() != "0" {
        return Err("the range holds merge commits; rebasing merges is not offered. Use `base` of a commit after the last merge, or merge by hand.".into());
    }
    let all = git::ok(dir, &["log", "--reverse", "--format=%H%x1f%s", &r, "--"])?;
    let local: Vec<String> = git::ok(dir, &["rev-list", &r, "--not", "--remotes"])?.lines().map(String::from).collect();
    let v: Vec<(String, String, bool)> = all.lines().filter_map(|l| l.split_once('\x1f')).map(|(h, s)| (h.to_string(), line(s, 120), !local.iter().any(|x| x == h))).collect();
    if v.len() > 200 {
        return Err(format!("{} commits in the range; at most 200 per plan", v.len()));
    }
    Ok(v)
}

/// `["reword abc1234 new subject", "fixup def5678"]` against the commits of the range.
pub fn parse_plan(lines: &[String], commits: &[(String, String, bool)]) -> Result<Vec<Item>, String> {
    let mut items: Vec<Item> = Vec::new();
    for l in lines {
        let l = l.trim();
        let mut it = l.splitn(3, char::is_whitespace);
        let action = it.next().unwrap_or("");
        if !ACTIONS.contains(&action) {
            return Err(format!("plan line {l:?}: the action is one of {}", ACTIONS.join(", ")));
        }
        let tok = it.next().filter(|t| !t.is_empty()).ok_or_else(|| format!("plan line {l:?}: `{action} <commit>` needs a commit"))?;
        let msg = it.next().map(str::trim).filter(|m| !m.is_empty()).map(String::from);
        let found: Vec<&(String, String, bool)> = if tok.len() >= 4 { commits.iter().filter(|c| c.0.starts_with(tok)).collect() } else { Vec::new() };
        let c = match found.as_slice() {
            [c] => *c,
            [] => return Err(format!("plan line {l:?}: {tok:?} is not one of the commits to rebase (at least 4 characters of the sha; see the plan view)")),
            _ => return Err(format!("plan line {l:?}: {tok:?} matches several commits; use more characters")),
        };
        if items.iter().any(|i| i.sha == c.0) {
            return Err(format!("commit {} appears twice in the plan", &c.0[..7]));
        }
        match (action, &msg) {
            ("reword", None) => return Err(format!("plan line {l:?}: reword needs the new message after the commit")),
            ("reword", Some(m)) => {
                if m.len() > 5000 {
                    return Err("a message is longer than 5000 bytes".into());
                }
                if let Some(k) = find_secret(m) {
                    return Err(format!("the message in {l:?} looks like it contains a {k}; not using it"));
                }
            }
            (_, Some(_)) => return Err(format!("plan line {l:?}: only reword takes a message")),
            _ => {}
        }
        items.push(Item { action: action.into(), sha: c.0.clone(), subject: c.1.clone(), msg, published: c.2 });
    }
    if let Some(m) = commits.iter().find(|c| !items.iter().any(|i| i.sha == c.0)) {
        return Err(format!("commit {} {} is not in the plan: add `pick {}` to keep it or `drop {}` to remove it", &m.0[..7], cut_chars(&m.1, 50), &m.0[..7], &m.0[..7]));
    }
    if let Some(first) = items.iter().find(|i| i.action != "drop") {
        if first.action == "squash" || first.action == "fixup" {
            return Err(format!("the first kept commit {} cannot be a {}: there is nothing before it to squash into", &first.sha[..7], first.action));
        }
    }
    Ok(items)
}

fn quote_sh(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The todo text; a reworded commit becomes `pick` plus an `exec` that rewrites its message from a file, placed after
/// any squash or fixup that follows it.
fn todo(items: &[Item], msg_files: &[Option<String>]) -> String {
    let mut o = String::new();
    let mut pending: Option<&String> = None;
    for (n, i) in items.iter().enumerate() {
        if !matches!(i.action.as_str(), "squash" | "fixup") {
            if let Some(f) = pending.take() {
                o.push_str(&exec_line(f));
            }
        }
        let verb = if i.action == "reword" { "pick" } else { i.action.as_str() };
        o.push_str(&format!("{verb} {} {}\n", i.sha, i.subject));
        if let Some(Some(f)) = msg_files.get(n) {
            pending = Some(f);
        }
    }
    if let Some(f) = pending {
        o.push_str(&exec_line(f));
    }
    o
}

fn exec_line(file: &str) -> String {
    format!("exec git -c core.hooksPath=/dev/null -c user.useConfigOnly=true commit --amend --no-verify -q -F {}\n", quote_sh(file))
}

fn view(dir: &Path, br: &str, onto: &str, items: &[Item], dirty: usize, jm: bool) -> String {
    if jm {
        let rows: Vec<Value> = items.iter().enumerate().map(|(n, i)| json!({"n": n + 1, "action": i.action, "sha": i.sha, "short": &i.sha[..7], "subject": i.subject, "message": i.msg, "published": i.published})).collect();
        return json!({"view": "rebase_plan", "branch": br, "onto": onto, "commits": rows, "uncommitted_files": dirty, "actions": ACTIONS}).to_string();
    }
    let _ = dir;
    let mut l = vec![format!("rebase {br} onto {}: {} commit{}", &onto[..7], items.len(), if items.len() == 1 { "" } else { "s" })];
    for (n, i) in items.iter().enumerate() {
        l.push(format!("  {} {} {} {}{}{}", n + 1, i.action, &i.sha[..7], cut_chars(&i.subject, 70), i.msg.as_ref().map(|m| format!(" -> {}", cut_chars(m, 60))).unwrap_or_default(), if i.published { "  [on a remote branch]" } else { "" }));
    }
    l.push(format!("actions: {}; pass plan=[\"<action> <sha>\", ...] with every commit once, in the order you want", ACTIONS.join(", ")));
    l
        .into_iter()
        .chain([if dirty > 0 { format!("autostash: {dirty} uncommitted file(s) are stashed and put back afterwards") } else { "worktree clean".into() }])
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn run(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    if let Some(step) = a.s("step") {
        return proceed(&dir, "rebase", step, go);
    }
    state::require_idle(&dir)?;
    let jm = a.s("as") == Some("json");
    let br = git::branch(&dir).ok_or("HEAD is detached: switch to a branch first")?;
    let onto_arg = a.s("onto").or_else(|| a.s("base")).ok_or("`base` is required: the commit or branch to rebase onto")?;
    let onto = commit_of(&dir, onto_arg)?;
    let commits = range(&dir, &onto)?;
    if commits.is_empty() {
        return Ok(format!("nothing to rebase: every commit of {br} is already in {onto_arg}"));
    }
    let plan_lines = a.list("plan");
    let items = if plan_lines.is_empty() {
        commits.iter().map(|c| Item { action: "pick".into(), sha: c.0.clone(), subject: c.1.clone(), msg: None, published: c.2 }).collect()
    } else {
        parse_plan(&plan_lines, &commits)?
    };
    let dirty = git::ok(&dir, &["status", "--porcelain=v1", "-uno", "-z"])?.split('\0').filter(|s| !s.is_empty()).count();
    let published: Vec<&Item> = items.iter().filter(|i| i.published).collect();
    let accept = a.list("accept");
    let reason = a.raw("reason").map(|r| line(r, 300)).unwrap_or_default();
    gate::check_accept(&accept, Some(&reason).filter(|r| !r.is_empty()).map(String::as_str))?;
    let findings: Vec<Finding> = published.iter().map(|i| Finding { kind: "commit".into(), id: format!("commit:{}", &i.sha[..7]), text: format!("{} {} is on a remote branch", &i.sha[..7], cut_chars(&i.subject, 60)) }).collect();
    let sp = gate::split(findings, &accept);
    if !go {
        let mut t = view(&dir, &br, &onto, &items, dirty, jm);
        if jm {
            let mut v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
            v["blocked"] = json!(sp.blocking.iter().map(|f| f.id.clone()).collect::<Vec<_>>());
            return Ok(v.to_string());
        }
        if !sp.blocking.is_empty() {
            t.push_str(&format!("\nBLOCKED: {} commit(s) are on a remote branch, and rewriting published history is refused:\n  {}\nTo do it anyway name them: accept=[{}] and reason=why (echoed and audited).", sp.blocking.len(), gate::list(&sp.blocking, 8), sp.blocking.iter().take(8).map(|f| format!("{:?}", f.id)).collect::<Vec<_>>().join(", ")));
        } else if !sp.accepted.is_empty() {
            t.push_str(&format!("\noverride: accepted {} published commit(s) because: {reason}", sp.accepted.len()));
        }
        t.push_str("\na backup ref of HEAD is made first (action=undo lists it); on a conflict the answer lists the files and `step=continue|abort` goes on");
        return Ok(plan_text(vec![t], false));
    }
    if !sp.blocking.is_empty() {
        gate::audit("rebase", &dir, false, json!({"blocked": sp.blocking.iter().map(|f| f.id.clone()).collect::<Vec<_>>()}));
        return Err(format!("not rebased: {} commit(s) are on a remote branch:\n  {}\nRewriting published history is refused. If it is really meant: accept=[{}] and reason=why.", sp.blocking.len(), gate::list(&sp.blocking, 8), sp.blocking.iter().take(8).map(|f| format!("{:?}", f.id)).collect::<Vec<_>>().join(", ")));
    }
    gate::audit("rebase", &dir, false, json!({"branch": br, "onto": onto, "commits": items.len(), "accept": accept, "reason": reason, "accepted": sp.accepted.iter().map(|(f, _)| f.id.clone()).collect::<Vec<_>>()}));
    let b = backup::record_head(&dir, "rebase", &format!("rebase of {br} onto {}", &onto[..7]))?;
    let folder = backup::state_folder(&dir)?;
    let tag = &b.id;
    let mut msg_files = Vec::new();
    for (n, i) in items.iter().enumerate() {
        msg_files.push(match &i.msg {
            Some(m) => {
                let f = folder.join(format!("rebase-msg-{tag}-{n}.txt"));
                std::fs::write(&f, format!("{m}\n")).map_err(|e| format!("cannot write {}: {e}", f.display()))?;
                Some(f.display().to_string())
            }
            None => None,
        });
    }
    let todo_file = folder.join(format!("rebase-todo-{tag}.txt"));
    std::fs::write(&todo_file, todo(&items, &msg_files)).map_err(|e| format!("cannot write {}: {e}", todo_file.display()))?;
    let script = write_script(&folder, tag, &todo_file)?;
    let o = git::run_env(&dir, &["-c", "user.useConfigOnly=true", "rebase", "-i", "--autostash", "--no-autosquash", &onto], &[("GIT_SEQUENCE_EDITOR", script.as_str())], Duration::from_secs(300))?;
    finish(&dir, &o, &format!("rebase of {br} onto {}", &onto[..7]), Some(&b))
}

/// The one-line script git runs instead of an editor: it copies the prepared todo over git's own.
fn write_script(folder: &Path, tag: &str, todo: &Path) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let f = folder.join(format!("rebase-seq-{tag}.sh"));
    std::fs::write(&f, format!("#!/bin/sh\ncat {} > \"$1\"\n", quote_sh(&todo.display().to_string()))).map_err(|e| format!("cannot write {}: {e}", f.display()))?;
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    Ok(f.display().to_string())
}

/// The answer after git returned: done, stopped on a conflict or an `edit`, or a plain error.
pub fn finish(dir: &Path, o: &git::Out, what: &str, b: Option<&backup::Entry>) -> Result<String, String> {
    let said = format!("{}\n{}", o.text, o.err);
    let backup_line = b.map(|b| format!("\nbackup {} (action=undo id={} goes back)", b.id, b.id)).unwrap_or_default();
    if let Some(p) = state::in_progress(dir) {
        if p.op != "bisect" {
            return state::stopped(dir, &format!("{what} stopped{}", if p.detail.is_empty() { String::new() } else { format!(" at step {}", p.detail) })).map(|s| format!("{s}{backup_line}"));
        }
    }
    if !o.ok {
        let why = said.lines().filter(|l| !l.trim().is_empty()).take(5).map(|l| line(l, 160)).collect::<Vec<_>>().join(" / ");
        return Err(format!("{what} failed: {why}{backup_line}"));
    }
    let head = git::ok(dir, &["log", "-1", "--format=%h %s"])?.trim().to_string();
    let mut r = format!("{what} done: HEAD {}", cut_chars(&head, 100));
    if said.to_lowercase().contains("autostash") && said.to_lowercase().contains("conflict") {
        r.push_str("\nyour uncommitted changes conflict with the result: they are kept in stash@{0} (see `repo stash`)");
    }
    r.push_str(&backup_line);
    Ok(r)
}

/// `step=continue|abort|skip` for the operation in progress (`rebase`, `cherry-pick`, `revert`).
pub fn proceed(dir: &Path, op: &str, step: &str, go: bool) -> Result<String, String> {
    if !["continue", "abort", "skip"].contains(&step) {
        return Err(format!("`step` is continue, abort or skip, not {step:?}"));
    }
    match state::in_progress(dir) {
        Some(p) if p.op == op => {}
        _ => return Err(format!("no {op} is in progress: nothing to {step}")),
    }
    if step == "continue" {
        let left = git::ok(dir, &["diff", "--name-only", "--diff-filter=U", "-z", "--no-ext-diff"])?;
        let left: Vec<&str> = left.split('\0').filter(|s| !s.is_empty()).collect();
        if !left.is_empty() {
            return Err(format!("{} file(s) are still conflicted: {}. Resolve each with action=resolve, then continue.", left.len(), left.iter().take(10).cloned().collect::<Vec<_>>().join(", ")));
        }
    }
    let said = match step {
        "continue" => format!("{op}: commit what is resolved and go on"),
        "skip" => format!("{op}: drop the commit being applied and go on"),
        _ => format!("{op}: give up; HEAD returns to where it was before and an autostash is put back"),
    };
    if !go {
        return Ok(plan_text(vec![said], false));
    }
    let b = if step == "abort" { backup::record_head(dir, &format!("{op}-abort"), "HEAD when the operation was given up").ok() } else { None };
    let flag = format!("--{step}");
    let o = git::run_env(dir, &["-c", "user.useConfigOnly=true", op, &flag], &[], Duration::from_secs(300))?;
    if step == "abort" {
        if !o.ok {
            return Err(format!("{op} --abort failed: {}", line(&format!("{} {}", o.text, o.err), 200)));
        }
        return Ok(format!("{op} aborted; HEAD is back at {}{}", git::ok(dir, &["log", "-1", "--format=%h %s"])?.trim(), b.map(|b| format!("\nbackup {} of the state it was in", b.id)).unwrap_or_default()));
    }
    finish(dir, &o, op, None)
}
