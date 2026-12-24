//! Phase P2 against throwaway repositories: backups and undo, reset, rebase plans, conflict resolution, bisect, stash,
//! cherry-pick and revert. No network. Every test holds `ENV_LOCK` so the audit log goes to a temp folder.

use std::path::Path;
use std::sync::MutexGuard;

use serde_json::{Value, json};

use crate::git::testutil::{commit, repo, sh};

fn guard() -> MutexGuard<'static, ()> {
    let g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        std::env::set_var("MXP_FORGE_DIR", std::env::temp_dir().join(format!("forge-p2-state-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0))));
        std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
        std::env::set_var("GIT_CONFIG_SYSTEM", "/dev/null");
    }
    g
}

fn call(tool: &str, v: Value) -> (String, bool) {
    crate::call(tool, v.as_object().unwrap())
}

fn good(tool: &str, v: Value) -> String {
    let (t, e) = call(tool, v);
    assert!(!e, "{t}");
    t
}

fn bad(tool: &str, v: Value) -> String {
    let (t, e) = call(tool, v);
    assert!(e, "expected an error, got: {t}");
    t
}

fn js(tool: &str, mut v: Value) -> Value {
    v["as"] = json!("json");
    serde_json::from_str(&good(tool, v)).unwrap_or_else(|e| panic!("not json: {e}"))
}

fn p(d: &Path) -> &str {
    d.to_str().unwrap()
}

fn head(d: &Path) -> String {
    sh(d, &["rev-parse", "HEAD"]).trim().to_string()
}

fn backups(d: &Path) -> Vec<String> {
    sh(d, &["for-each-ref", "--format=%(objectname) %(refname)", "refs/gitforge/backup"]).lines().map(String::from).collect()
}

fn files_of(d: &Path, rev: &str) -> String {
    sh(d, &["ls-tree", "-r", "--name-only", rev])
}

// ---------------------------------------------------------------------------------------------------------------
// 1. backups and undo

#[test]
fn amend_is_backed_up_under_a_ref_and_a_log_and_undo_restores_it() {
    let _g = guard();
    let d = repo("undo");
    commit(&d, "a.txt", "one\n", "first");
    commit(&d, "b.txt", "b\n", "second");
    let before = head(&d);
    good("change", json!({"action": "amend", "path": p(&d), "msg": "second, reworded", "confirm": true}));
    let after = head(&d);
    assert_ne!(before, after);
    let refs = backups(&d);
    assert_eq!(refs.len(), 1, "{refs:?}");
    assert!(refs[0].starts_with(&before) && refs[0].contains(" refs/gitforge/backup/") && refs[0].ends_with("-amend"), "{refs:?}");
    let log = std::fs::read_to_string(d.join(".git/gitforge/backups.jsonl")).unwrap();
    let e: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    assert_eq!((e["what"].as_str(), e["sha"].as_str(), e["branch"].as_str()), (Some("amend"), Some(before.as_str()), Some("main")));

    // the default is the list
    let t = good("change", json!({"action": "undo", "path": p(&d)}));
    assert!(t.contains("1 backup") && t.contains("amend") && t.contains(&before[..7]) && t.contains("second"), "{t}");
    let j = js("change", json!({"action": "undo", "path": p(&d)}));
    assert_eq!(j["view"], "undo");
    let id = j["entries"][0]["id"].as_str().unwrap().to_string();
    assert_eq!((j["entries"][0]["what"].as_str(), j["entries"][0]["subject"].as_str()), (Some("amend"), Some("second")));

    // a dry run changes nothing and says what comes back
    let t = good("change", json!({"action": "undo", "path": p(&d), "id": id}));
    assert!(t.starts_with("DRY RUN") && t.contains("second, reworded") && t.contains(&before[..7]), "{t}");
    assert_eq!(head(&d), after);
    assert_eq!(backups(&d).len(), 1);

    let t = good("change", json!({"action": "undo", "path": p(&d), "id": id, "confirm": true}));
    assert!(t.contains("restored main") && t.contains(&before[..7]), "{t}");
    assert_eq!(head(&d), before);
    // nothing is deleted: the amended commit is kept under a new backup, the first ref stays
    let refs = backups(&d);
    assert_eq!(refs.len(), 2, "{refs:?}");
    assert!(refs.iter().any(|r| r.starts_with(&after) && r.ends_with("-undo")), "{refs:?}");
    assert!(refs.iter().any(|r| r.starts_with(&before) && r.ends_with("-amend")), "{refs:?}");
    assert!(bad("change", json!({"action": "undo", "path": p(&d), "id": "no-such-id"})).contains("no backup"));
}

#[test]
fn fixup_and_hard_reset_are_backed_up_and_the_worktree_changes_come_back_through_the_stash() {
    let _g = guard();
    let d = repo("reset");
    commit(&d, "a.txt", "one\n", "first");
    commit(&d, "b.txt", "b\n", "second");
    commit(&d, "c.txt", "c\n", "third");
    let third = head(&d);
    // fixup records HEAD before the new commit
    std::fs::write(d.join("a.txt"), "one fixed\n").unwrap();
    sh(&d, &["add", "a.txt"]);
    let first = sh(&d, &["rev-list", "--max-parents=0", "HEAD"]);
    good("change", json!({"action": "fixup", "path": p(&d), "id": first.trim(), "confirm": true}));
    assert!(backups(&d).iter().any(|r| r.starts_with(&third) && r.ends_with("-fixup")));
    let with_fix = head(&d);

    // a hard reset: dry run first
    std::fs::write(d.join("b.txt"), "dirty\n").unwrap();
    let t = good("change", json!({"action": "reset", "path": p(&d), "ref": "HEAD~2", "kind": "hard"}));
    assert!(t.starts_with("DRY RUN") && t.contains("hard") && t.contains("b.txt") && t.contains("backup"), "{t}");
    assert_eq!(head(&d), with_fix);
    assert_eq!(std::fs::read_to_string(d.join("b.txt")).unwrap(), "dirty\n");

    good("change", json!({"action": "reset", "path": p(&d), "ref": "HEAD~2", "kind": "hard", "confirm": true}));
    assert_eq!(head(&d), sh(&d, &["rev-parse", "HEAD"]).trim());
    assert_eq!(sh(&d, &["log", "-1", "--format=%s"]).trim(), "second");
    assert_eq!(std::fs::read_to_string(d.join("b.txt")).unwrap(), "b\n", "the hard reset really discards the change");
    let refs = backups(&d);
    assert!(refs.iter().any(|r| r.starts_with(&with_fix) && r.ends_with("-reset")), "{refs:?}");
    assert!(refs.iter().any(|r| r.ends_with("-reset-worktree")), "dirty tracked changes are saved too: {refs:?}");

    // undo of the head brings the commits back, undo of the worktree backup puts the change into the stash
    let j = js("change", json!({"action": "undo", "path": p(&d)}));
    let entries = j["entries"].as_array().unwrap();
    let h = entries.iter().find(|e| e["what"] == "reset").unwrap()["id"].as_str().unwrap().to_string();
    let w = entries.iter().find(|e| e["what"] == "reset-worktree").unwrap()["id"].as_str().unwrap().to_string();
    good("change", json!({"action": "undo", "path": p(&d), "id": h, "confirm": true}));
    assert_eq!(head(&d), with_fix);
    good("change", json!({"action": "undo", "path": p(&d), "id": w, "confirm": true}));
    assert!(sh(&d, &["stash", "list"]).contains("gitforge"), "{}", sh(&d, &["stash", "list"]));
    assert_eq!(sh(&d, &["show", "stash@{0}:b.txt"]), "dirty\n");

    // soft and mixed keep the files, a bad kind is refused
    good("change", json!({"action": "reset", "path": p(&d), "ref": "HEAD~1", "kind": "soft", "confirm": true}));
    assert!(sh(&d, &["diff", "--cached", "--name-only"]).contains("a.txt"));
    assert!(bad("change", json!({"action": "reset", "path": p(&d), "ref": "HEAD~1", "kind": "merge"})).contains("soft, mixed or hard"));
    assert!(bad("change", json!({"action": "reset", "path": p(&d)})).contains("`ref`"));
}

#[test]
fn status_names_a_conflicted_operation_in_progress() {
    let _g = guard();
    let d = repo("state");
    commit(&d, "c.txt", "x\nbase\ny\n", "base");
    sh(&d, &["checkout", "-q", "-b", "other"]);
    commit(&d, "c.txt", "x\nother\ny\n", "other");
    sh(&d, &["checkout", "-q", "main"]);
    commit(&d, "c.txt", "x\nmine\ny\n", "mine");
    assert!(!std::process::Command::new("git").arg("-C").arg(&d).args(["merge", "other"]).output().unwrap().status.success());
    let t = good("repo", json!({"action": "status", "path": p(&d)}));
    assert!(t.contains("in progress: merge"), "{t}");
    let j = js("repo", json!({"action": "status", "path": p(&d)}));
    assert_eq!(j["state"], "merge");
}

// ---------------------------------------------------------------------------------------------------------------
// 2. rebase as a plan

/// main: base, then m1 after the fork; feature: f1, f2, f3 (HEAD on feature). Returns the repo and the short shas of f1..f3.
fn feature(tag: &str) -> (std::path::PathBuf, Vec<String>) {
    let d = repo(tag);
    commit(&d, "a.txt", "a1\na2\na3\n", "base");
    sh(&d, &["checkout", "-q", "-b", "feature"]);
    commit(&d, "f1.txt", "f1\n", "feat one");
    commit(&d, "f2.txt", "f2\n", "feat two");
    commit(&d, "f3.txt", "f3\n", "feat three");
    sh(&d, &["checkout", "-q", "main"]);
    commit(&d, "m1.txt", "m1\n", "main one");
    sh(&d, &["checkout", "-q", "feature"]);
    let shas = sh(&d, &["log", "--reverse", "--format=%h", "main..feature"]).lines().map(String::from).collect();
    (d, shas)
}

fn subjects(d: &Path, range: &str) -> Vec<String> {
    sh(d, &["log", "--format=%s", range]).lines().map(String::from).collect()
}

#[test]
fn rebase_shows_the_plan_and_applies_it_without_an_editor() {
    let _g = guard();
    let (d, s) = feature("rebase");
    let old = head(&d);
    // the default plan: every commit is a pick, nothing runs
    let t = good("change", json!({"action": "rebase", "path": p(&d), "base": "main"}));
    assert!(t.starts_with("DRY RUN") && t.contains("rebase feature onto") && t.contains("3 commits") && t.contains(&format!("1 pick {}", s[0])) && t.contains("feat three"), "{t}");
    assert!(t.contains("worktree clean") && t.contains("pick, reword, squash, fixup, drop, edit"), "{t}");
    assert_eq!(head(&d), old);
    assert!(backups(&d).is_empty(), "a dry run makes no backup");
    let j = js("change", json!({"action": "rebase", "path": p(&d), "base": "main"}));
    assert_eq!(j["view"], "rebase_plan");
    assert_eq!(j["commits"].as_array().unwrap().len(), 3);
    assert_eq!(j["commits"][2]["subject"], "feat three");

    // a plan: reword the first, fold the second into it, drop the third
    let plan = json!([format!("reword {} feat: one and two", s[0]), format!("fixup {}", s[1]), format!("drop {}", s[2])]);
    let t = good("change", json!({"action": "rebase", "path": p(&d), "base": "main", "plan": plan}));
    assert!(t.contains("1 reword") && t.contains("-> feat: one and two") && t.contains("3 drop"), "{t}");
    assert_eq!(head(&d), old);
    let t = good("change", json!({"action": "rebase", "path": p(&d), "base": "main", "plan": plan, "confirm": true}));
    assert!(t.contains("rebase of feature onto") && t.contains("done") && t.contains("backup"), "{t}");
    assert_eq!(subjects(&d, "main..feature"), ["feat: one and two"]);
    assert_eq!(subjects(&d, "feature~1..feature~0").len(), 1);
    let tree = files_of(&d, "feature");
    assert!(tree.contains("f1.txt") && tree.contains("f2.txt") && tree.contains("m1.txt") && !tree.contains("f3.txt"), "{tree}");
    // the old tip is still reachable through the backup ref, and `undo` brings the branch back
    let refs = backups(&d);
    assert!(refs.iter().any(|r| r.starts_with(&old) && r.ends_with("-rebase")), "{refs:?}");
    good("change", json!({"action": "undo", "path": p(&d), "id": "last", "confirm": true}));
    assert_eq!(subjects(&d, "main..feature"), ["feat three", "feat two", "feat one"]);
    assert!(std::fs::read_dir(d.join(".git/gitforge")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("rebase-seq")), "the sequence editor script is kept");
}

#[test]
fn rebase_checks_the_plan_and_puts_uncommitted_changes_back() {
    let _g = guard();
    let (d, s) = feature("rebase-bad");
    let run = |plan: Value| bad("change", json!({"action": "rebase", "path": p(&d), "base": "main", "plan": plan}));
    assert!(run(json!([format!("pick {}", s[0]), format!("pick {}", s[1])])).contains("not in the plan"));
    assert!(run(json!([format!("squash {}", s[0]), format!("pick {}", s[1]), format!("pick {}", s[2])])).contains("cannot be a squash"));
    assert!(run(json!([format!("pick {}", s[0]), format!("pick {}", s[0]), format!("pick {}", s[1]), format!("pick {}", s[2])])).contains("twice"));
    assert!(run(json!([format!("reword {}", s[0]), format!("pick {}", s[1]), format!("pick {}", s[2])])).contains("needs the new message"));
    assert!(run(json!([format!("pick {} oops", s[0]), format!("pick {}", s[1]), format!("pick {}", s[2])])).contains("only reword takes a message"));
    assert!(run(json!(["rewrite abcdef1", "pick x"])).contains("the action is one of"));
    assert!(run(json!(["pick deadbeef1"])).contains("not one of the commits"));
    let tok = format!("{}{}", "ghp_", "abcdefghij0123456789abcdefghij0123456789");
    assert!(run(json!([format!("reword {} key {tok}", s[0]), format!("pick {}", s[1]), format!("pick {}", s[2])])).contains("looks like it contains"));
    assert!(bad("change", json!({"action": "rebase", "path": p(&d)})).contains("`base`"));
    assert!(bad("change", json!({"action": "rebase", "path": p(&d), "base": "--abort"})).contains("bad ref"));
    // nothing changed
    assert_eq!(subjects(&d, "main..feature").len(), 3);

    // reordering, with uncommitted work in the tree: it is stashed and comes back
    std::fs::write(d.join("f1.txt"), "f1 edited\n").unwrap();
    let t = good("change", json!({"action": "rebase", "path": p(&d), "base": "main", "plan": [format!("pick {}", s[1]), format!("pick {}", s[2]), format!("pick {}", s[0])]}));
    assert!(t.contains("autostash: 1 uncommitted file"), "{t}");
    good("change", json!({"action": "rebase", "path": p(&d), "base": "main", "plan": [format!("pick {}", s[1]), format!("pick {}", s[2]), format!("pick {}", s[0])], "confirm": true}));
    assert_eq!(subjects(&d, "main..feature"), ["feat one", "feat three", "feat two"]);
    assert_eq!(std::fs::read_to_string(d.join("f1.txt")).unwrap(), "f1 edited\n");
    assert!(sh(&d, &["stash", "list"]).trim().is_empty(), "the autostash is gone");
    // nothing left to rebase
    assert!(good("change", json!({"action": "rebase", "path": p(&d), "base": "feature"})).contains("nothing to rebase"));
}

#[test]
fn rebase_refuses_commits_that_are_on_a_remote_unless_named_with_a_reason() {
    let _g = guard();
    let (d, s) = feature("rebase-pub");
    let bare = d.with_extension("bare");
    sh(&d, &["init", "-q", "--bare", p(&bare)]);
    sh(&d, &["remote", "add", "origin", p(&bare)]);
    sh(&d, &["push", "-q", "origin", "feature"]);
    let old = head(&d);
    let t = good("change", json!({"action": "rebase", "path": p(&d), "base": "main"}));
    assert!(t.contains("BLOCKED") && t.contains("on a remote branch") && t.contains(&format!("commit:{}", &s[0][..7])), "{t}");
    let e = bad("change", json!({"action": "rebase", "path": p(&d), "base": "main", "confirm": true}));
    assert!(e.contains("not rebased") && e.contains("published history"), "{e}");
    assert_eq!(head(&d), old);
    let ids: Vec<String> = s.iter().map(|x| format!("commit:{}", &x[..7])).collect();
    let e = bad("change", json!({"action": "rebase", "path": p(&d), "base": "main", "confirm": true, "accept": ids}));
    assert!(e.contains("needs `reason`"), "{e}");
    let t = good("change", json!({"action": "rebase", "path": p(&d), "base": "main", "confirm": true, "accept": ids, "reason": "feature branch of mine, nobody else has it"}));
    assert!(t.contains("done"), "{t}");
    assert_ne!(head(&d), old);
    assert_eq!(sh(&bare, &["rev-parse", "feature"]).trim(), old, "the remote is never touched");
    let log = std::fs::read_to_string(Path::new(&std::env::var("MXP_FORGE_DIR").unwrap()).join("audit.jsonl")).unwrap();
    assert!(log.lines().any(|l| l.contains("\"action\":\"rebase\"") && l.contains("nobody else has it")), "the override is audited");
}

#[test]
fn a_conflict_stops_the_rebase_with_the_files_and_abort_goes_back() {
    let _g = guard();
    let d = repo("rebase-conf");
    commit(&d, "c.txt", "x\nbase\ny\n", "base");
    sh(&d, &["checkout", "-q", "-b", "feature"]);
    commit(&d, "c.txt", "x\nfeature\ny\n", "feature edits c");
    commit(&d, "g.txt", "g\n", "feature adds g");
    sh(&d, &["checkout", "-q", "main"]);
    commit(&d, "c.txt", "x\nmain\ny\n", "main edits c");
    sh(&d, &["checkout", "-q", "feature"]);
    let old = head(&d);
    let t = good("change", json!({"action": "rebase", "path": p(&d), "base": "main", "confirm": true}));
    assert!(t.contains("STOPPED: rebase of feature onto") && t.contains("1 conflicted file") && t.contains("c.txt:") && t.contains("<<<<<<<"), "{t}");
    assert!(t.contains("action=resolve") && t.contains("step=continue") && t.contains("step=abort"), "{t}");
    let s = good("repo", json!({"action": "status", "path": p(&d)}));
    assert!(s.contains("in progress: rebase (1 of 2)"), "{s}");
    // another write is refused in the middle of it
    assert!(bad("change", json!({"action": "reset", "path": p(&d), "ref": "HEAD~1", "confirm": true})).contains("a rebase is in progress"));
    // continue with the conflict still there
    assert!(bad("change", json!({"action": "rebase", "path": p(&d), "step": "continue", "confirm": true})).contains("still conflicted"));
    // abort: a plan first, then the real thing
    let t = good("change", json!({"action": "rebase", "path": p(&d), "step": "abort"}));
    assert!(t.starts_with("DRY RUN"), "{t}");
    assert!(sh(&d, &["status", "--porcelain"]).contains("UU c.txt"));
    let t = good("change", json!({"action": "rebase", "path": p(&d), "step": "abort", "confirm": true}));
    assert!(t.contains("aborted") && t.contains("HEAD is back"), "{t}");
    assert_eq!(head(&d), old);
    assert_eq!(sh(&d, &["status", "--porcelain"]).trim(), "");
    assert!(bad("change", json!({"action": "rebase", "path": p(&d), "step": "continue", "confirm": true})).contains("no rebase is in progress"));
}

// ---------------------------------------------------------------------------------------------------------------
// 3. resolve

/// A merge of `side` into main with two conflicting hunks in c.txt. Returns the repo; the merge is stopped.
fn two_hunks(tag: &str) -> std::path::PathBuf {
    let d = repo(tag);
    let base = "head\none\nmid1\nmid2\nmid3\nmid4\ntwo\ntail\n";
    commit(&d, "c.txt", base, "base");
    sh(&d, &["checkout", "-q", "-b", "side"]);
    commit(&d, "c.txt", &base.replace("one", "one SIDE").replace("two", "two SIDE"), "side edits");
    sh(&d, &["checkout", "-q", "main"]);
    commit(&d, "c.txt", &base.replace("one", "one MAIN").replace("two", "two MAIN"), "main edits");
    let _ = std::process::Command::new("git").current_dir(&d).args(["merge", "side"]).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_SYSTEM", "/dev/null").output().unwrap();
    assert!(sh(&d, &["status", "--porcelain"]).contains("UU c.txt"));
    d
}

#[test]
fn resolve_settles_one_hunk_or_a_whole_file_and_never_leaves_markers_behind() {
    let _g = guard();
    let d = two_hunks("resolve");
    let c = good("repo", json!({"action": "conflicts", "path": p(&d)}));
    assert!(c.contains("c.txt: 2 hunks"), "{c}");
    assert_eq!(js("repo", json!({"action": "conflicts", "path": p(&d), "as": "json"}))["files"][0]["hunks"], 2);
    let before = std::fs::read_to_string(d.join("c.txt")).unwrap();

    // dry run: shows the result, changes nothing
    let t = good("change", json!({"action": "resolve", "path": p(&d), "file": "c.txt", "take": "theirs", "id": 2}));
    assert!(t.starts_with("DRY RUN") && t.contains("1 of 2 hunks settled with theirs (hunk 2); 1 left") && t.contains("+ two SIDE") && t.contains("not staged"), "{t}");
    assert_eq!(std::fs::read_to_string(d.join("c.txt")).unwrap(), before);

    // hunk 2 from theirs, hunk 1 still has its markers
    let t = good("change", json!({"action": "resolve", "path": p(&d), "file": "c.txt", "take": "theirs", "id": 2, "confirm": true}));
    assert!(t.contains("1 hunk settled with theirs, 1 left") && t.contains("saved to"), "{t}");
    let mid = std::fs::read_to_string(d.join("c.txt")).unwrap();
    assert!(mid.contains("two SIDE") && !mid.contains("two MAIN") && mid.contains("<<<<<<< ") && mid.contains("one MAIN") && mid.contains("one SIDE"), "{mid}");
    assert!(sh(&d, &["status", "--porcelain"]).contains("UU c.txt"), "still unmerged while a marker is left");

    // the last hunk with both: ours then theirs, file is staged
    let t = good("change", json!({"action": "resolve", "path": p(&d), "file": "c.txt", "take": "both", "id": 1, "confirm": true}));
    assert!(t.contains("staged") && t.contains("no conflicted file is left") && t.contains("step=continue"), "{t}");
    let fin = std::fs::read_to_string(d.join("c.txt")).unwrap();
    assert_eq!(fin, "head\none MAIN\none SIDE\nmid1\nmid2\nmid3\nmid4\ntwo SIDE\ntail\n");
    assert!(!fin.contains("<<<<") && !fin.contains(">>>>") && !fin.lines().any(|l| l.starts_with("=======")));
    assert!(sh(&d, &["status", "--porcelain"]).starts_with("M  c.txt"), "{}", sh(&d, &["status", "--porcelain"]));
    // the original with its markers is kept
    let kept: Vec<_> = std::fs::read_dir(d.join(".git/gitforge")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).filter(|n| n.starts_with("resolve-")).collect();
    assert_eq!(kept.len(), 2, "{kept:?}");
    // the merge finishes with a normal commit
    let t = good("change", json!({"action": "commit", "path": p(&d), "msg": "merge side", "confirm": true}));
    assert!(t.contains("committed"), "{t}");
}

#[test]
fn resolve_whole_file_with_ours_and_the_refusals() {
    let _g = guard();
    let d = two_hunks("resolve-all");
    let e = |a: Value| bad("change", {
        let mut o = json!({"action": "resolve", "path": p(&d), "file": "c.txt", "take": "ours"});
        for (k, v) in a.as_object().unwrap() {
            o[k] = v.clone();
        }
        o
    });
    assert!(e(json!({"take": "mine"})).contains("ours, theirs or both"));
    assert!(e(json!({"take": null})).contains("`take`"));
    assert!(e(json!({"file": "../x"})).contains("bad path"));
    assert!(e(json!({"file": "nope.txt"})).contains("not a conflicted file"));
    assert!(e(json!({"id": 3})).contains("only 2 conflict hunks"));
    assert!(e(json!({"id": 0})).contains("hunk number"));
    let t = good("change", json!({"action": "resolve", "path": p(&d), "file": "c.txt", "take": "ours", "confirm": true}));
    assert!(t.contains("2 hunks settled with ours, 0 left; staged"), "{t}");
    assert_eq!(std::fs::read_to_string(d.join("c.txt")).unwrap(), "head\none MAIN\nmid1\nmid2\nmid3\nmid4\ntwo MAIN\ntail\n");
    // now it has no markers and is no longer conflicted
    assert!(e(json!({})).contains("not a conflicted file"));
}

#[test]
fn resolve_refuses_broken_markers_without_writing_and_works_through_a_rebase() {
    let _g = guard();
    let d = two_hunks("resolve-broken");
    let f = d.join("c.txt");
    let ok = std::fs::read_to_string(&f).unwrap();
    std::fs::write(&f, ok.replacen(">>>>>>>", "xxxxxxx", 1)).unwrap();
    let broken = std::fs::read_to_string(&f).unwrap();
    let e = bad("change", json!({"action": "resolve", "path": p(&d), "file": "c.txt", "take": "ours", "confirm": true}));
    assert!(e.contains("never ends") || e.contains("broken"), "{e}");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), broken, "nothing was written");
    // a marker-shaped line in text before the first hunk is not a hunk
    std::fs::write(&f, format!("Title\n=======\n{ok}")).unwrap();
    let t = good("change", json!({"action": "resolve", "path": p(&d), "file": "c.txt", "take": "ours", "confirm": true}));
    assert!(t.contains("2 hunks settled"), "{t}");
    assert!(std::fs::read_to_string(&f).unwrap().starts_with("Title\n=======\nhead\n"));

    // through a rebase: resolve, then continue, and the rebase is done
    let d = repo("resolve-rebase");
    commit(&d, "c.txt", "x\nbase\ny\n", "base");
    sh(&d, &["checkout", "-q", "-b", "feature"]);
    commit(&d, "c.txt", "x\nfeature\ny\n", "feature edits c");
    sh(&d, &["checkout", "-q", "main"]);
    commit(&d, "c.txt", "x\nmain\ny\n", "main edits c");
    sh(&d, &["checkout", "-q", "feature"]);
    good("change", json!({"action": "rebase", "path": p(&d), "base": "main", "confirm": true}));
    let t = good("change", json!({"action": "resolve", "path": p(&d), "file": "c.txt", "take": "both", "confirm": true}));
    assert!(t.contains("staged"), "{t}");
    let t = good("change", json!({"action": "rebase", "path": p(&d), "step": "continue", "confirm": true}));
    assert!(t.contains("rebase done"), "{t}");
    assert_eq!(std::fs::read_to_string(d.join("c.txt")).unwrap(), "x\nmain\nfeature\ny\n");
    assert_eq!(subjects(&d, "main..feature"), ["feature edits c"]);
    assert!(!good("repo", json!({"action": "status", "path": p(&d)})).contains("in progress"));
}

// ---------------------------------------------------------------------------------------------------------------
// 4. bisect

/// Eight commits on main; the sixth turns line 3 of calc.txt from "ok" into "bad". Returns repo and the shas.
fn history(tag: &str) -> (std::path::PathBuf, Vec<String>) {
    let d = repo(tag);
    for i in 1..=8 {
        let body = if i >= 6 { "l1\nl2\nbad\nl4\n" } else { "l1\nl2\nok\nl4\n" };
        std::fs::write(d.join("note.txt"), format!("{i}\n")).unwrap();
        std::fs::write(d.join("calc.txt"), body).unwrap();
        sh(&d, &["add", "-A"]);
        sh(&d, &["commit", "-q", "-m", &format!("change {i}")]);
    }
    let shas = sh(&d, &["log", "--reverse", "--format=%H"]).lines().map(String::from).collect();
    (d, shas)
}

#[test]
fn bisect_run_needs_confirm_runs_the_command_and_names_the_first_bad_line() {
    let _g = guard();
    let (d, s) = history("bisect");
    let args = |extra: Value| {
        let mut o = json!({"action": "bisect", "path": p(&d), "step": "run", "base": s[0], "cmd": "touch ran.marker; grep -q ok calc.txt"});
        for (k, v) in extra.as_object().unwrap() {
            o[k] = v.clone();
        }
        o
    };
    let t = good("change", args(json!({})));
    assert!(t.starts_with("DRY RUN") && t.contains("THIS EXECUTES CODE") && t.contains("8 commit") || t.contains("7 commit"), "{t}");
    assert!(t.contains("confirm=true") && t.contains("at most 60 s"), "{t}");
    assert!(!d.join("ran.marker").exists(), "a dry run never runs the command");
    assert!(!d.join(".git/BISECT_LOG").exists());

    let t = good("change", args(json!({"confirm": true})));
    assert!(t.contains(&format!("first bad commit: {}", &s[5][..7])) && t.contains("change 6") && t.contains("calc.txt:3"), "{t}");
    assert!(t.contains("bisect reset; HEAD is") && t.contains("change 8"), "{t}");
    // back on the branch, nothing left of the search, the tree is clean (the marker the command made is untracked)
    assert_eq!(sh(&d, &["symbolic-ref", "--short", "HEAD"]).trim(), "main");
    assert!(!d.join(".git/BISECT_LOG").exists());
    assert_eq!(sh(&d, &["status", "--porcelain", "-uno"]).trim(), "");
    assert!(d.join("ran.marker").exists(), "it really ran in the checkout");
    assert!(!good("repo", json!({"action": "status", "path": p(&d)})).contains("in progress"));
    // as json
    let j = js("change", args(json!({"confirm": true, "as": "json"})));
    assert_eq!(j["view"], "bisect");
    assert_eq!(j["first_bad"]["sha"], s[5]);
    assert_eq!(j["first_bad"]["locations"][0]["file"], "calc.txt");
    assert_eq!(j["first_bad"]["locations"][0]["line"], 3);
    // the run is in the audit log, with the command
    let log = std::fs::read_to_string(Path::new(&std::env::var("MXP_FORGE_DIR").unwrap()).join("audit.jsonl")).unwrap();
    assert!(log.lines().any(|l| l.contains("bisect-run") && l.contains("grep -q ok calc.txt")));
}

#[test]
fn bisect_run_stops_a_slow_command_caps_output_and_resets_in_every_case() {
    let _g = guard();
    let (d, s) = history("bisect-limits");
    let reset_ok = |d: &Path| {
        assert_eq!(sh(d, &["symbolic-ref", "--short", "HEAD"]).trim(), "main");
        assert!(!d.join(".git/BISECT_LOG").exists());
    };
    // over the limit: the search stops instead of calling the commit bad
    let t0 = std::time::Instant::now();
    let e = bad("change", json!({"action": "bisect", "path": p(&d), "step": "run", "base": s[0], "cmd": "sleep 30", "timeout": 1, "confirm": true}));
    assert!(t0.elapsed().as_secs() < 20, "the command was stopped");
    assert!(e.contains("over the time limit") && e.contains("bisect reset; HEAD is"), "{e}");
    reset_ok(&d);
    // a flood of output: only the last lines come back
    let t = good("change", json!({"action": "bisect", "path": p(&d), "step": "run", "base": s[0], "cmd": "seq 1 5000; grep -q ok calc.txt", "confirm": true}));
    assert!(t.lines().count() < 60 && t.len() < 6000, "{} lines {} bytes", t.lines().count(), t.len());
    assert!(t.contains("first bad commit") && !t.contains("\n2500\n"), "{t}");
    reset_ok(&d);
    // a command that cannot answer (exit 127 is bad, 130 aborts): reported, still reset
    let e = bad("change", json!({"action": "bisect", "path": p(&d), "step": "run", "base": s[0], "cmd": "exit 130", "confirm": true}));
    assert!(e.contains("did not finish") && e.contains("bisect reset"), "{e}");
    reset_ok(&d);
}

#[test]
fn bisect_refuses_what_would_lose_work_and_steps_by_hand() {
    let _g = guard();
    let (d, s) = history("bisect-hand");
    let run = |a: Value| {
        let mut o = json!({"action": "bisect", "path": p(&d)});
        for (k, v) in a.as_object().unwrap() {
            o[k] = v.clone();
        }
        o
    };
    assert!(good("change", run(json!({}))).contains("no bisect in progress"));
    assert!(bad("change", run(json!({"step": "good", "confirm": true}))).contains("no bisect in progress"));
    assert!(bad("change", run(json!({"step": "result"}))).contains("no bisect in progress"));
    assert!(bad("change", run(json!({"step": "fly"}))).contains("one of start, good"));
    assert!(bad("change", run(json!({"step": "run", "base": s[0]}))).contains("`cmd`"));
    assert!(bad("change", run(json!({"step": "run", "cmd": "true"}))).contains("`base`"));
    assert!(bad("change", run(json!({"step": "run", "base": s[0], "cmd": "true", "timeout": 9999}))).contains("1 to 600"));
    assert!(bad("change", run(json!({"step": "start", "base": s[7], "ref": s[2]}))).contains("ancestor"));
    assert!(bad("change", run(json!({"step": "start", "base": s[7]}))).contains("same"));
    std::fs::write(d.join("calc.txt"), "edited\n").unwrap();
    assert!(bad("change", run(json!({"step": "start", "base": s[0], "confirm": true}))).contains("uncommitted"));
    sh(&d, &["checkout", "--", "calc.txt"]);

    // by hand: start, mark, find, reset
    let t = good("change", run(json!({"step": "start", "base": s[0], "confirm": true})));
    assert!(t.contains("bisect started") && t.contains("backup"), "{t}");
    assert!(good("repo", json!({"action": "status", "path": p(&d)})).contains("in progress: bisect"));
    assert!(bad("change", run(json!({"action": "reset", "step": null, "ref": "HEAD~1", "confirm": true}))).contains("bisect is in progress"));
    let mut said = String::new();
    for _ in 0..6 {
        let cur = std::fs::read_to_string(d.join("calc.txt")).unwrap();
        let st = if cur.contains("bad") { "bad" } else { "good" };
        let dry = good("change", run(json!({"step": st})));
        assert!(dry.starts_with("DRY RUN"), "{dry}");
        said = good("change", run(json!({"step": st, "confirm": true})));
        if said.contains("first bad commit") {
            break;
        }
    }
    assert!(said.contains(&format!("first bad commit: {}", &s[5][..7])) && said.contains("calc.txt:3") && said.contains("step=reset"), "{said}");
    assert!(good("change", run(json!({"step": "result"}))).contains("first bad commit"));
    let t = good("change", run(json!({"step": "reset", "confirm": true})));
    assert!(t.contains("bisect reset"), "{t}");
    assert_eq!(sh(&d, &["symbolic-ref", "--short", "HEAD"]).trim(), "main");
    assert!(bad("change", run(json!({"step": "reset", "confirm": true}))).contains("no bisect in progress"));
}

// ---------------------------------------------------------------------------------------------------------------
// 5. stash writes, cherry-pick, revert

#[test]
fn stash_push_pop_apply_and_drop_with_a_way_back() {
    let _g = guard();
    let d = repo("stash");
    commit(&d, "a.txt", "a\n", "base");
    commit(&d, "b.txt", "b\n", "base b");
    assert!(bad("change", json!({"action": "stash", "path": p(&d), "step": "push", "msg": "wip"})).contains("nothing to stash"));
    std::fs::write(d.join("a.txt"), "a edited\n").unwrap();
    std::fs::write(d.join("b.txt"), "b edited\n").unwrap();
    assert!(bad("change", json!({"action": "stash", "path": p(&d)})).contains("`step`"));
    assert!(bad("change", json!({"action": "stash", "path": p(&d), "step": "push"})).contains("`msg`"));
    let tok = format!("{}{}", "ghp_", "abcdefghij0123456789abcdefghij0123456789");
    assert!(bad("change", json!({"action": "stash", "path": p(&d), "step": "push", "msg": tok})).contains("looks like"));
    let t = good("change", json!({"action": "stash", "path": p(&d), "step": "push", "msg": "half done", "files": ["a.txt"]}));
    assert!(t.starts_with("DRY RUN") && t.contains("1 changed file") && t.contains("a.txt") && !t.contains("b.txt"), "{t}");
    assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "a edited\n");
    let t = good("change", json!({"action": "stash", "path": p(&d), "step": "push", "msg": "half done", "files": ["a.txt"], "confirm": true}));
    assert!(t.contains("stashed 1 file(s) as stash@{0}"), "{t}");
    assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "a\n");
    assert_eq!(std::fs::read_to_string(d.join("b.txt")).unwrap(), "b edited\n", "the other file stays");
    assert!(good("repo", json!({"action": "stash", "path": p(&d)})).contains("half done"));

    // apply keeps the entry, pop removes it (and keeps a backup)
    let t = good("change", json!({"action": "stash", "path": p(&d), "step": "apply"}));
    assert!(t.starts_with("DRY RUN") && t.contains("a.txt"), "{t}");
    good("change", json!({"action": "stash", "path": p(&d), "step": "apply", "confirm": true}));
    assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "a edited\n");
    assert_eq!(sh(&d, &["stash", "list"]).lines().count(), 1);
    sh(&d, &["checkout", "--", "a.txt"]);
    let t = good("change", json!({"action": "stash", "path": p(&d), "step": "pop", "confirm": true}));
    assert!(t.contains("pop stash@{0} done") && t.contains("backup"), "{t}");
    assert!(sh(&d, &["stash", "list"]).trim().is_empty());
    assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "a edited\n");

    // drop: the commit lives on under a backup, `undo` puts it back into the list
    sh(&d, &["stash", "push", "-q", "-m", "second"]);
    let sha = sh(&d, &["rev-parse", "stash@{0}"]).trim().to_string();
    assert!(bad("change", json!({"action": "stash", "path": p(&d), "step": "drop", "id": 5})).contains("no stash@{5}"));
    let t = good("change", json!({"action": "stash", "path": p(&d), "step": "drop", "confirm": true}));
    assert!(t.contains("drop stash@{0} done") && t.contains("undo"), "{t}");
    assert!(sh(&d, &["stash", "list"]).trim().is_empty());
    assert!(backups(&d).iter().any(|r| r.starts_with(&sha) && r.ends_with("-stash-drop")), "{:?}", backups(&d));
    good("change", json!({"action": "undo", "path": p(&d), "id": "last", "confirm": true}));
    assert_eq!(sh(&d, &["rev-parse", "stash@{0}"]).trim(), sha);
}

#[test]
fn cherry_pick_and_revert_show_the_diffstat_back_up_and_stop_on_conflicts() {
    let _g = guard();
    let d = repo("pick");
    commit(&d, "a.txt", "a\n", "base");
    sh(&d, &["checkout", "-q", "-b", "other"]);
    commit(&d, "n1.txt", "n1\n", "add n1");
    commit(&d, "a.txt", "a other\n", "edit a on other");
    sh(&d, &["checkout", "-q", "main"]);
    let n1 = sh(&d, &["rev-parse", "other~1"]).trim().to_string();
    let edit = sh(&d, &["rev-parse", "other"]).trim().to_string();
    let old = head(&d);

    let t = good("change", json!({"action": "cherry-pick", "path": p(&d), "ref": &n1[..8]}));
    assert!(t.starts_with("DRY RUN") && t.contains("add n1") && t.contains("n1.txt") && t.contains("1 file changed"), "{t}");
    assert_eq!(head(&d), old);
    assert!(backups(&d).is_empty());
    let t = good("change", json!({"action": "cherry-pick", "path": p(&d), "ref": &n1[..8], "confirm": true}));
    assert!(t.contains("cherry-pick of") && t.contains("done") && t.contains("backup"), "{t}");
    assert_eq!(subjects(&d, "HEAD~1..HEAD"), ["add n1"]);
    assert!(bad("change", json!({"action": "cherry-pick", "path": p(&d), "ref": &n1[..8]})).contains("already in"));
    assert!(backups(&d).iter().any(|r| r.starts_with(&old) && r.ends_with("-cherry-pick")));
    assert!(bad("change", json!({"action": "cherry-pick", "path": p(&d)})).contains("`ref`"));

    // revert the pick: a new commit that undoes it
    let t = good("change", json!({"action": "revert", "path": p(&d), "ref": "HEAD"}));
    assert!(t.starts_with("DRY RUN") && t.contains("undoes it") && t.contains("n1.txt"), "{t}");
    good("change", json!({"action": "revert", "path": p(&d), "ref": "HEAD", "confirm": true}));
    assert!(subjects(&d, "HEAD~1..HEAD")[0].starts_with("Revert \"add n1\""));
    assert!(!d.join("n1.txt").exists());

    // a conflict: main edits a differently, then the pick of "edit a on other" stops
    commit(&d, "a.txt", "a main\n", "edit a on main");
    let before = head(&d);
    let t = good("change", json!({"action": "cherry-pick", "path": p(&d), "ref": &edit, "confirm": true}));
    assert!(t.contains("STOPPED: cherry-pick of") && t.contains("a.txt:") && t.contains("step=abort"), "{t}");
    assert!(good("repo", json!({"action": "status", "path": p(&d)})).contains("in progress: cherry-pick"));
    assert!(bad("change", json!({"action": "revert", "path": p(&d), "ref": "HEAD"})).contains("a cherry-pick is in progress"));
    good("change", json!({"action": "resolve", "path": p(&d), "file": "a.txt", "take": "theirs", "confirm": true}));
    let t = good("change", json!({"action": "cherry-pick", "path": p(&d), "step": "continue", "confirm": true}));
    assert!(t.contains("done"), "{t}");
    assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "a other\n");
    // the same again, aborted
    sh(&d, &["reset", "-q", "--hard", &before]);
    good("change", json!({"action": "cherry-pick", "path": p(&d), "ref": &edit, "confirm": true}));
    let t = good("change", json!({"action": "cherry-pick", "path": p(&d), "step": "abort", "confirm": true}));
    assert!(t.contains("aborted"), "{t}");
    assert_eq!(head(&d), before);

    // a merge commit is refused
    sh(&d, &["checkout", "-q", "-b", "m"]);
    commit(&d, "m.txt", "m\n", "m1");
    sh(&d, &["checkout", "-q", "main"]);
    commit(&d, "z.txt", "z\n", "z1");
    sh(&d, &["merge", "-q", "--no-ff", "-m", "merge m", "m"]);
    assert!(bad("change", json!({"action": "revert", "path": p(&d), "ref": "HEAD"})).contains("merge commit"));
}

// ---------------------------------------------------------------------------------------------------------------
// 7. the remaining views as JSON

#[test]
fn diff_show_tags_remotes_history_who_and_summary_have_a_json_form() {
    let _g = guard();
    let d = repo("json-views");
    commit(&d, "a.txt", "one\n", "first");
    commit(&d, "b.txt", "bee\n", "second");
    sh(&d, &["tag", "-a", "v1", "-m", "release one"]);
    sh(&d, &["remote", "add", "origin", "https://github.com/o/r.git"]);
    std::fs::write(d.join("a.txt"), "one\ntwo\n").unwrap();
    let j = |tool: &str, mut v: Value| {
        v["path"] = json!(p(&d));
        v["as"] = json!("json");
        serde_json::from_str::<Value>(&good(tool, v)).unwrap_or_else(|e| panic!("not json: {e}"))
    };
    let x = j("repo", json!({"action": "diff"}));
    assert_eq!((x["view"].as_str(), x["files_total"].as_u64(), x["added"].as_u64(), x["removed"].as_u64()), (Some("diff"), Some(1), Some(1), Some(0)));
    assert_eq!(x["files"][0]["path"], "a.txt");
    let x = j("repo", json!({"action": "diff", "file": "a.txt"}));
    assert!(x["patch"].as_str().unwrap().contains("+two") && x["empty"] == false);
    let x = j("repo", json!({"action": "show", "ref": "HEAD"}));
    assert_eq!(x["view"], "show");
    assert_eq!(x["message"], "second");
    assert_eq!(x["files"][0]["path"], "b.txt");
    assert_eq!(x["sha"].as_str().unwrap().len(), 40);
    let x = j("repo", json!({"action": "show", "ref": "HEAD", "file": "b.txt"}));
    assert!(x["patch"].as_str().unwrap().contains("+bee"));
    let x = j("repo", json!({"action": "tags"}));
    assert_eq!(x["tags"][0]["name"], "v1");
    assert!(x["tags"][0]["sha"].is_string() && x["tags"][0]["date"].is_string());
    let x = j("repo", json!({"action": "remotes"}));
    assert_eq!((x["remotes"][0]["name"].as_str(), x["remotes"][0]["host"].as_str(), x["remotes"][0]["path"].as_str(), x["remotes"][0]["provider"].as_str()), (Some("origin"), Some("github.com"), Some("o/r"), Some("github")));
    let x = j("blame", json!({"action": "history", "file": "a.txt"}));
    assert_eq!(x["commits"][0]["subject"], "first");
    assert_eq!(x["commits"][0]["sha"].as_str().unwrap().len(), 40);
    let x = j("blame", json!({"action": "who"}));
    assert_eq!((x["commits"].as_u64(), x["authors"][0]["author"].as_str()), (Some(2), Some("Test User")));
    let x = j("blame", json!({"action": "summary", "file": "a.txt"}));
    assert_eq!((x["view"].as_str(), x["commits"].as_u64(), x["authors_total"].as_u64()), (Some("summary"), Some(1), Some(1)));
    assert_eq!(x["owns"]["lines"], 2, "the uncommitted line counts");
    assert_eq!(x["last"]["subject"], "first");
    // text forms are unchanged
    assert!(good("repo", json!({"action": "diff", "path": p(&d)})).starts_with("1 files, +1 -0"));
}
