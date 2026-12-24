//! Tool `change`: the only tool that writes. Every action returns a plan unless `confirm=true`.
//! Offered: commit, new branch, push (never forced), open a PR/MR, open an issue, comment.
//! Not offered at all: force, delete, rewrite, clean, reset, amend.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::forge::{self, Provider, Target, js, st};
use crate::git;
use crate::text::{cut_chars, find_secret, line, ok_ref, ok_rel};

const ACTIONS: &str = "commit, branch, push, pr, issue, comment";

pub fn run(a: &crate::Args) -> Result<String, String> {
    let act = a.s("action").ok_or_else(|| format!("`action` is required: {ACTIONS}"))?;
    let go = a.b("confirm");
    match act {
        "commit" => commit(a, go),
        "branch" => branch(a, go),
        "push" => push(a, go),
        "pr" => pr(a, go),
        "issue" => issue(a, go),
        "comment" => comment(a, go),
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

/// Secret-looking names or contents among the files to be committed. Messages never contain the secret itself.
fn scan(dir: &Path, cands: &[String], staged: &[String]) -> Vec<String> {
    let mut bad = Vec::new();
    for f in cands.iter().chain(staged.iter()) {
        if sensitive_name(f) {
            bad.push(format!("{f} (name looks like a key or credential file)"));
        }
    }
    for f in cands {
        if let Some(k) = secret_in_file(&dir.join(f)) {
            bad.push(format!("{f} (contains a {k})"));
        }
    }
    if let Ok(d) = git::ok(dir, &["diff", "--cached", "-U0", "--no-ext-diff", "--no-textconv"]) {
        let added: String = d.lines().filter(|l| l.starts_with('+') && !l.starts_with("+++")).collect::<Vec<_>>().join("\n");
        if let Some(k) = find_secret(&added) {
            bad.push(format!("staged changes (contain a {k})"));
        }
    }
    bad.sort();
    bad.dedup();
    bad
}

/// Kind of secret found in a regular file under 1 MB, if any.
fn secret_in_file(p: &Path) -> Option<&'static str> {
    let md = std::fs::symlink_metadata(p).ok()?;
    if !md.is_file() || md.len() >= 1_000_000 {
        return None;
    }
    find_secret(&String::from_utf8_lossy(&std::fs::read(p).ok()?))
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
    let bad = scan(&dir, &cands, &already);
    if !bad.is_empty() {
        return Err(format!("refusing to commit: {}. Remove them from `files` or commit by hand.", list(&bad, 5)));
    }
    let br = git::branch(&dir).unwrap_or_else(|| "(detached HEAD)".into());
    if !go {
        let mut l = vec![format!("commit on {br} as {who}: {}", cut_chars(&line(&msg, 200), 120))];
        if !cands.is_empty() {
            l.push(format!("stage {}: {}", cands.len(), list(&cands, 12)));
        }
        if !already.is_empty() {
            l.push(format!("already staged {}: {}", already.len(), list(&already, 12)));
        }
        l.push("hooks do not run".into());
        return Ok(plan(l, false));
    }
    if !files.is_empty() {
        let mut args = vec!["add", "--"];
        args.extend(files.iter().map(String::as_str));
        git::ok(&dir, &args)?;
        let st = staged(&dir)?;
        let bad = scan(&dir, &[], &st);
        if !bad.is_empty() {
            return Err(format!("staged, but not committed: {}. Unstage with `git restore --staged`.", list(&bad, 5)));
        }
    }
    git::ok(&dir, &["-c", "user.useConfigOnly=true", "commit", "-q", "--no-verify", "-m", &msg])?;
    let o = git::ok(&dir, &["show", "--shortstat", "--format=%h", "HEAD", "--"])?;
    let mut it = o.lines().filter(|l| !l.trim().is_empty());
    let h = it.next().unwrap_or("").to_string();
    Ok(format!("committed {h} on {br}: {}\n{}", cut_chars(&line(&msg, 200), 100), it.next().unwrap_or("").trim()))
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
    if !go {
        let mut l = vec![format!("push {br} to {remote} ({url}), {}{}", if n > 10 { "10+".to_string() } else { n.to_string() }, if has_up { " new commits" } else { " commits, branch is new on the remote" })];
        l.extend(o.lines().take(10).map(|x| format!("  {}", line(x, 100))));
        l.push("never forced; credentials are the ones git already has".into());
        return Ok(plan(l, false));
    }
    let refspec = format!("refs/heads/{br}:refs/heads/{br}");
    let out = git::run_for(&dir, &["-c", "push.followTags=false", "push", "--porcelain", "--no-verify", "-u", &remote, &refspec], Duration::from_secs(180))?;
    let text = format!("{}\n{}", out.text.trim(), out.err.trim());
    if !out.ok || text.lines().any(|l| l.starts_with('!')) {
        let why = text.lines().filter(|l| !l.trim().is_empty()).take(6).map(|l| line(l, 160)).collect::<Vec<_>>().join(" / ");
        return Err(format!("push failed: {why}. A rejected push means the remote has newer commits: pull or rebase by hand; force is not offered."));
    }
    Ok(format!("pushed {br} to {remote}\n{}", text.lines().filter(|l| l.starts_with('*') || l.starts_with(' ') || l.starts_with('+') || l.starts_with("To ")).take(4).map(|l| line(l, 140)).collect::<Vec<_>>().join("\n")))
}

fn need_token(t: &Target) -> Result<(), String> {
    if t.has_token() { Ok(()) } else { Err(format!("writing to {} needs a token; {}. Set GITHUB_TOKEN or GITLAB_TOKEN (or a mode-600 ~/.secrets, or log in with gh/glab).", t.host, t.token_note())) }
}

fn pr(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let t = forge::target(a)?;
    let title = a.raw("msg").ok_or("`msg` is required: the title")?.trim().to_string();
    let body = a.raw("body").unwrap_or("").to_string();
    check_msg(&title)?;
    check_msg(&body)?;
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
        if !t.has_token() {
            l.push("BLOCKED until a token exists".into());
        }
        return Ok(plan(l, false));
    }
    need_token(&t)?;
    let (path, payload) = if t.provider == Provider::GitHub {
        (format!("{}/pulls", t.repo_path()), json!({"title": title, "head": head, "base": base, "body": body}))
    } else {
        (format!("{}/merge_requests", t.repo_path()), json!({"source_branch": head, "target_branch": base, "title": title, "description": body}))
    };
    let v = t.post(&path, payload)?;
    let (no, url) = if t.provider == Provider::GitHub { (st(&v, "number"), st(&v, "html_url")) } else { (st(&v, "iid"), st(&v, "web_url")) };
    Ok(format!("opened {}{no}: {}", if t.provider == Provider::GitHub { "#" } else { "!" }, line(&url, 200)))
}

fn issue(a: &crate::Args, go: bool) -> Result<String, String> {
    let t = forge::target(a)?;
    let title = a.raw("msg").ok_or("`msg` is required: the issue title")?.trim().to_string();
    let body = a.raw("body").unwrap_or("").to_string();
    check_msg(&title)?;
    check_msg(&body)?;
    if !go {
        let mut l = vec![format!("open an issue on {} {}: {:?}", t.provider.name(), t.project, cut_chars(&line(&title, 200), 100)), t.token_note()];
        if !t.has_token() {
            l.push("BLOCKED until a token exists".into());
        }
        return Ok(plan(l, false));
    }
    need_token(&t)?;
    let (path, payload) = if t.provider == Provider::GitHub { (format!("{}/issues", t.repo_path()), json!({"title": title, "body": body})) } else { (format!("{}/issues", t.repo_path()), json!({"title": title, "description": body})) };
    let v = t.post(&path, payload)?;
    let (no, url) = if t.provider == Provider::GitHub { (st(&v, "number"), st(&v, "html_url")) } else { (st(&v, "iid"), st(&v, "web_url")) };
    Ok(format!("opened issue #{no}: {}", line(&url, 200)))
}

fn comment(a: &crate::Args, go: bool) -> Result<String, String> {
    let t = forge::target(a)?;
    let id: u64 = a.s("id").and_then(|s| s.trim_start_matches(['#', '!']).parse().ok()).ok_or("`id` is required: the issue or PR number")?;
    let body = a.raw("msg").or_else(|| a.raw("body")).ok_or("`msg` is required: the comment text")?.trim().to_string();
    check_msg(&body)?;
    let kind = a.s("kind").unwrap_or("pr");
    if kind != "pr" && kind != "issue" {
        return Err("`kind` is issue or pr".into());
    }
    if !go {
        let mut l = vec![format!("comment on {} {} {kind} {id}: {:?}", t.provider.name(), t.project, cut_chars(&line(&body, 300), 120)), t.token_note()];
        if !t.has_token() {
            l.push("BLOCKED until a token exists".into());
        }
        return Ok(plan(l, false));
    }
    need_token(&t)?;
    let path = if t.provider == Provider::GitHub {
        format!("{}/issues/{id}/comments", t.repo_path())
    } else {
        format!("{}/{}/{id}/notes", t.repo_path(), if kind == "pr" { "merge_requests" } else { "issues" })
    };
    let v: Value = t.post(&path, json!({"body": body}))?;
    let url = if t.provider == Provider::GitHub { st(&v, "html_url") } else { format!("note {}", js(&v, "id")) };
    Ok(format!("commented on {kind} {id}: {}", line(&url, 200)))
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
        assert!(e.contains("conf.txt (contains a github token)") && !e.contains(&tok), "{e}");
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

    #[test]
    fn push_to_a_local_bare_remote_is_never_forced() {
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
        assert!(e.contains("push failed") && e.contains("force is not offered"), "{e}");
        assert_eq!(sh(&bare, &["rev-parse", "main"]), before, "remote must be unchanged");
        for bad in ["force", "delete", "amend"] {
            assert!(call(json!({"action": bad, "path": p, "confirm": true})).unwrap_err().contains("unknown action"));
        }
    }
}
