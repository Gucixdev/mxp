//! The local views (graph, branches with ahead/behind, stash, compare, conflicts, line age, symbol owners, JSON) and the
//! hunk and commit writes (stage and unstage one hunk, amend, fixup), against throwaway repositories. No network.

use std::path::Path;

use serde_json::{Value, json};

use crate::git::testutil::{commit, repo, sh};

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

fn js(tool: &str, v: Value) -> Value {
    let mut v = v;
    v["as"] = json!("json");
    serde_json::from_str(&good(tool, v)).unwrap_or_else(|e| panic!("not json: {e}"))
}

fn p(d: &Path) -> &str {
    d.to_str().unwrap()
}

/// A string shaped like a GitHub token, built at run time so no source line looks like a real one.
fn tok() -> String {
    ["gh", "p_", "abcdefghijklmnopqrstuvwxyz0123456789"].concat()
}

/// main has a.txt (a1..a9); a branch `feat` is 2 commits ahead of the fork point and main is 1 commit ahead of it.
fn forked(tag: &str) -> std::path::PathBuf {
    let d = repo(tag);
    commit(&d, "a.txt", "a1\na2\na3\na4\na5\na6\na7\na8\na9\n", "base");
    sh(&d, &["checkout", "-q", "-b", "feat"]);
    commit(&d, "f1.txt", "f1\n", "feat one");
    commit(&d, "f2.txt", "f2\n", "feat two");
    sh(&d, &["checkout", "-q", "main"]);
    commit(&d, "m1.txt", "m1\n", "main one");
    d
}

#[test]
fn blame_lines_say_how_old_each_change_is_and_as_json_per_line() {
    let d = repo("age");
    commit(&d, "a.txt", "one\ntwo\n", "first");
    let t = good("blame", json!({"action": "lines", "path": p(&d), "file": "a.txt"}));
    assert!(t.contains("Test User") && t.contains("(today)") && t.contains("  first"), "{t}");
    let j = js("blame", json!({"action": "lines", "path": p(&d), "file": "a.txt"}));
    assert_eq!(j["view"], "blame");
    assert_eq!(j["lines"][1]["line"], 2);
    assert_eq!(j["lines"][1]["author"], "Test User");
    assert_eq!(j["lines"][1]["age"], "today");
    assert_eq!(j["lines"][1]["summary"], "first");
    assert_eq!(j["lines"][1]["text"], "two");
}

#[test]
fn who_touched_a_range_counts_lines_and_names_the_last_commit() {
    let d = repo("who");
    commit(&d, "a.txt", "one\ntwo\nthree\n", "first");
    std::fs::write(d.join("a.txt"), "one\nTWO\nthree\n").unwrap();
    sh(&d, &["commit", "-q", "-a", "-m", "change two", "--author=Other Dev <o@example.com>"]);
    let t = good("blame", json!({"action": "who", "path": p(&d), "file": "a.txt", "lines": "2,3"}));
    assert!(t.contains("lines 2,3: 2 lines, 2 authors") && t.contains("Other Dev 1") && t.contains("Test User 1"), "{t}");
    assert!(t.contains("last change") && t.contains("change two"), "{t}");
    let j = js("blame", json!({"action": "who", "path": p(&d), "file": "a.txt", "lines": "2,3"}));
    assert_eq!(j["authors"].as_array().unwrap().len(), 2);
    assert_eq!(j["last"]["summary"], "change two");
}

#[test]
fn graph_branches_compare_and_stash_views() {
    let d = forked("views");
    let t = good("repo", json!({"action": "graph", "path": p(&d), "n": 10}));
    assert!(t.contains("* ") && t.contains("main one") && t.contains("feat two") && t.contains("(HEAD -> main)"), "{t}");
    let capped = good("repo", json!({"action": "graph", "path": p(&d), "n": 2}));
    assert_eq!(capped.lines().filter(|l| l.contains('*')).count(), 2, "{capped}");

    let t = good("repo", json!({"action": "branches", "path": p(&d)}));
    assert!(t.contains("feat") && t.contains("ahead 2 behind 1 vs main"), "{t}");
    let j = js("repo", json!({"action": "branches", "path": p(&d)}));
    let feat = j["branches"].as_array().unwrap().iter().find(|b| b["name"] == "feat").unwrap().clone();
    assert_eq!((feat["ahead"].as_u64(), feat["behind"].as_u64(), feat["base"].as_str()), (Some(2), Some(1), Some("main")), "{feat}");
    assert_eq!(feat["subject"], "feat two");

    let t = good("repo", json!({"action": "compare", "path": p(&d), "ref": "main..feat"}));
    assert!(t.contains("feat two") && t.contains("f1.txt") && t.contains("2 commits") && !t.contains("m1.txt"), "{t}");
    let j = js("repo", json!({"action": "compare", "path": p(&d), "ref": "main...feat"}));
    assert_eq!((j["ahead"].as_u64(), j["behind"].as_u64()), (Some(2), Some(1)), "{j}");

    std::fs::write(d.join("a.txt"), "changed\n").unwrap();
    sh(&d, &["stash", "push", "-q", "-m", "wip a"]);
    let t = good("repo", json!({"action": "stash", "path": p(&d)}));
    assert!(t.contains("1 stashes") && t.contains("wip a"), "{t}");
    let t = good("repo", json!({"action": "stash", "path": p(&d), "id": "0"}));
    assert!(t.contains("stash@{0}") && t.contains("a.txt") && t.contains("wip a"), "{t}");
    assert!(bad("repo", json!({"action": "stash", "path": p(&d), "id": "7"})).contains("stash"));
}

#[test]
fn conflicts_list_the_files_and_the_marker_lines() {
    let d = repo("conf");
    commit(&d, "c.txt", "x\nbase\ny\n", "base");
    sh(&d, &["checkout", "-q", "-b", "other"]);
    commit(&d, "c.txt", "x\nother\ny\n", "other");
    sh(&d, &["checkout", "-q", "main"]);
    commit(&d, "c.txt", "x\nmine\ny\n", "mine");
    let m = std::process::Command::new("git").arg("-C").arg(&d).args(["merge", "other"]).output().unwrap();
    assert!(!m.status.success());
    let t = good("repo", json!({"action": "conflicts", "path": p(&d)}));
    assert!(t.contains("1 conflicted file") && t.contains("c.txt:2 <<<<<<< HEAD") && t.contains("c.txt:4 =======") && t.contains("c.txt:6 >>>>>>> other"), "{t}");
    let j = js("repo", json!({"action": "conflicts", "path": p(&d)}));
    assert_eq!(j["files"][0]["file"], "c.txt");
    assert_eq!(j["files"][0]["markers"][0]["line"], 2);
}

#[test]
fn json_for_status_log_and_stash() {
    let d = forked("json");
    std::fs::write(d.join("new.txt"), "n\n").unwrap();
    std::fs::write(d.join("a.txt"), "changed\n").unwrap();
    let j = js("repo", json!({"action": "status", "path": p(&d)}));
    assert_eq!(j["view"], "status");
    assert_eq!(j["head"], "main");
    assert_eq!(j["untracked"], json!(["new.txt"]));
    assert_eq!(j["changed"][0], "M a.txt");
    let j = js("repo", json!({"action": "log", "path": p(&d), "n": 2}));
    assert_eq!(j["commits"][0]["subject"], "main one");
    assert_eq!(j["commits"].as_array().unwrap().len(), 2);
    assert_eq!(j["commits"][0]["author"], "Test User");
    sh(&d, &["stash", "push", "-q", "-m", "s1"]);
    let j = js("repo", json!({"action": "stash", "path": p(&d)}));
    assert_eq!(j["stashes"][0]["name"], "stash@{0}");
    assert!(j["stashes"][0]["subject"].as_str().unwrap().contains("s1"));
}

/// a.txt has nine lines; lines 1 and 9 are changed, so git makes two hunks.
fn two_hunks(tag: &str) -> std::path::PathBuf {
    let d = repo(tag);
    commit(&d, "a.txt", "a1\na2\na3\na4\na5\na6\na7\na8\na9\n", "base");
    std::fs::write(d.join("a.txt"), "A1\na2\na3\na4\na5\na6\na7\na8\nA9\n").unwrap();
    d
}

fn cached(d: &Path) -> String {
    sh(d, &["diff", "--cached", "--no-color"])
}

#[test]
fn hunks_get_stable_ids_and_stage_or_unstage_one_at_a_time() {
    let d = two_hunks("hunk");
    let t = good("repo", json!({"action": "hunks", "path": p(&d)}));
    assert!(t.contains("2 hunks unstaged") && t.contains("a.txt@") && t.contains("-a1 +A1") && t.contains("-a9 +A9"), "{t}");
    let j = js("repo", json!({"action": "hunks", "path": p(&d)}));
    let hs = j["hunks"].as_array().unwrap().clone();
    assert_eq!(hs.len(), 2);
    let (first, second) = (hs[0]["id"].as_str().unwrap().to_string(), hs[1]["id"].as_str().unwrap().to_string());
    assert!(first.starts_with("a.txt@") && first != second);
    assert_eq!(hs[0]["file"], "a.txt");
    assert_eq!((hs[0]["added"].as_u64(), hs[0]["removed"].as_u64()), (Some(1), Some(1)));

    // a dry run changes nothing
    let t = good("change", json!({"action": "stage", "path": p(&d), "id": first}));
    assert!(t.starts_with("DRY RUN, nothing was changed.") && t.contains("stage hunk") && t.contains("-a1 +A1"), "{t}");
    assert_eq!(cached(&d), "");

    let t = good("change", json!({"action": "stage", "path": p(&d), "id": first, "confirm": true}));
    assert!(t.contains("staged hunk a.txt@"), "{t}");
    let c = cached(&d);
    assert!(c.contains("+A1") && !c.contains("+A9"), "{c}");
    // ids do not move when another hunk is staged: the second is still listed under the same id
    let j = js("repo", json!({"action": "hunks", "path": p(&d)}));
    assert_eq!(j["hunks"][0]["id"], second.as_str());
    let j = js("repo", json!({"action": "hunks", "path": p(&d), "ref": "staged"}));
    assert_eq!(j["hunks"][0]["id"], first.as_str());
    assert_eq!(j["staged"], true);

    let t = good("change", json!({"action": "unstage", "path": p(&d), "id": first, "confirm": true}));
    assert!(t.contains("unstaged hunk"), "{t}");
    assert_eq!(cached(&d), "");
    // the working tree is untouched by both
    assert_eq!(std::fs::read_to_string(d.join("a.txt")).unwrap(), "A1\na2\na3\na4\na5\na6\na7\na8\nA9\n");

    assert!(bad("change", json!({"action": "stage", "path": p(&d), "id": "a.txt@00000000", "confirm": true})).contains("no hunk"));
    assert!(bad("change", json!({"action": "stage", "path": p(&d)})).contains("`id`"));
}

#[test]
fn a_hunk_with_a_secret_is_not_staged_without_the_named_override() {
    let d = repo("hunksec");
    commit(&d, "a.txt", "x\n", "base");
    std::fs::write(d.join("a.txt"), format!("x\ntoken = {}\n", tok())).unwrap();
    let j = js("repo", json!({"action": "hunks", "path": p(&d)}));
    let id = j["hunks"][0]["id"].as_str().unwrap().to_string();
    let e = bad("change", json!({"action": "stage", "path": p(&d), "id": id, "confirm": true}));
    assert!(e.contains("refusing to stage") && e.contains("a.txt:2"), "{e}");
    assert_eq!(cached(&d), "");
    let t = good("change", json!({"action": "stage", "path": p(&d), "id": id, "confirm": true, "accept": ["a.txt:2"], "reason": "test fixture, not a real token"}));
    assert!(t.contains("staged hunk") && t.contains("override: accepted 1"), "{t}");
}

#[test]
fn amend_only_an_unpushed_commit_and_fixup_targets_a_commit() {
    let d = repo("amend");
    commit(&d, "a.txt", "one\n", "first");
    commit(&d, "b.txt", "b\n", "second");
    let before = sh(&d, &["rev-parse", "HEAD"]);
    // plan only
    let t = good("change", json!({"action": "amend", "path": p(&d), "msg": "second, reworded"}));
    assert!(t.starts_with("DRY RUN") && t.contains("amend") && t.contains("not on any remote"), "{t}");
    assert_eq!(sh(&d, &["rev-parse", "HEAD"]), before);
    let t = good("change", json!({"action": "amend", "path": p(&d), "msg": "second, reworded", "confirm": true}));
    assert!(t.contains("amended") && t.contains("second, reworded"), "{t}");
    assert_ne!(sh(&d, &["rev-parse", "HEAD"]), before);
    assert_eq!(sh(&d, &["log", "--format=%s"]).lines().collect::<Vec<_>>(), ["second, reworded", "first"]);
    assert_eq!(sh(&d, &["rev-list", "--count", "HEAD"]).trim(), "2");

    // staged changes join the amended commit
    std::fs::write(d.join("b.txt"), "b2\n").unwrap();
    sh(&d, &["add", "b.txt"]);
    good("change", json!({"action": "amend", "path": p(&d), "confirm": true}));
    assert_eq!(sh(&d, &["show", "HEAD:b.txt"]), "b2\n");
    assert_eq!(sh(&d, &["log", "-1", "--format=%s"]).trim(), "second, reworded", "no msg keeps the message");

    // fixup: a commit marked for `git rebase --autosquash`, history is not rewritten
    let first = sh(&d, &["rev-list", "--max-parents=0", "HEAD"]);
    std::fs::write(d.join("a.txt"), "one fixed\n").unwrap();
    sh(&d, &["add", "a.txt"]);
    let t = good("change", json!({"action": "fixup", "path": p(&d), "id": first.trim(), "confirm": true}));
    assert!(t.contains("fixup of") && t.contains("first"), "{t}");
    assert_eq!(sh(&d, &["log", "-1", "--format=%s"]).trim(), "fixup! first");
    assert_eq!(sh(&d, &["rev-list", "--count", "HEAD"]).trim(), "3");
    assert!(bad("change", json!({"action": "fixup", "path": p(&d), "id": "nonexistent"})).contains("commit"));

    // once the commit is on a remote it cannot be amended
    let bare = d.with_extension("bare");
    sh(&d, &["init", "-q", "--bare", p(&bare)]);
    sh(&d, &["remote", "add", "origin", p(&bare)]);
    sh(&d, &["push", "-q", "origin", "main"]);
    let e = bad("change", json!({"action": "amend", "path": p(&d), "msg": "again"}));
    assert!(e.contains("already on a remote") && e.contains("origin"), "{e}");
}

#[test]
fn amend_refuses_a_secret_in_the_message_or_the_staged_change() {
    let d = repo("amendsec");
    commit(&d, "a.txt", "one\n", "first");
    let e = bad("change", json!({"action": "amend", "path": p(&d), "msg": format!("key {}", tok()), "confirm": true}));
    assert!(e.to_lowercase().contains("token") || e.contains("secret"), "{e}");
    std::fs::write(d.join("a.txt"), format!("tok {}\n", tok())).unwrap();
    sh(&d, &["add", "a.txt"]);
    let e = bad("change", json!({"action": "amend", "path": p(&d), "confirm": true}));
    assert!(e.contains("refusing") && e.contains("a.txt:1"), "{e}");
}
