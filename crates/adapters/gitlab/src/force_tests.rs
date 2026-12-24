//! `change action=push force=true` against throwaway repositories with a local bare remote (no network).
//! Every test holds `ENV_LOCK`; the audit log and the checker go to temp folders. Secret-shaped strings are built at run time.

use std::path::{Path, PathBuf};
use std::sync::MutexGuard;

use serde_json::{Value, json};

use crate::git::testutil::{commit, repo, sh};

struct Fx {
    _g: MutexGuard<'static, ()>,
    work: PathBuf,
    bare: PathBuf,
    state: PathBuf,
    old: String,
}

fn nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

/// A stand-in for `publish-check`.
fn fake_check(tag: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let d = std::env::temp_dir().join(format!("forge-fpc-{}-{}-{tag}", std::process::id(), nanos()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("publish-check");
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn use_check(p: &Path) {
    unsafe { std::env::set_var("MXP_PUBCHECK", p) };
}

/// `main` with one commit and `feat` with two more, both pushed to a local bare remote named origin; the work tree is on `feat`.
fn fixture(tag: &str) -> Fx {
    let g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let state = std::env::temp_dir().join(format!("forge-force-state-{}-{}", std::process::id(), nanos()));
    unsafe {
        std::env::set_var("MXP_FORGE_DIR", &state);
        std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
        std::env::set_var("GIT_CONFIG_SYSTEM", "/dev/null");
    }
    use_check(&fake_check("clean", "echo clean\nexit 0"));
    let work = repo(tag);
    let bare = std::env::temp_dir().join(format!("forge-force-bare-{}-{}-{tag}.git", std::process::id(), nanos()));
    sh(&work, &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
    commit(&work, "a.txt", "one\n", "first");
    sh(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
    sh(&work, &["push", "-q", "-u", "origin", "main"]);
    sh(&work, &["switch", "-q", "-c", "feat"]);
    commit(&work, "b.txt", "two\n", "second");
    commit(&work, "c.txt", "three\n", "third");
    sh(&work, &["push", "-q", "-u", "origin", "feat"]);
    let old = sh(&work, &["rev-parse", "HEAD"]).trim().to_string();
    Fx { _g: g, work, bare, state, old }
}

fn call(v: Value) -> (String, bool) {
    crate::call("change", v.as_object().unwrap())
}

fn good(v: Value) -> String {
    let (t, e) = call(v);
    assert!(!e, "{t}");
    t
}

fn bad(v: Value) -> String {
    let (t, e) = call(v);
    assert!(e, "expected an error, got: {t}");
    t
}

fn p(d: &Path) -> &str {
    d.to_str().unwrap()
}

fn remote_head(f: &Fx, br: &str) -> String {
    sh(&f.bare, &["rev-parse", &format!("refs/heads/{br}")]).trim().to_string()
}

fn head(d: &Path) -> String {
    sh(d, &["rev-parse", "HEAD"]).trim().to_string()
}

fn backups(d: &Path) -> Vec<String> {
    sh(d, &["for-each-ref", "--format=%(refname)", "refs/gitforge/backup"]).lines().map(String::from).collect()
}

fn audit_lines(f: &Fx) -> Vec<Value> {
    std::fs::read_to_string(f.state.join("audit.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The branch is rewritten the usual way: the last commit gets a new message (same change, new sha).
fn reword(f: &Fx) -> String {
    sh(&f.work, &["commit", "-q", "--amend", "-m", "third, reworded"]);
    head(&f.work)
}

const WHY: &str = "reworded the last commit, nobody else uses feat";

#[test]
fn the_plan_shows_old_and_new_what_disappears_and_what_is_added_and_changes_nothing() {
    let f = fixture("plan");
    let new = reword(&f);
    let t = good(json!({"action": "push", "path": p(&f.work), "force": true}));
    assert!(t.starts_with("DRY RUN, nothing was changed."), "{t}");
    assert!(t.contains("FORCE push feat to origin"), "{t}");
    assert!(t.contains(&format!("remote now: {} third", &f.old[..7])), "{t}");
    assert!(t.contains(&format!("local head: {} third, reworded", &new[..7])), "{t}");
    assert!(t.contains("commits that disappear from the remote: 1"), "{t}");
    assert!(t.contains(&format!("  {} third", &f.old[..7])), "{t}");
    assert!(t.contains("commits added to the remote: 1"), "{t}");
    assert!(t.contains("relation: rewrite") && t.contains("1 of 1 added commit(s) carry the same change"), "{t}");
    assert!(t.contains("target is the default branch of the remote: no"), "{t}");
    assert!(t.contains(&format!("--force-with-lease=refs/heads/feat:{}", f.old)), "{t}");
    assert!(t.contains("refs/gitforge/backup/") && t.contains("-force-feat"), "{t}");
    assert!(t.contains("confirm=true") && t.contains("reason"), "{t}");
    assert_eq!(remote_head(&f, "feat"), f.old, "a plan must not push");
    assert!(backups(&f.work).is_empty(), "a plan must not save a backup");
    // the dry run is audited, flagged as a dry run, with both shas
    let last = audit_lines(&f).pop().unwrap();
    assert_eq!((last["action"].as_str(), last["dry_run"].as_bool()), (Some("force-push"), Some(true)));
    assert_eq!((last["old"].as_str(), last["new"].as_str()), (Some(f.old.as_str()), Some(new.as_str())));
}

#[test]
fn a_long_list_of_disappearing_commits_is_cut_at_20_with_the_count() {
    let f = fixture("cap");
    for i in 0..24 {
        commit(&f.work, "many.txt", &format!("{i}\n"), &format!("extra {i}"));
    }
    sh(&f.work, &["push", "-q", "origin", "feat"]);
    let old = head(&f.work);
    sh(&f.work, &["reset", "-q", "--hard", &f.old]);
    commit(&f.work, "d.txt", "new\n", "replacement");
    let t = good(json!({"action": "push", "path": p(&f.work), "force": true}));
    assert!(t.contains("commits that disappear from the remote: 24"), "{t}");
    assert!(t.contains(&format!("  {} extra 23", &old[..7])), "{t}");
    assert!(t.contains("(+4 more)") && !t.contains("extra 3\n"), "{t}");
    assert!(t.contains("relation: diverged") && t.contains("no added commit repeats a removed change"), "{t}");
}

#[test]
fn confirm_needs_a_reason_of_ten_characters_and_a_plan_alone_pushes_nothing() {
    let f = fixture("reason");
    reword(&f);
    let e = bad(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true}));
    assert!(e.contains("needs `reason`"), "{e}");
    let e = bad(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "reason": "too short"}));
    assert!(e.contains("needs `reason`") && e.contains("10"), "{e}");
    assert_eq!(remote_head(&f, "feat"), f.old);
    assert!(backups(&f.work).is_empty(), "a refusal must not leave a backup behind");
    // a secret-shaped reason is refused and never echoed
    let tok = format!("{}{}", "ghp_", "abcdefghij0123456789abcdefghij0123456789");
    let e = bad(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "reason": format!("the token is {tok} fine")}));
    assert!(e.contains("not sending it") && !e.contains(&tok), "{e}");
}

#[test]
fn confirm_with_a_reason_pushes_with_a_lease_saves_the_remote_head_and_audits_it() {
    let f = fixture("go");
    let new = reword(&f);
    good(json!({"action": "push", "path": p(&f.work), "force": true}));
    let t = good(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "reason": WHY}));
    assert!(t.starts_with(&format!("force-pushed feat to origin: {} -> {}", &f.old[..7], &new[..7])), "{t}");
    assert_eq!(remote_head(&f, "feat"), new);
    // the backup ref holds the REMOTE old head, and the log line says where it came from
    let refs = backups(&f.work);
    assert_eq!(refs.len(), 1, "{refs:?}");
    assert!(refs[0].ends_with("-force-feat"), "{refs:?}");
    assert_eq!(sh(&f.work, &["rev-parse", &refs[0]]).trim(), f.old);
    let id = refs[0].trim_start_matches("refs/gitforge/backup/");
    assert!(t.contains(id), "{t}");
    let log = std::fs::read_to_string(f.work.join(".git/gitforge/backups.jsonl")).unwrap();
    let row: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert_eq!((row["kind"].as_str(), row["sha"].as_str(), row["branch"].as_str(), row["remote"].as_str()), (Some("force"), Some(f.old.as_str()), Some("feat"), Some("origin")));
    assert_eq!(row["new"].as_str(), Some(new.as_str()));
    // the audit line: reason, old, new
    let last = audit_lines(&f).pop().unwrap();
    assert_eq!(last["action"], "force-push");
    assert_eq!(last["dry_run"], false);
    assert_eq!(last["reason"], WHY);
    assert_eq!(audit_lines(&f).iter().filter(|l| l["action"] == "force-push" && l["dry_run"] == false).count(), 1, "one audit line per real push");
    assert_eq!((last["old"].as_str(), last["new"].as_str(), last["branch"].as_str()), (Some(f.old.as_str()), Some(new.as_str()), Some("feat")));
    // and `repo action=audit` shows it, text and json
    let (a, e) = crate::call("repo", json!({"action": "audit", "n": 3}).as_object().unwrap());
    assert!(!e && a.contains("force-push") && a.contains(WHY) && a.contains(&format!("old={}", &f.old[..7])) && a.contains(&format!("new={}", &new[..7])), "{a}");
    let (a, e) = crate::call("repo", json!({"action": "audit", "as": "json", "limit": 2}).as_object().unwrap());
    assert!(!e, "{a}");
    let v: Value = serde_json::from_str(&a).unwrap();
    assert_eq!((v["entries"][0]["old"].as_str(), v["entries"][0]["new"].as_str()), (Some(f.old.as_str()), Some(new.as_str())), "{a}");
}

#[test]
fn undo_lists_the_force_push_shows_the_way_back_and_restores_it_behind_confirm() {
    let f = fixture("undo");
    let new = reword(&f);
    good(json!({"action": "push", "path": p(&f.work), "force": true}));
    good(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "reason": WHY}));
    let id = backups(&f.work)[0].trim_start_matches("refs/gitforge/backup/").to_string();
    let l = good(json!({"action": "undo", "path": p(&f.work)}));
    assert!(l.contains(&id) && l.contains("force-feat"), "{l}");
    let t = good(json!({"action": "undo", "path": p(&f.work), "id": id}));
    assert!(t.starts_with("DRY RUN, nothing was changed."), "{t}");
    assert!(t.contains(&format!("force-push {} back to origin feat", &f.old[..7])) && t.contains(&format!("--force-with-lease=refs/heads/feat:{new}")), "{t}");
    assert!(t.contains("the local branch is not moved"), "{t}");
    assert_eq!(remote_head(&f, "feat"), new, "the plan must not push");
    let t = good(json!({"action": "undo", "path": p(&f.work), "id": id, "confirm": true}));
    assert!(t.contains(&format!("restored origin feat to {}", &f.old[..7])), "{t}");
    assert_eq!(remote_head(&f, "feat"), f.old);
    assert_eq!(head(&f.work), new, "the local branch stays where it was");
    // the state that was replaced is saved too, so the restore can be undone
    assert_eq!(backups(&f.work).len(), 2);
    let last = audit_lines(&f).pop().unwrap();
    assert_eq!((last["action"].as_str(), last["restored"].as_str()), (Some("undo"), Some(id.as_str())));
    // restoring again: the remote is not at the state this backup replaced any more
    let e = bad(json!({"action": "undo", "path": p(&f.work), "id": id, "confirm": true}));
    assert!(e.contains("moved") || e.contains("not at"), "{e}");
    assert_eq!(remote_head(&f, "feat"), f.old);
}

#[test]
fn undo_refuses_when_someone_pushed_after_the_force_push() {
    let f = fixture("undo-moved");
    reword(&f);
    good(json!({"action": "push", "path": p(&f.work), "force": true}));
    good(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "reason": WHY}));
    let id = backups(&f.work)[0].trim_start_matches("refs/gitforge/backup/").to_string();
    let other = elsewhere(&f, "other-undo");
    sh(&other, &["switch", "-q", "feat"]);
    commit(&other, "o.txt", "theirs\n", "theirs");
    sh(&other, &["push", "-q", "origin", "feat"]);
    let theirs = remote_head(&f, "feat");
    let e = bad(json!({"action": "undo", "path": p(&f.work), "id": id, "confirm": true}));
    assert!(e.contains("moved"), "{e}");
    assert_eq!(remote_head(&f, "feat"), theirs, "their commit must survive");
}

/// A second clone of the bare remote, to play the colleague.
fn elsewhere(f: &Fx, tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("forge-force-other-{}-{}-{tag}", std::process::id(), nanos()));
    sh(&f.work, &["clone", "-q", f.bare.to_str().unwrap(), d.to_str().unwrap()]);
    sh(&d, &["config", "user.name", "Other Person"]);
    sh(&d, &["config", "user.email", "other@example.com"]);
    sh(&d, &["config", "commit.gpgsign", "false"]);
    d
}

#[test]
fn a_push_by_someone_else_after_the_plan_stops_the_force_push() {
    let f = fixture("moved");
    reword(&f);
    good(json!({"action": "push", "path": p(&f.work), "force": true}));
    let other = elsewhere(&f, "other-moved");
    sh(&other, &["switch", "-q", "feat"]);
    commit(&other, "o.txt", "theirs\n", "theirs");
    sh(&other, &["push", "-q", "origin", "feat"]);
    let theirs = remote_head(&f, "feat");
    let e = bad(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "reason": WHY}));
    assert!(e.contains("moved") && e.contains("dry run"), "{e}");
    assert_eq!(remote_head(&f, "feat"), theirs, "their commit must survive");
    assert!(backups(&f.work).is_empty(), "nothing was pushed, so no backup");
    // a new plan shows their commit among those that would disappear
    let t = good(json!({"action": "push", "path": p(&f.work), "force": true}));
    assert!(t.contains("commits that disappear from the remote: 2") && t.contains("theirs"), "{t}");
    assert!(t.contains("by other authors"), "{t}");
}

#[test]
fn the_lease_itself_rejects_a_stale_expected_sha_and_leaves_the_remote_alone() {
    let f = fixture("lease");
    reword(&f);
    let other = elsewhere(&f, "other-lease");
    sh(&other, &["switch", "-q", "feat"]);
    commit(&other, "o.txt", "theirs\n", "theirs");
    sh(&other, &["push", "-q", "origin", "feat"]);
    let theirs = remote_head(&f, "feat");
    let e = crate::force::lease_push(&f.work, "origin", "feat", &f.old).unwrap_err();
    assert!(e.contains("stale") || e.contains("rejected") || e.contains("lease"), "{e}");
    assert_eq!(remote_head(&f, "feat"), theirs);
    // with the right expected value the same call goes through
    crate::force::lease_push(&f.work, "origin", "feat", &theirs).unwrap();
    assert_eq!(remote_head(&f, "feat"), head(&f.work));
}

#[test]
fn what_cannot_be_forced_is_refused_with_the_reason() {
    let f = fixture("refuse");
    let w = p(&f.work).to_string();
    let go = |extra: Value| {
        let mut v = json!({"action": "push", "path": w, "force": true});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    // nothing to replace: the remote branch has no newer or different commit
    let e = bad(go(json!({})));
    assert!(e.contains("nothing to force") || e.contains("already"), "{e}");
    // fast-forward: a plain push does it
    commit(&f.work, "d.txt", "four\n", "fourth");
    let e = bad(go(json!({})));
    assert!(e.contains("plain push") && e.contains("not needed"), "{e}");
    // a branch the remote does not have
    sh(&f.work, &["switch", "-q", "-c", "fresh"]);
    let e = bad(go(json!({})));
    assert!(e.contains("does not exist on origin") && e.contains("plain push"), "{e}");
    // tags, other refs, mirror, delete
    sh(&f.work, &["switch", "-q", "feat"]);
    sh(&f.work, &["tag", "v1"]);
    for (k, v) in [("ref", json!("v1")), ("name", json!("v1")), ("mirror", json!(true)), ("delete", json!(true)), ("tags", json!(true)), ("all", json!(true))] {
        let e = bad(go(json!({k: v, "confirm": true, "reason": WHY})));
        assert!(e.contains("not supported"), "{k}: {e}");
    }
    assert!(sh(&f.bare, &["tag", "--list"]).trim().is_empty(), "no tag may reach the remote");
    // detached HEAD
    sh(&f.work, &["switch", "-q", "--detach"]);
    let e = bad(go(json!({})));
    assert!(e.contains("detached"), "{e}");
    sh(&f.work, &["switch", "-q", "feat"]);
    // an unknown remote
    sh(&f.work, &["config", "branch.feat.remote", "nowhere"]);
    let e = bad(go(json!({})));
    assert!(e.contains("remote \"nowhere\" does not exist"), "{e}");
    assert_eq!(remote_head(&f, "feat"), f.old);
}

#[test]
fn the_default_branch_and_unrelated_history_are_blocked_until_named_with_a_reason() {
    let f = fixture("default");
    sh(&f.work, &["switch", "-q", "main"]);
    commit(&f.work, "m.txt", "m\n", "main second");
    sh(&f.work, &["push", "-q", "origin", "main"]);
    let old = head(&f.work);
    sh(&f.work, &["commit", "-q", "--amend", "-m", "main second, reworded"]);
    let t = good(json!({"action": "push", "path": p(&f.work), "force": true}));
    assert!(t.contains("target is the default branch of the remote: yes") && t.contains("BLOCKED") && t.contains("accept=[\"default-branch:main\"]"), "{t}");
    let e = bad(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "reason": WHY}));
    assert!(e.contains("default branch"), "{e}");
    assert_eq!(remote_head(&f, "main"), old);
    let t = good(json!({"action": "push", "path": p(&f.work), "force": true, "accept": ["default-branch:main"], "reason": WHY}));
    assert!(t.contains("override") && t.contains("default-branch:main") && !t.contains("BLOCKED"), "{t}");
    good(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "accept": ["default-branch:main"], "reason": WHY}));
    assert_eq!(remote_head(&f, "main"), head(&f.work));
    let last = audit_lines(&f).pop().unwrap();
    assert_eq!(last["accepted"], json!(["default-branch:main"]));
    // unrelated history on a feature branch: a different root commit shares nothing with the remote branch
    sh(&f.work, &["switch", "-q", "--orphan", "island"]);
    commit(&f.work, "z.txt", "z\n", "island root");
    sh(&f.work, &["push", "-q", "origin", "island:feat2"]);
    sh(&f.work, &["switch", "-q", "--orphan", "root2"]);
    commit(&f.work, "y.txt", "y\n", "other root");
    sh(&f.work, &["branch", "-q", "-M", "feat2"]);
    let t = good(json!({"action": "push", "path": p(&f.work), "force": true}));
    assert!(t.contains("no common ancestor") && t.contains("BLOCKED") && t.contains("unrelated-history:feat2"), "{t}");
    let e = bad(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "reason": WHY}));
    assert!(e.contains("no common ancestor"), "{e}");
}

#[test]
fn the_publish_gate_runs_on_the_commits_that_would_be_sent() {
    let f = fixture("gate");
    reword(&f);
    use_check(&fake_check("find", "printf 'secret    src/a.rs:12:token = ...\\n'\necho '1 findings'\nexit 1"));
    let t = good(json!({"action": "push", "path": p(&f.work), "force": true}));
    assert!(t.contains("BLOCKED") && t.contains("src/a.rs:12"), "{t}");
    let e = bad(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "reason": WHY}));
    assert!(e.contains("src/a.rs:12") && e.contains("accept"), "{e}");
    assert_eq!(remote_head(&f, "feat"), f.old);
    assert!(backups(&f.work).is_empty());
    // a reviewed finding goes through, by name, and is audited
    good(json!({"action": "push", "path": p(&f.work), "force": true}));
    let t = good(json!({"action": "push", "path": p(&f.work), "force": true, "confirm": true, "accept": ["src/a.rs:12"], "reason": WHY}));
    assert!(t.starts_with("force-pushed feat to origin") && t.contains("override"), "{t}");
    assert_eq!(remote_head(&f, "feat"), head(&f.work));
}

#[test]
fn a_dirty_work_tree_is_a_warning_not_a_refusal() {
    let f = fixture("dirty");
    reword(&f);
    std::fs::write(f.work.join("a.txt"), "changed\n").unwrap();
    let t = good(json!({"action": "push", "path": p(&f.work), "force": true}));
    assert!(t.contains("warning: 1 uncommitted file(s)") && t.contains("not part of the push"), "{t}");
    assert!(!t.contains("BLOCKED"), "{t}");
}

#[test]
fn a_plain_push_of_a_rewritten_branch_still_says_how_to_force() {
    let f = fixture("plain");
    reword(&f);
    let e = bad(json!({"action": "push", "path": p(&f.work), "confirm": true}));
    assert!(e.contains("push failed") && e.contains("force=true"), "{e}");
    assert_eq!(remote_head(&f, "feat"), f.old);
}
