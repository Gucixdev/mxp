//! Tool `change`: the only tool that writes. Every action returns a plan unless `confirm=true`.
//! Offered: commit, stage or unstage one hunk, amend the last commit while it is only local, fixup, new branch,
//! push (forced only as `force=true`, see force.rs), open a PR/MR, open an issue, comment.
//! Not offered at all: delete, clean, a bare `--force`, amending a commit that is on a remote.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::forge::{self, Provider, Target, js, st};
use crate::gate::{self, Finding};
use crate::git;
use crate::text::{cut_chars, find_secret, find_secret_line, line, ok_ref, ok_rel};

const ACTIONS: &str = "commit, stage, unstage, amend, fixup, branch, push, pr, issue, comment, undo, reset, rebase, resolve, bisect, stash, cherry-pick, revert, run";

pub fn run(a: &crate::Args) -> Result<String, String> {
    let act = a.s("action").ok_or_else(|| format!("`action` is required: {ACTIONS}"))?;
    let go = a.b("confirm");
    match act {
        "commit" => commit(a, go),
        "stage" => hunk(a, go, true),
        "unstage" => hunk(a, go, false),
        "amend" => amend(a, go),
        "fixup" => fixup(a, go),
        "branch" => branch(a, go),
        "push" => push(a, go),
        "pr" => pr(a, go),
        "issue" => issue(a, go),
        "comment" => comment(a, go),
        "undo" => crate::backup::undo(a, go),
        "reset" => crate::pick::reset(a, go),
        "rebase" => crate::rebase::run(a, go),
        "resolve" => crate::resolve::run(a, go),
        "bisect" => crate::bisect::run(a, go),
        "stash" => crate::pick::stash(a, go),
        "cherry-pick" => crate::pick::pick(a, go, "cherry-pick"),
        "revert" => crate::pick::pick(a, go, "revert"),
        "run" => crate::sandbox::run(a, go),
        x => Err(format!("unknown action {x:?}; use {ACTIONS}")),
    }
}

fn plan(lines: Vec<String>, go: bool) -> String {
    if go { lines.join("\n") } else { format!("DRY RUN, nothing was changed.\n{}\nTo do it, call again with confirm=true.", lines.join("\n")) }
}

/// Names that look like keys or credentials; they are never staged by this tool.
pub fn sensitive_name(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    base == ".env"
        || (base.starts_with(".env.") && !base.ends_with(".example") && !base.ends_with(".sample") && !base.ends_with(".template"))
        || base == ".netrc"
        || base == ".secrets"
        || base.starts_with("id_rsa")
        || base.starts_with("id_ed25519")
        || base.starts_with("id_ecdsa")
        || base.starts_with("credentials")
        || [".pem", ".key", ".p12", ".pfx", ".kdbx", ".keystore"].iter().any(|e| base.ends_with(e))
}

fn identity(dir: &Path) -> Result<String, String> {
    let cfg = |k: &str| git::run(dir, &["config", "--get", k]).ok().filter(|o| o.ok).map(|o| o.text.trim().to_string()).filter(|s| !s.is_empty());
    let name = cfg("user.name").or_else(|| std::env::var("GIT_AUTHOR_NAME").ok().filter(|s| !s.is_empty()));
    let email = cfg("user.email").or_else(|| std::env::var("GIT_AUTHOR_EMAIL").ok().filter(|s| !s.is_empty()));
    match (name, email) {
        (Some(n), Some(e)) => Ok(format!("{} <{}>", line(&n, 60), line(&e, 80))),
        _ => Err("no commit identity: this repository has no user.name and user.email in its git config. I will not invent one; set them with `git config user.name \"Your Name\"` and `git config user.email you@example.com`.".into()),
    }
}

fn check_msg(m: &str) -> Result<(), String> {
    if m.len() > 5000 {
        return Err("message is longer than 5000 bytes".into());
    }
    if let Some(k) = find_secret(m) {
        return Err(format!("the text looks like it contains a {k}; not sending it"));
    }
    Ok(())
}

/// Words that stand for "some user" in documentation and are not a person.
pub const PLACEHOLDERS: [&str; 14] = ["user", "username", "you", "name", "me", "your", "yourname", "foo", "example", "runner", "ubuntu", "root", "john", "jane"];

/// Personal-path shapes (`/home/<name>/`, `/Users/<name>/`, `C:\Users\<name>\`) in a text: the names found.
pub fn personal_paths(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for pre in ["/home/", "/Users/", "\\Users\\"] {
        let mut rest = text;
        while let Some(i) = rest.find(pre) {
            let after = &rest[i + pre.len()..];
            let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric() || "._-".contains(*c)).collect();
            let sep = after[name.len()..].chars().next();
            if !name.is_empty() && matches!(sep, Some('/') | Some('\\')) && !PLACEHOLDERS.contains(&name.to_lowercase().as_str()) && !out.contains(&name) {
                out.push(name);
            }
            rest = &rest[i + pre.len()..];
        }
    }
    out
}

pub fn has_word(text: &str, w: &str) -> bool {
    let (t, w) = (text.to_lowercase(), w.to_lowercase());
    let mut from = 0;
    while let Some(i) = t[from..].find(&w) {
        let (s, e) = (from + i, from + i + w.len());
        let before = t[..s].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = t[e..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        if before && after {
            return true;
        }
        from = e;
    }
    false
}

/// The publish gate for text that goes to a forge (titles, bodies, comments): a secret is refused outright; a
/// personal path, the login name of this machine or this repository's commit e-mail needs `accept` (ids like
/// `body:path`, `title:identity`) and `reason`. Returns the lines for a dry run (blocked, or accepted) and the
/// override to audit; `Err` when something blocks a real call.
fn text_gate(a: &crate::Args, dir: Option<&Path>, parts: &[(&str, &str)], go: bool, action: &str) -> Result<(Vec<String>, Value), String> {
    for (_, t) in parts {
        check_msg(t)?;
    }
    let ov = override_args(a)?;
    let email = dir.and_then(|d| git::run(d, &["config", "--get", "user.email"]).ok()).filter(|o| o.ok).map(|o| o.text.trim().to_string()).filter(|e| e.contains('@'));
    let login = ["USER", "LOGNAME"].iter().filter_map(|k| std::env::var(k).ok()).find(|u| u.len() >= 4 && !PLACEHOLDERS.contains(&u.to_lowercase().as_str()));
    let mut fs = Vec::new();
    for (label, t) in parts {
        for n in personal_paths(t) {
            fs.push(Finding { kind: "path".into(), id: format!("{label}:path:{n}"), text: format!("{label} has a personal path with the name {n:?}") });
        }
        if let Some(e) = &email {
            if t.to_lowercase().contains(&e.to_lowercase()) {
                fs.push(Finding { kind: "identity".into(), id: format!("{label}:identity:email"), text: format!("{label} contains this repository's commit e-mail") });
            }
        }
        if let Some(u) = &login {
            if has_word(t, u) {
                fs.push(Finding { kind: "identity".into(), id: format!("{label}:identity:login"), text: format!("{label} contains the login name of this machine") });
            }
        }
    }
    let sp = gate::split(fs, &ov.accept);
    let mut l = Vec::new();
    if !sp.blocking.is_empty() {
        let hint = format!("To send it anyway name the finding: accept=[{}] and reason=why (echoed and audited).", sp.blocking.iter().take(6).map(|f| format!("{:?}", f.id)).collect::<Vec<_>>().join(", "));
        if go {
            gate::audit(action, dir.unwrap_or(Path::new(".")), false, json!({"blocked": sp.blocking.iter().map(|f| f.id.clone()).collect::<Vec<_>>()}));
            return Err(format!("not sent: {}\n{hint}", gate::list(&sp.blocking, 6)));
        }
        l.push(format!("BLOCKED: {}\n{hint}", gate::list(&sp.blocking, 6)));
    }
    if let Some(e) = ov.echo(&sp.accepted) {
        l.push(e);
    }
    Ok((l, ov.json(&sp.accepted)))
}

fn echo_lines(l: &[String]) -> String {
    l.iter().map(|x| format!("\n{x}")).collect()
}

/// Files that would be staged (modified or untracked inside the pathspecs) and what is staged already.
fn candidates(dir: &Path, files: &[String]) -> Result<Vec<String>, String> {
    let mut args = vec!["ls-files", "-m", "-o", "-d", "--exclude-standard", "-z", "--"];
    args.extend(files.iter().map(String::as_str));
    let o = git::ok(dir, &args)?;
    let mut v: Vec<String> = o.split('\0').filter(|s| !s.is_empty()).map(String::from).collect();
    v.sort();
    v.dedup();
    Ok(v)
}

fn staged(dir: &Path) -> Result<Vec<String>, String> {
    let o = git::ok(dir, &["diff", "--cached", "--name-only", "-z", "--no-ext-diff"])?;
    Ok(o.split('\0').filter(|s| !s.is_empty()).map(String::from).collect())
}

fn secret_finding(id: String, kind: &str) -> Finding {
    Finding { kind: "secret".into(), text: format!("{id} (contains a {kind})"), id }
}

/// Secret-looking names or contents among the files to be committed, as `file:line` findings. A message never
/// contains the secret itself.
fn scan(dir: &Path, cands: &[String], staged: &[String]) -> Vec<Finding> {
    let mut bad = Vec::new();
    for f in cands.iter().chain(staged.iter()) {
        if sensitive_name(f) {
            bad.push(Finding { kind: "name".into(), id: f.clone(), text: format!("{f} (name looks like a key or credential file)") });
        }
    }
    for f in cands {
        if let Some((n, k)) = secret_in_file(&dir.join(f)) {
            bad.push(secret_finding(format!("{f}:{n}"), k));
        }
    }
    if let Ok(d) = git::ok(dir, &["diff", "--cached", "-U0", "--no-ext-diff", "--no-textconv"]) {
        let (mut file, mut ln) = (String::new(), 0usize);
        for l in d.lines() {
            if let Some(f) = l.strip_prefix("+++ b/") {
                file = f.to_string();
            } else if let Some(h) = l.strip_prefix("@@ ") {
                // @@ -a,b +c,d @@
                ln = h.split(' ').find(|x| x.starts_with('+')).and_then(|x| x[1..].split(',').next()).and_then(|x| x.parse().ok()).unwrap_or(1);
            } else if let Some(t) = l.strip_prefix('+') {
                if let Some(k) = find_secret(t) {
                    bad.push(secret_finding(format!("{file}:{ln}"), k));
                }
                ln += 1;
            }
        }
    }
    bad.sort_by(|a, b| a.id.cmp(&b.id));
    bad.dedup_by(|a, b| a.id == b.id);
    bad
}

/// Line and kind of the first secret in a regular file under 1 MB, if any.
fn secret_in_file(p: &Path) -> Option<(usize, &'static str)> {
    let md = std::fs::symlink_metadata(p).ok()?;
    if !md.is_file() || md.len() >= 1_000_000 {
        return None;
    }
    find_secret_line(&String::from_utf8_lossy(&std::fs::read(p).ok()?))
}

/// The reviewed-false-positive override: `accept` (ids, `file:line` or a path) and `reason`, read from the arguments.
pub(crate) struct Override {
    pub(crate) accept: Vec<String>,
    pub(crate) reason: String,
}

pub(crate) fn override_args(a: &crate::Args) -> Result<Override, String> {
    let accept = a.list("accept");
    let reason = a.raw("reason").map(|r| line(r, 300)).unwrap_or_default();
    gate::check_accept(&accept, Some(&reason).filter(|r| !r.is_empty()).map(String::as_str))?;
    Ok(Override { accept, reason })
}

impl Override {
    pub(crate) fn json(&self, accepted: &[(Finding, String)]) -> Value {
        json!({"accept": self.accept, "reason": self.reason, "accepted": accepted.iter().map(|(f, _)| f.id.clone()).collect::<Vec<_>>()})
    }

    /// The line the answer carries when findings were passed on a reviewed override.
    pub(crate) fn echo(&self, accepted: &[(Finding, String)]) -> Option<String> {
        (!accepted.is_empty()).then(|| format!("override: accepted {} finding(s) [{}] because: {}", accepted.len(), accepted.iter().map(|(f, _)| f.id.as_str()).collect::<Vec<_>>().join(", "), self.reason))
    }
}

fn list(v: &[String], max: usize) -> String {
    let mut s = v.iter().take(max).map(|x| cut_chars(x, 80)).collect::<Vec<_>>().join(", ");
    if v.len() > max {
        s.push_str(&format!(" (+{} more)", v.len() - max));
    }
    s
}

fn commit(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let msg = a.raw("msg").ok_or("`msg` is required: the commit message")?.trim().to_string();
    check_msg(&msg)?;
    let who = identity(&dir)?;
    let files = a.list("files");
    for f in &files {
        ok_rel(f)?;
    }
    let cands = if files.is_empty() { Vec::new() } else { candidates(&dir, &files)? };
    let already = staged(&dir)?;
    if cands.is_empty() && already.is_empty() {
        return Err(if files.is_empty() { "nothing staged: pass `files` (paths to stage, \".\" for all changes)".into() } else { "nothing to commit: `files` matches no change".into() });
    }
    let ov = override_args(a)?;
    let br = git::branch(&dir).unwrap_or_else(|| "(detached HEAD)".into());
    let bad = gate::split(scan(&dir, &cands, &already), &ov.accept);
    if !bad.blocking.is_empty() {
        let hint = if bad.blocking.iter().any(|f| f.kind == "secret") { " If a finding was reviewed and is a false positive (a detection regex, a test fixture), repeat the call with accept=[the file:line above] and reason=why." } else { "" };
        gate::audit("commit", &dir, !go, json!({"branch": br, "blocked": bad.blocking.iter().map(|f| f.id.clone()).collect::<Vec<_>>()}));
        return Err(format!("refusing to commit:\n  {}\nRemove them from `files` or commit by hand.{hint}", gate::list(&bad.blocking, 5)));
    }
    gate::audit("commit", &dir, !go, ov.json(&bad.accepted));
    let echo = ov.echo(&bad.accepted);
    if !go {
        let mut l = vec![format!("commit on {br} as {who}: {}", cut_chars(&line(&msg, 200), 120))];
        if !cands.is_empty() {
            l.push(format!("stage {}: {}", cands.len(), list(&cands, 12)));
        }
        if !already.is_empty() {
            l.push(format!("already staged {}: {}", already.len(), list(&already, 12)));
        }
        l.extend(echo);
        l.push("hooks do not run".into());
        return Ok(plan(l, false));
    }
    if !files.is_empty() {
        let mut args = vec!["add", "--"];
        args.extend(files.iter().map(String::as_str));
        git::ok(&dir, &args)?;
        let st = staged(&dir)?;
        let bad = gate::split(scan(&dir, &[], &st), &ov.accept);
        if !bad.blocking.is_empty() {
            return Err(format!("staged, but not committed:\n  {}\nUnstage with `git restore --staged`.", gate::list(&bad.blocking, 5)));
        }
    }
    git::ok(&dir, &["-c", "user.useConfigOnly=true", "commit", "-q", "--no-verify", "-m", &msg])?;
    let o = git::ok(&dir, &["show", "--shortstat", "--format=%h", "HEAD", "--"])?;
    let mut it = o.lines().filter(|l| !l.trim().is_empty());
    let h = it.next().unwrap_or("").to_string();
    let mut r = format!("committed {h} on {br}: {}\n{}", cut_chars(&line(&msg, 200), 100), it.next().unwrap_or("").trim());
    if let Some(e) = echo {
        r.push('\n');
        r.push_str(&e);
    }
    Ok(r)
}

/// `stage` / `unstage`: one hunk from `repo action=hunks`, by id. The working tree is never touched.
fn hunk(a: &crate::Args, go: bool, stage: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let id = a.s("id").ok_or("`id` is required: a hunk id from repo action=hunks")?;
    let h = crate::hunks::find(&dir, !stage, id)?;
    let ov = override_args(a)?;
    let verb = if stage { "stage" } else { "unstage" };
    let mut bad = Vec::new();
    if stage {
        if sensitive_name(&h.file) {
            bad.push(Finding { kind: "name".into(), id: h.file.clone(), text: format!("{} (name looks like a key or credential file)", h.file) });
        }
        for (n, t) in h.added_lines() {
            if let Some(k) = find_secret(t) {
                bad.push(secret_finding(format!("{}:{n}", h.file), k));
            }
        }
    }
    let sp = gate::split(bad, &ov.accept);
    if !sp.blocking.is_empty() {
        gate::audit(verb, &dir, !go, json!({"hunk": h.id, "blocked": sp.blocking.iter().map(|f| f.id.clone()).collect::<Vec<_>>()}));
        return Err(format!("refusing to stage hunk {}:\n  {}\nIf a finding was reviewed and is a false positive, repeat the call with accept=[the file:line above] and reason=why.", h.id, gate::list(&sp.blocking, 5)));
    }
    gate::audit(verb, &dir, !go, ov.json(&sp.accepted));
    let echo = ov.echo(&sp.accepted);
    if !go {
        let mut l = vec![format!("{verb} hunk {} ({}) in {}: +{} -{}", h.id, h.at.split(" @@").next().unwrap_or("").trim_start_matches("@@ "), h.file, h.added(), h.removed())];
        l.extend(h.body.iter().filter(|x| x.starts_with(['+', '-'])).take(1).map(|x| format!("  {}", cut_chars(&crate::text::sanitize(x), 100))));
        l.push(format!("  {}", crate::text::sanitize(&h.preview())));
        l.extend(echo);
        l.push("only the index changes, the file on disk is not touched".into());
        return Ok(plan(l, false));
    }
    crate::hunks::apply_cached(&dir, &h, !stage)?;
    let mut r = format!("{} hunk {} in {}", if stage { "staged" } else { "unstaged" }, h.id, h.file);
    if let Some(e) = echo {
        r.push('\n');
        r.push_str(&e);
    }
    Ok(r)
}

/// The remote branches that contain `rev`, which makes it published.
fn on_remote(dir: &Path, rev: &str) -> Vec<String> {
    git::run(dir, &["branch", "-r", "--contains", rev, "--format=%(refname:short)"]).ok().filter(|o| o.ok).map(|o| o.text.lines().filter(|l| !l.is_empty() && !l.ends_with("/HEAD")).map(String::from).collect()).unwrap_or_default()
}

fn head_line(dir: &Path) -> Result<String, String> {
    Ok(git::ok(dir, &["log", "-1", "--format=%h %s"])?.trim().to_string())
}

/// `amend`: put the staged changes, and optionally a new message, into the last commit. Only while that commit is on no remote.
fn amend(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let msg = a.raw("msg").map(|m| m.trim().to_string());
    if let Some(m) = &msg {
        check_msg(m)?;
    }
    identity(&dir)?;
    let head = head_line(&dir).map_err(|_| "no commit to amend".to_string())?;
    let remotes = on_remote(&dir, "HEAD");
    if !remotes.is_empty() {
        return Err(format!("HEAD is already on a remote ({}); amending would rewrite published history. Make a new commit with `commit`, or `fixup`.", remotes.iter().take(3).cloned().collect::<Vec<_>>().join(", ")));
    }
    let already = staged(&dir)?;
    if msg.is_none() && already.is_empty() {
        return Err("nothing to amend: pass `msg` for a new message, or stage changes first".into());
    }
    let ov = override_args(a)?;
    let bad = gate::split(scan(&dir, &[], &already), &ov.accept);
    if !bad.blocking.is_empty() {
        gate::audit("amend", &dir, !go, json!({"blocked": bad.blocking.iter().map(|f| f.id.clone()).collect::<Vec<_>>()}));
        return Err(format!("refusing to amend:\n  {}\nUnstage them, or repeat the call with accept=[file:line] and reason=why if reviewed.", gate::list(&bad.blocking, 5)));
    }
    gate::audit("amend", &dir, !go, ov.json(&bad.accepted));
    let echo = ov.echo(&bad.accepted);
    let br = git::branch(&dir).unwrap_or_else(|| "(detached HEAD)".into());
    if !go {
        let mut l = vec![format!("amend {head} on {br}: not on any remote, so nobody else has it")];
        if let Some(m) = &msg {
            l.push(format!("new message: {}", cut_chars(&line(m, 200), 120)));
        }
        if !already.is_empty() {
            l.push(format!("add staged {}: {}", already.len(), list(&already, 12)));
        }
        l.extend(echo);
        l.push("the old commit stays in the reflog; hooks do not run".into());
        return Ok(plan(l, false));
    }
    let b = crate::backup::record_head(&dir, "amend", &head)?;
    let mut args = vec!["-c", "user.useConfigOnly=true", "commit", "-q", "--no-verify", "--amend"];
    match &msg {
        Some(m) => args.extend(["-m", m.as_str()]),
        None => args.push("--no-edit"),
    }
    git::ok(&dir, &args)?;
    let mut r = format!("amended on {br}: {}\nbackup {} (action=undo id={} restores the old commit)", head_line(&dir)?, b.id, b.id);
    if let Some(e) = echo {
        r.push('\n');
        r.push_str(&e);
    }
    Ok(r)
}

/// `fixup`: a new commit `fixup! <subject>` for the staged changes, to be squashed later by `git rebase --autosquash`.
fn fixup(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let target = a.s("id").ok_or("`id` is required: the commit to fix up (sha, branch, HEAD~1)")?;
    ok_ref(target)?;
    identity(&dir)?;
    let spec = format!("{target}^{{commit}}");
    let o = git::run(&dir, &["rev-parse", "--verify", "-q", spec.as_str()])?;
    if !o.ok {
        return Err(format!("not a commit: {target:?}"));
    }
    let sha = o.text.trim().to_string();
    let subject = git::ok(&dir, &["log", "-1", "--format=%s", sha.as_str()])?.trim().to_string();
    let already = staged(&dir)?;
    if already.is_empty() {
        return Err("nothing staged: stage the fix first (`commit files=` stages and commits; `stage id=` stages one hunk)".into());
    }
    let ov = override_args(a)?;
    let bad = gate::split(scan(&dir, &[], &already), &ov.accept);
    if !bad.blocking.is_empty() {
        gate::audit("fixup", &dir, !go, json!({"blocked": bad.blocking.iter().map(|f| f.id.clone()).collect::<Vec<_>>()}));
        return Err(format!("refusing to commit:\n  {}\nUnstage them, or repeat the call with accept=[file:line] and reason=why if reviewed.", gate::list(&bad.blocking, 5)));
    }
    gate::audit("fixup", &dir, !go, ov.json(&bad.accepted));
    let echo = ov.echo(&bad.accepted);
    if !go {
        let mut l = vec![format!("fixup of {} {}: commit `fixup! {}` with {} staged: {}", &sha[..7], cut_chars(&subject, 80), cut_chars(&subject, 80), already.len(), list(&already, 12))];
        l.extend(echo);
        l.push("history is not rewritten; squash it later with git rebase -i --autosquash".into());
        return Ok(plan(l, false));
    }
    let b = crate::backup::record_head(&dir, "fixup", &format!("before fixup of {}", &sha[..7]))?;
    git::ok(&dir, &["-c", "user.useConfigOnly=true", "commit", "-q", "--no-verify", &format!("--fixup={sha}")])?;
    let mut r = format!("fixup of {} {}: committed {}\nbackup {} (action=undo id={})", &sha[..7], cut_chars(&subject, 80), head_line(&dir)?, b.id, b.id);
    if let Some(e) = echo {
        r.push('\n');
        r.push_str(&e);
    }
    Ok(r)
}

fn branch(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let name = a.s("name").ok_or("`name` is required: the new branch name")?;
    if name.starts_with('-') || name.contains("@{") || ok_ref(name).is_err() {
        return Err(format!("bad branch name {name:?}"));
    }
    if !git::run(&dir, &["check-ref-format", "--branch", name])?.ok {
        return Err(format!("{name:?} is not a valid branch name"));
    }
    let full = format!("refs/heads/{name}");
    if git::run(&dir, &["show-ref", "--verify", "--quiet", &full])?.ok {
        return Err(format!("branch {name} already exists"));
    }
    let head = git::ok(&dir, &["rev-parse", "--short", "HEAD"]).map_err(|_| "the repository has no commit yet".to_string())?;
    let from = git::branch(&dir).unwrap_or_else(|| "detached HEAD".into());
    if !go {
        return Ok(plan(vec![format!("create branch {name} at {} ({from}) and switch to it; uncommitted changes come along", head.trim())], false));
    }
    git::ok(&dir, &["switch", "-c", name])?;
    Ok(format!("on new branch {name} at {}", head.trim()))
}

fn push(a: &crate::Args, go: bool) -> Result<String, String> {
    if a.b("force") {
        return crate::force::run(a, go);
    }
    let dir = git::repo_dir(a.s("path"))?;
    let br = git::branch(&dir).ok_or("HEAD is detached: switch to a branch first")?;
    let remote = git::run(&dir, &["config", "--get", &format!("branch.{br}.remote")]).ok().filter(|o| o.ok).map(|o| o.text.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "origin".into());
    let remotes = git::remotes(&dir);
    let url = remotes.iter().find(|(n, _)| *n == remote).map(|(_, u)| u.clone()).ok_or_else(|| format!("remote {remote:?} does not exist: see repo remotes"))?;
    let range_ref = format!("{remote}/{br}");
    let has_up = git::run(&dir, &["rev-parse", "--verify", "-q", &format!("{range_ref}^{{commit}}")])?.ok;
    let mut args = vec!["log", "--no-color", "--format=%h %s", "-n11", "HEAD"];
    let not;
    if has_up {
        not = format!("^{range_ref}");
        args.push(&not);
    } else {
        not = format!("--remotes={remote}");
        args.extend(["--not", &not]);
    }
    let o = git::ok(&dir, &args)?;
    let n = o.lines().count();
    if n == 0 {
        return Ok("nothing to push: the remote branch has every commit".into());
    }
    let ov = override_args(a)?;
    let g = push_gate(&dir, &url, &ov);
    gate::audit("push", &dir, !go, {
        let mut j = ov.json(&g.accepted);
        j["branch"] = json!(br);
        j["remote"] = json!(remote);
        j["blocked"] = json!(g.block.is_some());
        j
    });
    if !go {
        let mut l = vec![format!("push {br} to {remote} ({url}), {}{}", if n > 10 { "10+".to_string() } else { n.to_string() }, if has_up { " new commits" } else { " commits, branch is new on the remote" })];
        l.extend(o.lines().take(10).map(|x| format!("  {}", line(x, 100))));
        l.extend(g.notes.iter().cloned());
        if let Some(b) = &g.block {
            return Ok(format!("DRY RUN, nothing was changed.\n{}\nBLOCKED: {b}", l.join("\n")));
        }
        l.push("never forced; credentials are the ones git already has".into());
        return Ok(plan(l, false));
    }
    if let Some(b) = &g.block {
        return Err(format!("not pushed: {b}"));
    }
    let refspec = format!("refs/heads/{br}:refs/heads/{br}");
    let out = git::run_for(&dir, &["-c", "push.followTags=false", "push", "--porcelain", "--no-verify", "-u", &remote, &refspec], Duration::from_secs(180))?;
    let text = format!("{}\n{}", out.text.trim(), out.err.trim());
    if !out.ok || text.lines().any(|l| l.starts_with('!')) {
        let why = text.lines().filter(|l| !l.trim().is_empty()).take(6).map(|l| line(l, 160)).collect::<Vec<_>>().join(" / ");
        return Err(format!("push failed: {why}. A rejected push means the remote has newer commits: pull or rebase by hand. If the branch was rewritten on purpose, `push force=true` plans a lease-guarded force push."));
    }
    let mut r = format!("pushed {br} to {remote}\n{}", text.lines().filter(|l| l.starts_with('*') || l.starts_with(' ') || l.starts_with('+') || l.starts_with("To ")).take(4).map(|l| line(l, 140)).collect::<Vec<_>>().join("\n"));
    for n in &g.notes {
        r.push('\n');
        r.push_str(n);
    }
    Ok(r)
}

pub(crate) struct PushGate {
    pub(crate) notes: Vec<String>,
    pub(crate) block: Option<String>,
    pub(crate) accepted: Vec<(Finding, String)>,
}

/// Runs `publish-check -H <repo>` before a push. A remote that is a folder on this machine does not need the check;
/// anything else does, and a missing checker refuses.
pub(crate) fn push_gate(dir: &Path, url: &str, ov: &Override) -> PushGate {
    let mut g = PushGate { notes: Vec::new(), block: None, accepted: Vec::new() };
    match gate::run_check(dir) {
        gate::Verdict::Clean => g.notes.push("publish-check: clean".into()),
        gate::Verdict::Missing(why) if gate::remote_is_local(url) => g.notes.push(format!("publish-check not run ({why}); the remote is a folder on this machine")),
        gate::Verdict::Missing(why) => g.block = Some(format!("{why}. The remote {url} is public or unknown, so a push needs the check: put the publish-check program on PATH, or set MXP_PUBCHECK=/path/to/publish-check in the environment of this server.")),
        gate::Verdict::Broken(why) => g.block = Some(format!("{why}. The push is refused because the check did not give an answer.")),
        gate::Verdict::Findings(f) => {
            let total = f.len();
            let s = gate::split(f, &ov.accept);
            if s.blocking.is_empty() {
                g.notes.push(format!("publish-check: {total} finding(s), all accepted"));
                g.notes.extend(ov.echo(&s.accepted));
            } else {
                let ids: Vec<String> = s.blocking.iter().take(10).map(|f| format!("{:?}", f.id)).collect();
                g.block = Some(format!("publish-check found {} problem(s):\n  {}\nFix them and push again. A finding that was reviewed and is a false positive can be passed by name: accept=[{}] and reason=why (both are echoed and audited).", s.blocking.len(), gate::list(&s.blocking, 15), ids.join(", ")));
            }
            for u in &s.unused {
                g.notes.push(format!("accept entry {u:?} matched no finding"));
            }
            g.accepted = s.accepted;
        }
    }
    g
}

fn need_token(t: &Target) -> Result<(), String> {
    if t.has_token() { Ok(()) } else { Err(format!("writing to {} needs a token; {}. Set GITHUB_TOKEN or GITLAB_TOKEN (or a mode-600 ~/.secrets, or log in with gh/glab).", t.host, t.token_note())) }
}

fn pr(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let t = forge::target(a)?;
    let title = a.raw("msg").ok_or("`msg` is required: the title")?.trim().to_string();
    let body = a.raw("body").unwrap_or("").to_string();
    let (gl, gj) = text_gate(a, Some(&dir), &[("title", &title), ("body", &body)], go, "pr")?;
    let head = git::branch(&dir).ok_or("HEAD is detached: switch to a branch first")?;
    let base = match a.s("base") {
        Some(b) => ok_ref(b)?.to_string(),
        None => t.get(&t.repo_path()).ok().map(|v| st(&v, "default_branch")).filter(|s| !s.is_empty()).ok_or("cannot find the default branch: pass `base`")?,
    };
    if head == base {
        return Err(format!("head and base are both {base}: switch to a feature branch first"));
    }
    let up = git::run(&dir, &["rev-list", "--count", &format!("origin/{head}..HEAD")])?;
    let note = if !up.ok { "note: origin has no branch {head} yet: push first".replace("{head}", &head) } else if up.text.trim() != "0" { format!("note: {} local commits are not pushed yet", up.text.trim()) } else { String::new() };
    if !go {
        let mut l = vec![format!("open {} on {} {}: {head} -> {base}, title {:?}", if t.provider == Provider::GitHub { "a pull request" } else { "a merge request" }, t.provider.name(), t.project, cut_chars(&line(&title, 200), 100)), t.token_note()];
        if !note.is_empty() {
            l.push(note);
        }
        l.extend(gl);
        if !t.has_token() {
            l.push("BLOCKED until a token exists".into());
        }
        return Ok(plan(l, false));
    }
    need_token(&t)?;
    gate::audit("pr", &dir, false, gj);
    let (path, payload) = if t.provider == Provider::GitHub {
        (format!("{}/pulls", t.repo_path()), json!({"title": title, "head": head, "base": base, "body": body}))
    } else {
        (format!("{}/merge_requests", t.repo_path()), json!({"source_branch": head, "target_branch": base, "title": title, "description": body}))
    };
    let v = t.post(&path, payload)?;
    let (no, url) = if t.provider == Provider::GitHub { (st(&v, "number"), st(&v, "html_url")) } else { (st(&v, "iid"), st(&v, "web_url")) };
    Ok(format!("opened {}{no}: {}{}", if t.provider == Provider::GitHub { "#" } else { "!" }, line(&url, 200), echo_lines(&gl)))
}

fn issue(a: &crate::Args, go: bool) -> Result<String, String> {
    let t = forge::target(a)?;
    let title = a.raw("msg").ok_or("`msg` is required: the issue title")?.trim().to_string();
    let body = a.raw("body").unwrap_or("").to_string();
    let here = git::repo_dir(a.s("path")).ok();
    let (gl, gj) = text_gate(a, here.as_deref(), &[("title", &title), ("body", &body)], go, "issue")?;
    if !go {
        let mut l = vec![format!("open an issue on {} {}: {:?}", t.provider.name(), t.project, cut_chars(&line(&title, 200), 100)), t.token_note()];
        l.extend(gl);
        if !t.has_token() {
            l.push("BLOCKED until a token exists".into());
        }
        return Ok(plan(l, false));
    }
    need_token(&t)?;
    gate::audit("issue", here.as_deref().unwrap_or(Path::new(".")), false, gj);
    let (path, payload) = if t.provider == Provider::GitHub { (format!("{}/issues", t.repo_path()), json!({"title": title, "body": body})) } else { (format!("{}/issues", t.repo_path()), json!({"title": title, "description": body})) };
    let v = t.post(&path, payload)?;
    let (no, url) = if t.provider == Provider::GitHub { (st(&v, "number"), st(&v, "html_url")) } else { (st(&v, "iid"), st(&v, "web_url")) };
    Ok(format!("opened issue #{no}: {}{}", line(&url, 200), echo_lines(&gl)))
}

fn comment(a: &crate::Args, go: bool) -> Result<String, String> {
    let t = forge::target(a)?;
    let id: u64 = a.s("id").and_then(|s| s.trim_start_matches(['#', '!']).parse().ok()).ok_or("`id` is required: the issue or PR number")?;
    let body = a.raw("msg").or_else(|| a.raw("body")).ok_or("`msg` is required: the comment text")?.trim().to_string();
    let here = git::repo_dir(a.s("path")).ok();
    let (gl, gj) = text_gate(a, here.as_deref(), &[("comment", &body)], go, "comment")?;
    let kind = a.s("kind").unwrap_or("pr");
    if kind != "pr" && kind != "issue" {
        return Err("`kind` is issue or pr".into());
    }
    if !go {
        let mut l = vec![format!("comment on {} {} {kind} {id}: {:?}", t.provider.name(), t.project, cut_chars(&line(&body, 300), 120)), t.token_note()];
        l.extend(gl);
        if !t.has_token() {
            l.push("BLOCKED until a token exists".into());
        }
        return Ok(plan(l, false));
    }
    need_token(&t)?;
    gate::audit("comment", here.as_deref().unwrap_or(Path::new(".")), false, gj);
    let path = if t.provider == Provider::GitHub {
        format!("{}/issues/{id}/comments", t.repo_path())
    } else {
        format!("{}/{}/{id}/notes", t.repo_path(), if kind == "pr" { "merge_requests" } else { "issues" })
    };
    let v: Value = t.post(&path, json!({"body": body}))?;
    let url = if t.provider == Provider::GitHub { st(&v, "html_url") } else { format!("note {}", js(&v, "id")) };
    Ok(format!("commented on {kind} {id}: {}{}", line(&url, 200), echo_lines(&gl)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testutil::{repo, sh};
    use crate::git::testutil::commit as mk;

    fn call(v: Value) -> Result<String, String> {
        run(&crate::Args(v.as_object().unwrap()))
    }

    #[test]
    fn sensitive_names() {
        for n in [".env", "a/.env.production", "id_rsa", "x/server.pem", "credentials.json", ".netrc", "k.key"] {
            assert!(sensitive_name(n), "{n}");
        }
        for n in [".env.example", "src/environment.rs", "monkey.rs", "keyboard.txt", "README.md"] {
            assert!(!sensitive_name(n), "{n}");
        }
    }

    #[test]
    fn commit_is_a_plan_until_confirmed() {
        let d = repo("commit");
        mk(&d, "a.txt", "one\n", "first");
        std::fs::write(d.join("a.txt"), "two\n").unwrap();
        std::fs::write(d.join("b.txt"), "new\n").unwrap();
        let p = d.to_str().unwrap();
        let r = call(json!({"action": "commit", "path": p, "msg": "update a", "files": ["a.txt"]})).unwrap();
        assert!(r.starts_with("DRY RUN, nothing was changed.") && r.contains("as Test User <test@example.com>") && r.contains("stage 1: a.txt"), "{r}");
        assert_eq!(sh(&d, &["rev-list", "--count", "HEAD"]).trim(), "1", "dry run must not commit");
        assert!(sh(&d, &["diff", "--cached", "--name-only"]).trim().is_empty(), "dry run must not stage");
        let r = call(json!({"action": "commit", "path": p, "msg": "update a", "files": ["a.txt"], "confirm": true})).unwrap();
        assert!(r.starts_with("committed ") && r.contains("1 file changed"), "{r}");
        assert_eq!(sh(&d, &["rev-list", "--count", "HEAD"]).trim(), "2");
        assert_eq!(sh(&d, &["status", "--porcelain"]).trim(), "?? b.txt", "only the listed file is committed");
    }

    #[test]
    fn commit_refuses_secrets_and_missing_identity() {
        let _g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = repo("secret");
        mk(&d, "a.txt", "one\n", "first");
        let p = d.to_str().unwrap();
        std::fs::write(d.join(".env"), "A=1\n").unwrap();
        let e = call(json!({"action": "commit", "path": p, "msg": "x", "files": [".env"], "confirm": true})).unwrap_err();
        assert!(e.contains(".env (name looks like"), "{e}");
        let tok = format!("{}{}", "ghp_", "abcdefghij0123456789abcdefghij0123456789");
        std::fs::write(d.join("conf.txt"), format!("token={tok}\n")).unwrap();
        let e = call(json!({"action": "commit", "path": p, "msg": "x", "files": ["conf.txt"], "confirm": true})).unwrap_err();
        assert!(e.contains("conf.txt:1 (contains a github token)") && !e.contains(&tok), "{e}");
        assert_eq!(sh(&d, &["rev-list", "--count", "HEAD"]).trim(), "1");
        assert!(sh(&d, &["diff", "--cached", "--name-only"]).trim().is_empty(), "nothing may be staged after a refusal");
        let e = call(json!({"action": "commit", "path": p, "msg": format!("my token {tok}"), "files": ["a.txt"]})).unwrap_err();
        assert!(e.contains("not sending it") && !e.contains(&tok), "{e}");
        // no identity: refuse and say so
        sh(&d, &["config", "--unset", "user.name"]);
        sh(&d, &["config", "--unset", "user.email"]);
        std::fs::write(d.join("c.txt"), "c\n").unwrap();
        let home = std::env::temp_dir().join(format!("forge-nohome-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::set_var("XDG_CONFIG_HOME", &home);
            std::env::remove_var("GIT_AUTHOR_NAME");
            std::env::remove_var("GIT_AUTHOR_EMAIL");
        }
        let e = call(json!({"action": "commit", "path": p, "msg": "x", "files": ["c.txt"], "confirm": true})).unwrap_err();
        assert!(e.contains("I will not invent one"), "{e}");
        assert_eq!(sh(&d, &["rev-list", "--count", "HEAD"]).trim(), "1");
    }

    #[test]
    fn branch_plan_and_switch() {
        let d = repo("branch");
        mk(&d, "a.txt", "one\n", "first");
        let p = d.to_str().unwrap();
        assert!(call(json!({"action": "branch", "path": p, "name": "feat/x"})).unwrap().starts_with("DRY RUN"));
        assert_eq!(sh(&d, &["branch", "--show-current"]).trim(), "main");
        call(json!({"action": "branch", "path": p, "name": "feat/x", "confirm": true})).unwrap();
        assert_eq!(sh(&d, &["branch", "--show-current"]).trim(), "feat/x");
        assert!(call(json!({"action": "branch", "path": p, "name": "feat/x", "confirm": true})).unwrap_err().contains("already exists"));
        assert!(call(json!({"action": "branch", "path": p, "name": "--orphan"})).is_err());
        assert!(call(json!({"action": "branch", "path": p, "name": "a..b"})).is_err());
    }

    /// A stand-in for `publish-check`: a shell script whose body decides what it prints and exits with.
    fn fake_check(tag: &str, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("forge-pc-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("publish-check");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    fn gate_env(check: &std::path::Path, tag: &str) -> std::path::PathBuf {
        let state = std::env::temp_dir().join(format!("forge-state-{}-{tag}", std::process::id()));
        unsafe {
            std::env::set_var("MXP_PUBCHECK", check);
            std::env::set_var("MXP_FORGE_DIR", &state);
        }
        state
    }

    /// A repository with one commit and a local bare remote named origin.
    fn with_bare(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let d = repo(tag);
        let bare = std::env::temp_dir().join(format!("forge-bare-{}-{}-{tag}.git", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
        sh(&d, &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
        mk(&d, "a.txt", "one\n", "first");
        sh(&d, &["remote", "add", "origin", bare.to_str().unwrap()]);
        (d, bare)
    }

    #[test]
    fn push_runs_the_check_first_and_a_clean_check_lets_it_through() {
        let _g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (d, bare) = with_bare("gate-clean");
        let chk = fake_check("clean", "echo \"$@\" > \"$0.args\"\necho clean\nexit 0");
        gate_env(&chk, "clean");
        let p = d.to_str().unwrap();
        let r = call(json!({"action": "push", "path": p})).unwrap();
        assert!(r.contains("publish-check: clean"), "{r}");
        let r = call(json!({"action": "push", "path": p, "confirm": true})).unwrap();
        assert!(r.starts_with("pushed main to origin"), "{r}");
        assert_eq!(sh(&bare, &["rev-list", "--count", "main"]).trim(), "1");
        let args = std::fs::read_to_string(format!("{}.args", chk.display())).unwrap();
        assert_eq!(args.trim(), format!("-H {p}"), "the check is called as publish-check -H <repo>");
    }

    #[test]
    fn a_finding_blocks_the_push_and_names_file_and_line() {
        let _g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (d, bare) = with_bare("gate-find");
        let chk = fake_check("find", "echo '== secrets =='\nprintf 'secret    src/a.rs:12:token = ...\\n'\nprintf 'path      README.md:3:/x/y\\n'\necho '2 findings'\nexit 1");
        gate_env(&chk, "find");
        let p = d.to_str().unwrap();
        let e = call(json!({"action": "push", "path": p, "confirm": true})).unwrap_err();
        assert!(e.contains("src/a.rs:12") && e.contains("README.md:3") && e.contains("accept"), "{e}");
        assert!(sh(&bare, &["branch", "--list"]).trim().is_empty(), "nothing may be pushed");
        let r = call(json!({"action": "push", "path": p})).unwrap();
        assert!(r.starts_with("DRY RUN") && r.contains("BLOCKED") && r.contains("src/a.rs:12"), "{r}");
        // a checker that crashes is not a pass
        let chk = fake_check("crash", "echo boom >&2\nexit 3");
        gate_env(&chk, "find");
        let e = call(json!({"action": "push", "path": p, "confirm": true})).unwrap_err();
        assert!(e.contains("exited with 3") && e.contains("boom"), "{e}");
        assert!(sh(&bare, &["branch", "--list"]).trim().is_empty());
    }

    #[test]
    fn a_missing_checker_blocks_a_public_or_unknown_remote_only() {
        let _g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (d, bare) = with_bare("gate-miss");
        unsafe {
            std::env::set_var("MXP_PUBCHECK", "/definitely/not/here/publish-check");
            std::env::set_var("MXP_FORGE_DIR", std::env::temp_dir().join(format!("forge-state-{}-miss", std::process::id())));
        }
        let p = d.to_str().unwrap();
        // a local bare remote is not public: it goes through, and the answer says the check did not run
        let r = call(json!({"action": "push", "path": p, "confirm": true})).unwrap();
        assert!(r.starts_with("pushed main to origin") && r.contains("publish-check not run"), "{r}");
        assert_eq!(sh(&bare, &["rev-list", "--count", "main"]).trim(), "1");
        // an https remote is unknown: refused before any network call, with the way to fix it
        sh(&d, &["remote", "set-url", "origin", "https://example.invalid/o/r.git"]);
        mk(&d, "b.txt", "two\n", "second");
        let e = call(json!({"action": "push", "path": p, "confirm": true})).unwrap_err();
        assert!(e.contains("MXP_PUBCHECK") && e.contains("public or unknown"), "{e}");
        let r = call(json!({"action": "push", "path": p})).unwrap();
        assert!(r.contains("BLOCKED") && r.contains("MXP_PUBCHECK"), "{r}");
        // found on PATH when MXP_PUBCHECK is not set
        let chk = fake_check("onpath", "echo clean\nexit 0");
        let old = std::env::var("PATH").unwrap();
        unsafe {
            std::env::remove_var("MXP_PUBCHECK");
            std::env::set_var("PATH", format!("{}:{old}", chk.parent().unwrap().display()));
        }
        let r = call(json!({"action": "push", "path": p})).unwrap();
        unsafe { std::env::set_var("PATH", old) };
        assert!(r.contains("publish-check: clean"), "{r}");
    }

    #[test]
    fn a_reviewed_finding_is_accepted_by_name_with_a_reason_and_audited() {
        let _g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (d, bare) = with_bare("gate-accept");
        let chk = fake_check("accept", "printf 'secret    src/a.rs:12:token = ...\\n'\nprintf 'filler    README.md:3:robust\\n'\necho '2 findings'\nexit 1");
        let state = gate_env(&chk, "accept");
        let p = d.to_str().unwrap();
        let e = call(json!({"action": "push", "path": p, "confirm": true, "accept": ["src/a.rs:12"]})).unwrap_err();
        assert!(e.contains("needs `reason`"), "{e}");
        let e = call(json!({"action": "push", "path": p, "confirm": true, "accept": ["src/a.rs:12"], "reason": "reviewed: a detection regex in a test"})).unwrap_err();
        assert!(e.contains("README.md:3") && !e.contains("src/a.rs"), "only the unaccepted finding blocks: {e}");
        assert!(sh(&bare, &["branch", "--list"]).trim().is_empty());
        let r = call(json!({"action": "push", "path": p, "confirm": true, "accept": ["src/a.rs:12", "README.md"], "reason": "reviewed: a detection regex in a test"})).unwrap();
        assert!(r.starts_with("pushed main to origin") && r.contains("override") && r.contains("src/a.rs:12") && r.contains("README.md:3") && r.contains("reviewed: a detection regex in a test"), "{r}");
        assert_eq!(sh(&bare, &["rev-list", "--count", "main"]).trim(), "1");
        let log = std::fs::read_to_string(state.join("audit.jsonl")).unwrap();
        let last: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
        assert_eq!(last["action"], "push");
        assert_eq!(last["dry_run"], false);
        assert_eq!(last["reason"], "reviewed: a detection regex in a test");
        assert_eq!(last["accepted"], json!(["src/a.rs:12", "README.md:3"]));
    }

    #[test]
    fn commit_refuses_a_pem_header_until_a_reviewed_override_names_it() {
        let _g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = repo("pem");
        mk(&d, "a.txt", "one\n", "first");
        let state = std::env::temp_dir().join(format!("forge-state-{}-pem", std::process::id()));
        unsafe { std::env::set_var("MXP_FORGE_DIR", &state) };
        let p = d.to_str().unwrap();
        // a detection regex that carries the literal header: a reviewed false positive
        let header = ["-----BEGIN RSA", " PRIVATE KEY-----"].concat();
        std::fs::write(d.join("scan.ts"), format!("// header\nconst re = /{header}/;\n")).unwrap();
        let e = call(json!({"action": "commit", "path": p, "msg": "add scan", "files": ["scan.ts"], "confirm": true})).unwrap_err();
        assert!(e.contains("scan.ts:2 (contains a private key)") && e.contains("accept"), "{e}");
        let e = call(json!({"action": "commit", "path": p, "msg": "add scan", "files": ["scan.ts"], "confirm": true, "accept": ["scan.ts:2"]})).unwrap_err();
        assert!(e.contains("needs `reason`"), "{e}");
        let e = call(json!({"action": "commit", "path": p, "msg": "add scan", "files": ["scan.ts"], "confirm": true, "accept": ["other.ts"], "reason": "reviewed: regex, no key"})).unwrap_err();
        assert!(e.contains("scan.ts:2"), "an entry that names another file does not help: {e}");
        assert_eq!(sh(&d, &["rev-list", "--count", "HEAD"]).trim(), "1");
        let r = call(json!({"action": "commit", "path": p, "msg": "add scan", "files": ["scan.ts"], "accept": ["scan.ts:2"], "reason": "reviewed: regex, no key"})).unwrap();
        assert!(r.starts_with("DRY RUN") && r.contains("override") && r.contains("reviewed: regex, no key"), "{r}");
        let r = call(json!({"action": "commit", "path": p, "msg": "add scan", "files": ["scan.ts"], "confirm": true, "accept": ["scan.ts:2"], "reason": "reviewed: regex, no key"})).unwrap();
        assert!(r.starts_with("committed ") && r.contains("override") && r.contains("scan.ts:2"), "{r}");
        assert_eq!(sh(&d, &["rev-list", "--count", "HEAD"]).trim(), "2");
        let log = std::fs::read_to_string(state.join("audit.jsonl")).unwrap();
        let last: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
        assert_eq!((last["action"].as_str(), last["reason"].as_str()), (Some("commit"), Some("reviewed: regex, no key")));
        // a real token is not made harmless by an override of another line
        let tok = format!("{}{}", "ghp_", "abcdefghij0123456789abcdefghij0123456789");
        std::fs::write(d.join("c.txt"), format!("x\ntoken={tok}\n")).unwrap();
        let e = call(json!({"action": "commit", "path": p, "msg": "x", "files": ["c.txt"], "confirm": true, "accept": ["scan.ts:2"], "reason": "reviewed: regex, no key"})).unwrap_err();
        assert!(e.contains("c.txt:2") && !e.contains(&tok), "{e}");
    }

    #[test]
    fn push_to_a_local_bare_remote_is_never_forced() {
        let _g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            std::env::set_var("MXP_PUBCHECK", "/definitely/not/here/publish-check");
            std::env::set_var("MXP_FORGE_DIR", std::env::temp_dir().join(format!("forge-state-{}-force", std::process::id())));
        }
        let d = repo("push");
        let bare = std::env::temp_dir().join(format!("forge-bare-{}-{}.git", std::process::id(), crate::text::now() % 100000));
        sh(&d, &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
        mk(&d, "a.txt", "one\n", "first");
        sh(&d, &["remote", "add", "origin", bare.to_str().unwrap()]);
        let p = d.to_str().unwrap();
        let r = call(json!({"action": "push", "path": p})).unwrap();
        assert!(r.starts_with("DRY RUN") && r.contains("1 commits, branch is new on the remote") && r.contains("first"), "{r}");
        assert!(sh(&bare, &["branch", "--list"]).trim().is_empty(), "dry run must not push");
        let r = call(json!({"action": "push", "path": p, "confirm": true})).unwrap();
        assert!(r.starts_with("pushed main to origin"), "{r}");
        assert_eq!(sh(&bare, &["rev-list", "--count", "main"]).trim(), "1");
        assert_eq!(call(json!({"action": "push", "path": p})).unwrap(), "nothing to push: the remote branch has every commit");
        // diverge: rewrite local history, the push must be rejected and the remote untouched
        let before = sh(&bare, &["rev-parse", "main"]);
        sh(&d, &["commit", "-q", "--amend", "-m", "rewritten"]);
        mk(&d, "b.txt", "two\n", "second");
        let e = call(json!({"action": "push", "path": p, "confirm": true})).unwrap_err();
        assert!(e.contains("push failed") && e.contains("force=true"), "{e}");
        assert_eq!(sh(&bare, &["rev-parse", "main"]), before, "remote must be unchanged");
        for bad in ["force", "delete", "clean"] {
            assert!(call(json!({"action": bad, "path": p, "confirm": true})).unwrap_err().contains("unknown action"));
        }
    }
}
