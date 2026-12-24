//! Phase P3 against throwaway repositories: the audit view, `scan` and the sandboxed `run`. No network, no real remote.
//! Every test holds `ENV_LOCK` so the audit log goes to a temp folder. Secret-shaped strings are built at run time.

use std::path::{Path, PathBuf};
use std::sync::MutexGuard;

use serde_json::{Value, json};

use crate::git::testutil::{commit, repo, sh};

fn guard() -> MutexGuard<'static, ()> {
    let g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        std::env::set_var("MXP_FORGE_DIR", std::env::temp_dir().join(format!("forge-p3-state-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0))));
        std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
        std::env::set_var("GIT_CONFIG_SYSTEM", "/dev/null");
        std::env::remove_var("MXP_BWRAP");
    }
    g
}

/// Puts an environment variable back when the test ends, also when it fails.
struct Env(&'static str, Option<std::ffi::OsString>);

impl Env {
    fn set(k: &'static str, v: &str) -> Env {
        let old = std::env::var_os(k);
        unsafe { std::env::set_var(k, v) };
        Env(k, old)
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        unsafe {
            match &self.1 {
                Some(v) => std::env::set_var(self.0, v),
                None => std::env::remove_var(self.0),
            }
        }
    }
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
    let t = good(tool, v);
    assert!(t.len() < 4000, "a JSON answer must stay under the 4000 byte cut: {} bytes", t.len());
    serde_json::from_str(&t).unwrap_or_else(|e| panic!("not json ({e}): {t}"))
}

fn p(d: &Path) -> &str {
    d.to_str().unwrap()
}

fn token() -> String {
    format!("{}{}", "ghp_", "Qw3rTy9uIo".repeat(4))
}

fn aws() -> String {
    format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP")
}

fn password() -> String {
    format!("{}{}", "Zq9xKm", "2LpQ7")
}

fn audit_file() -> PathBuf {
    Path::new(&std::env::var("MXP_FORGE_DIR").unwrap()).join("audit.jsonl")
}

fn append_audit(line: &str) {
    use std::io::Write;
    let f = audit_file();
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    let mut h = std::fs::OpenOptions::new().append(true).create(true).open(f).unwrap();
    writeln!(h, "{line}").unwrap();
}

// ---------------------------------------------------------------------------------------------------------------
// 1. the audit view

#[test]
fn audit_lists_newest_first_pages_and_never_prints_a_secret_shaped_value() {
    let _g = guard();
    let (tok, key) = (token(), aws());
    // an empty state folder
    assert_eq!(good("repo", json!({"action": "audit"})), "no audit lines yet");
    assert_eq!(js("repo", json!({"action": "audit"}))["entries"], json!([]));

    let d = repo("audit");
    commit(&d, "base.txt", "x\n", "base");
    std::fs::write(d.join("a.txt"), "one\n").unwrap();
    std::fs::write(d.join("b.txt"), format!("key = {tok}\n")).unwrap();
    // 1: a dry run, 2: refused (a secret in b.txt), 3: reviewed and accepted, with a reason that itself holds a token
    good("change", json!({"action": "commit", "msg": "add a", "files": ["a.txt"], "path": p(&d)}));
    bad("change", json!({"action": "commit", "msg": "add b", "files": ["b.txt"], "path": p(&d)}));
    good("change", json!({"action": "commit", "msg": "add b", "files": ["b.txt"], "path": p(&d), "accept": ["b.txt:1"], "reason": format!("reviewed fixture {tok}")}));
    // written by an older build, unmasked; and a line that is not JSON
    append_audit(&json!({"ts": 1_798_000_000, "server": "gitforge", "action": "push", "repo": "/other/repo", "dry_run": true, "branch": "main", "remote": "origin", "blocked": true, "reason": tok}).to_string());
    append_audit("this line is not json");
    append_audit(&json!({"ts": 1_798_000_100, "server": "gitforge", "action": "rebase", "repo": "/other/repo", "dry_run": false, "reason": format!("see {}", aws()), "accepted": ["commit:abc1234"]}).to_string());

    // masked in the file already for the lines this build wrote
    let raw = std::fs::read_to_string(audit_file()).unwrap();
    let written: Vec<&str> = raw.lines().take(3).collect();
    assert!(written.iter().all(|l| !l.contains(&tok)), "a line written by this build holds the token: {written:?}");
    assert!(raw.contains(&tok), "the test needs the old unmasked line to be there");

    let t = good("repo", json!({"action": "audit"}));
    assert!(!t.contains(&tok) && !t.contains(&key) && !t.contains("ghp_Qw3"), "{t}");
    let first = t.lines().next().unwrap();
    assert!(first.contains("rebase") && first.contains("done") && first.contains("accepted(commit:abc1234)") && first.contains("[masked: aws key id]"), "newest first: {first}");
    assert_eq!(t.lines().count(), 5, "{t}");
    assert!(t.lines().nth(1).unwrap().contains("BLOCKED") && t.lines().nth(1).unwrap().contains("remote=origin"), "{t}");

    let j = js("repo", json!({"action": "audit"}));
    assert_eq!((j["view"].as_str(), j["total"].as_u64(), j["page"].as_u64(), j["next_page"].clone()), (Some("audit"), Some(5), Some(1), Value::Null));
    let e = j["entries"].as_array().unwrap();
    assert_eq!(e.iter().map(|x| x["action"].as_str().unwrap()).collect::<Vec<_>>(), ["rebase", "push", "commit", "commit", "commit"]);
    for k in ["ts", "time", "action", "repo", "dry_run", "blocked", "blocked_ids", "branch", "reason", "accepted", "detail"] {
        assert!(e[0].get(k).is_some(), "row field {k}");
    }
    assert!(e[0]["time"].as_str().unwrap().starts_with("2026-12-"), "{}", e[0]["time"]);
    let refused = e.iter().find(|x| x["blocked_ids"] == json!(["b.txt:1"])).expect("the refused commit");
    assert_eq!((refused["blocked"].clone(), refused["branch"].as_str()), (json!(true), Some("main")));
    let accepted = e.iter().find(|x| x["accepted"] == json!(["b.txt:1"])).expect("the accepted commit");
    assert_eq!(accepted["dry_run"], json!(true));
    assert!(accepted["reason"].as_str().unwrap().starts_with("reviewed fixture"), "{}", accepted["reason"]);
    assert!(!j.to_string().contains(&tok) && !j.to_string().contains(&key));
    assert_eq!(e[1]["blocked"], json!(true), "a boolean `blocked` from a push stays a boolean");

    // limit and page
    let t = good("repo", json!({"action": "audit", "limit": 2}));
    assert!(t.ends_with("[cut: 2 of 5 shown, newest first; page=2 for older ones]"), "{t}");
    let t3 = good("repo", json!({"action": "audit", "limit": 2, "page": 3}));
    assert_eq!(t3.lines().count(), 1, "{t3}");
    let j2 = js("repo", json!({"action": "audit", "limit": 2, "page": 2}));
    assert_eq!((j2["entries"].as_array().unwrap().len(), j2["next_page"].as_u64()), (2, Some(3)));
    assert!(good("repo", json!({"action": "audit", "limit": 2, "page": 9})).starts_with("no audit lines on page 9: there are 5"));
    // `n` still works as the count, `limit` wins
    assert_eq!(js("repo", json!({"action": "audit", "n": 1}))["entries"].as_array().unwrap().len(), 1);

    // `path` keeps one repository; a folder that is not a repository is not an error
    let only = js("repo", json!({"action": "audit", "path": p(&d)}));
    assert_eq!(only["total"], json!(3));
    assert!(only["entries"].as_array().unwrap().iter().all(|x| x["action"] == "commit"));
    assert_eq!(good("repo", json!({"action": "audit", "path": "/definitely/not/here"})), "no audit lines for this repository");
}

#[test]
fn a_json_audit_answer_always_fits_the_answer_limit() {
    let _g = guard();
    for i in 0..80 {
        append_audit(&json!({"ts": 1_798_000_000 + i, "server": "gitforge", "action": "commit", "repo": format!("/some/long/folder/name/number/{i}/for/a/repository"), "dry_run": false, "branch": "feature/a-rather-long-branch-name", "reason": "a reason that is long enough to fill a good part of the row ".repeat(3), "accept": ["x.rs:1", "y.rs:2"], "accepted": ["x.rs:1", "y.rs:2", "z.rs:3"], "blocked": ["a.rs:1", "b.rs:2", "c.rs:3", "d.rs:4", "e.rs:5", "f.rs:6", "g.rs:7"]}).to_string());
    }
    let j = js("repo", json!({"action": "audit", "limit": 200}));
    let shown = j["entries"].as_array().unwrap().len();
    assert!(shown >= 5 && shown < 80, "{shown}");
    assert_eq!(j["omitted"].as_u64().unwrap() as usize, 80 - shown);
    assert!(j["hint"].as_str().unwrap().contains("smaller limit"));
    assert_eq!(j["total"], json!(80));
    // text mode is short lines
    let t = good("repo", json!({"action": "audit", "limit": 10}));
    assert!(t.len() < 4000 && t.lines().count() == 11, "{} {}", t.len(), t.lines().count());
}

// ---------------------------------------------------------------------------------------------------------------
// 2. scan

/// A repository with one pushed commit (a bad e-mail, which must not be reported) and one that is not pushed.
fn scan_repo(login: &str) -> (PathBuf, String) {
    let d = repo("scan");
    let bare = std::env::temp_dir().join(format!("forge-p3-bare-{}-{}.git", std::process::id(), crate::text::now() % 100000));
    sh(&d, &["init", "-q", "--bare", p(&bare)]);
    sh(&d, &["config", "user.email", "pushed@old-corp.example.com"]);
    commit(&d, "README.md", "hello\n", "init");
    sh(&d, &["remote", "add", "origin", p(&bare)]);
    sh(&d, &["push", "-q", "-u", "origin", "main"]);
    // not pushed
    sh(&d, &["config", "user.email", "dev@corp.example.com"]);
    let (tok, pw) = (token(), password());
    let home = format!("/{}/{}/code", "home", "carolx");
    let src = [
        "fn main() {}".to_string(),
        "// This is a robust way to do it".to_string(),
        format!("let t = \"{tok}\";"),
        format!("let password = \"{pw}\";"),
        format!("// see {home}/x"),
        format!("// owner {login} wrote this"),
        "// contact dev@corp.example.com".to_string(),
        format!("let reviewed = \"{tok}\"; // publish-check: ok"),
        ["let url = \"https://bob:", "hunter22", "@git.internalhost.dev/r\";"].concat(),
        "let safe = \"https://bob:hunter22@example.com/r\";".to_string(),
        "let from_env = password = \"$SOME_ENV_VALUE\";".to_string(),
    ];
    commit(&d, "src/a.rs", &(src.join("\n") + "\n"), &format!("add a; thanks {login}"));
    commit(&d, "src/old.rs", &format!("let k = \"{tok}\";\n"), "add old");
    commit(&d, "src/old.rs", "let k = 1;\n", "drop the key again");
    std::fs::write(d.join(".gitignore"), "ignored.txt\n").unwrap();
    std::fs::write(d.join("ignored.txt"), format!("{tok}\n")).unwrap();
    std::fs::write(d.join(".env"), "A=1\n").unwrap();
    std::fs::write(d.join("new.txt"), format!("untracked but not ignored {}\n", aws())).unwrap();
    std::fs::write(d.join("blob.bin"), [0u8, 1, 2, b'g', b'h', b'p', b'_']).unwrap();
    let added = sh(&d, &["rev-parse", "--short=7", "HEAD~1"]).trim().to_string();
    (d, added)
}

#[test]
fn scan_finds_what_publish_check_finds_without_the_script_and_masks_every_value() {
    let _g = guard();
    let login = "zqlogin77";
    let _u = Env::set("USER", login);
    let _m = Env::set("MXP_PUBCHECK", "/definitely/not/here/publish-check");
    assert!(crate::gate::find_checker().is_err(), "the external script must be unavailable for this test");
    let (d, first_unpushed) = scan_repo(login);
    let (tok, pw, key) = (token(), password(), aws());

    let t = good("repo", json!({"action": "scan", "path": p(&d), "limit": 100}));
    for secret in [tok.as_str(), pw.as_str(), key.as_str(), "carolx", "hunter22", login, "dev@corp", "pushed@old"] {
        assert!(!t.contains(secret), "the report prints {secret:?}:\n{t}");
    }
    let has = |kind: &str, id: &str| t.lines().any(|l| l.starts_with(kind) && l[kind.len()..].trim_start().starts_with(id));
    assert!(t.starts_with("14 finding(s)") || t.contains("finding(s)"), "{t}");
    assert!(has("secret", "src/a.rs:3 contains a github token"), "{t}");
    assert!(has("secret", "src/a.rs:4 assigns a literal value to password"), "{t}");
    assert!(has("secret", "src/a.rs:9 has a password in a URL"), "{t}");
    assert!(!t.contains("src/a.rs:8") && !t.contains("src/a.rs:10") && !t.contains("src/a.rs:11"), "marker line, reserved host and `$VAR` are not findings:\n{t}");
    assert!(has("secret", "new.txt:1 contains a aws key id"), "{t}");
    assert!(has("name", ".env name looks like a key or credential file"), "{t}");
    assert!(has("path", "src/a.rs:5 personal path with the name c***"), "{t}");
    assert!(has("identity", "src/a.rs:6 holds the login name of this machine"), "{t}");
    assert!(has("identity", "src/a.rs:7 holds this repository's commit e-mail"), "{t}");
    assert!(has("filler", "src/a.rs:2 comment with the mark of generated text (robust)"), "{t}");
    // the unpushed commits: e-mail (masked), login name in a message, a secret an earlier commit added and a later one took out
    assert!(t.lines().filter(|l| l.starts_with("commit") && l.contains("author and committer e-mail d***@corp.example.com is not a noreply address")).count() == 3, "{t}");
    assert!(t.lines().any(|l| l.starts_with("commit") && l.contains("holds the login name of this machine") && l.contains("commit:")), "{t}");
    assert!(has("secret", &format!("commit:{first_unpushed}:src/old.rs:1 added a line with a github token")), "{t}");
    assert!(!t.contains("src/old.rs:1 contains"), "the removed line is not in the tree: {t}");
    // not read: ignored, binary
    assert!(!t.contains("ignored.txt") && !t.contains("blob.bin"), "{t}");
    // the pushed commit is out of range
    assert!(t.contains("3 unpushed commits (@{u}..HEAD)"), "{t}");
    assert!(!t.contains("old-corp"), "{t}");
    assert!(t.contains("accept=[\"<id>\"]"), "{t}");

    // the ids are the ones `change push` accepts
    let j = js("repo", json!({"action": "scan", "path": p(&d), "limit": 3}));
    assert_eq!((j["view"].as_str(), j["clean"].clone(), j["commits"].as_u64(), j["range"].as_str()), (Some("scan"), json!(false), Some(3), Some("@{u}..HEAD")));
    assert_eq!(j["findings"].as_array().unwrap().len(), 3);
    assert_eq!((j["page"].as_u64(), j["next_page"].as_u64()), (Some(1), Some(2)));
    assert_eq!(j["findings"][0]["kind"], "secret");
    let total = j["total"].as_u64().unwrap();
    assert!(total >= 14, "{total}");
    let last = js("repo", json!({"action": "scan", "path": p(&d), "limit": 3, "page": total.div_ceil(3)}));
    assert_eq!(last["next_page"], Value::Null);
    assert_eq!(last["findings"].as_array().unwrap().last().unwrap()["kind"], "commit");
    let all = js("repo", json!({"action": "scan", "path": p(&d), "limit": 200}));
    let ids: Vec<&str> = all["findings"].as_array().unwrap().iter().map(|f| f["id"].as_str().unwrap()).collect();
    assert!(ids.contains(&"src/a.rs:3") && ids.contains(&".env"), "{ids:?}");
    assert!(!all.to_string().contains(&tok) && !all.to_string().contains(&pw));
    let cut = good("repo", json!({"action": "scan", "path": p(&d), "limit": 4}));
    assert!(cut.contains("[cut: 4 of ") && cut.contains("page=2 for the rest]"), "{cut}");

    // the same id is accepted by name through the gate: a covered id leaves the blocking list
    let f = crate::scan::scan(&d).unwrap().findings;
    let sp = crate::gate::split(f.clone(), &["src/a.rs".to_string(), format!("commit:{first_unpushed}")]);
    assert!(sp.accepted.len() >= 6 && sp.blocking.iter().all(|x| !x.id.starts_with("src/a.rs")), "{:?}", sp.blocking.iter().map(|x| &x.id).collect::<Vec<_>>());
}

#[test]
fn a_clean_repository_scans_clean_and_an_empty_one_does_not_fail() {
    let _g = guard();
    let _u = Env::set("USER", "zqlogin77");
    let d = repo("scan-clean");
    assert!(good("repo", json!({"action": "scan", "path": p(&d)})).starts_with("clean: 0 files read"), "an empty repository");
    sh(&d, &["config", "user.email", "1234+dev@users.noreply.example.org"]);
    commit(&d, "README.md", "# Title\n\nA short text.\n", "init");
    commit(&d, "src/lib.rs", "// adds two numbers\npub fn add(a: u32, b: u32) -> u32 { a + b }\n", "feat: add");
    let t = good("repo", json!({"action": "scan", "path": p(&d)}));
    assert!(t.starts_with("clean: 2 files read, 0 not read") && t.contains("2 unpushed commits (no upstream: the newest 2000 commits)"), "{t}");
    let j = js("repo", json!({"action": "scan", "path": p(&d)}));
    assert_eq!((j["clean"].clone(), j["total"].as_u64(), j["findings"].clone()), (json!(true), Some(0), json!([])));
    assert!(bad("repo", json!({"action": "scan", "path": "/definitely/not/here"})).contains("not a folder"));
}

#[test]
fn scan_skips_lock_files_and_big_files_and_counts_them() {
    let _g = guard();
    let d = repo("scan-skip");
    sh(&d, &["config", "user.email", "1+dev@users.noreply.example.org"]);
    std::fs::write(d.join("Cargo.lock"), format!("t = \"{}\"\n", token())).unwrap();
    std::fs::write(d.join("big.txt"), "a".repeat(1_100_000)).unwrap();
    commit(&d, "ok.txt", "fine\n", "init");
    sh(&d, &["add", "."]);
    sh(&d, &["commit", "-q", "-m", "more"]);
    let t = good("repo", json!({"action": "scan", "path": p(&d)}));
    assert!(t.starts_with("clean: 1 files read, 2 not read"), "{t}");
}

// ---------------------------------------------------------------------------------------------------------------
// 3. run in a sandbox

fn bwrap_works() -> bool {
    crate::sandbox::find_bwrap().ok().is_some_and(|b| std::process::Command::new(b).args(["--ro-bind", "/", "/", "true"]).status().map(|s| s.success()).unwrap_or(false))
}

#[test]
fn the_argument_list_of_the_sandbox_has_no_network_by_default_and_a_read_only_disk() {
    let home = std::env::temp_dir().join(format!("forge-p3-home-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = p(&home).to_string();
    let a = crate::sandbox::argv(Path::new("/usr/bin/bwrap"), Path::new("/work/r"), Path::new("/work/r/sub"), Some(&home), "/usr/bin:/bin", "make test", false);
    let s = a.join(" ");
    assert_eq!(a[0], "/usr/bin/bwrap");
    assert!(s.contains("--unshare-all") && !s.contains("--share-net"), "{s}");
    assert!(s.contains("--ro-bind / /") && s.contains("--clearenv") && s.contains("--die-with-parent") && s.contains("--new-session"), "{s}");
    assert!(s.contains("--tmpfs /tmp") && s.contains(&format!("--tmpfs {home}")), "{s}");
    assert!(s.contains("--bind /work/r /work/r") && s.contains("--chdir /work/r/sub"), "{s}");
    assert!(s.contains("--setenv HOME /tmp") && s.contains("--setenv PATH /usr/bin:/bin"), "{s}");
    assert_eq!(a[a.len() - 3..], ["sh", "-c", "make test"]);
    assert_eq!(a[a.len() - 4], "--");
    // the command is one argument, never split or interpreted by this program
    let a = crate::sandbox::argv(Path::new("bwrap"), Path::new("/work/r"), Path::new("/work/r"), None, "/bin", "echo 'a b'; ls | wc -l", true);
    assert_eq!(a.last().unwrap(), "echo 'a b'; ls | wc -l");
    let s = a.join(" ");
    assert!(s.contains("--unshare-all --share-net"), "net=true comes after --unshare-all: {s}");
    // everything that touches the home folder is under the home folder
    let h = crate::sandbox::argv(Path::new("bwrap"), Path::new("/work/r"), Path::new("/work/r"), Some("/"), "/bin", "true", false).join(" ");
    assert!(!h.contains("--tmpfs /  ") && !h.contains("--tmpfs / "), "{h}");
}

#[test]
fn run_without_confirm_shows_the_argv_and_runs_nothing_and_never_runs_without_bwrap() {
    let _g = guard();
    let d = repo("run-dry");
    commit(&d, "a.txt", "x\n", "init");
    let marker = d.join("ran");
    let cmd = format!("touch {}", marker.display());

    // refusals that need no sandbox
    assert!(bad("change", json!({"action": "run", "path": p(&d)})).contains("`cmd` is required"));
    assert!(bad("change", json!({"action": "run", "path": p(&d), "cmd": "true", "timeout": 0})).contains("1 to 600"));
    assert!(bad("change", json!({"action": "run", "path": p(&d), "cmd": "true", "timeout": 601})).contains("1 to 600"));
    assert!(bad("change", json!({"action": "run", "path": p(&d), "cmd": "a\u{0}b"})).contains("no NUL"));
    assert!(bad("change", json!({"action": "run", "path": p(&d), "cmd": "x".repeat(2001)})).contains("2000 bytes"));

    // bwrap missing: an error for the dry run and for confirm=true, and the command did not start
    {
        let empty = std::env::temp_dir().join(format!("forge-p3-nopath-{}", std::process::id()));
        std::fs::create_dir_all(&empty).unwrap();
        let _p = Env::set("PATH", p(&empty));
        for confirm in [false, true] {
            let e = bad("change", json!({"action": "run", "path": p(&d), "cmd": cmd, "confirm": confirm}));
            assert!(e.contains("bwrap (bubblewrap) was not found on PATH") && e.contains("never runs a command without the sandbox"), "{e}");
        }
        let _m = Env::set("MXP_BWRAP", "/definitely/not/here/bwrap");
        assert!(bad("change", json!({"action": "run", "path": p(&d), "cmd": cmd, "confirm": true})).contains("MXP_BWRAP is /definitely/not/here/bwrap"));
    }
    assert!(!marker.exists(), "the command ran without a sandbox");

    if crate::sandbox::find_bwrap().is_err() {
        eprintln!("SKIPPED the dry run of `run`: bwrap is not installed here");
        return;
    }
    let t = good("change", json!({"action": "run", "path": p(&d), "cmd": cmd}));
    assert!(t.starts_with("DRY RUN, nothing was run.") && t.contains("no network;") && t.contains("THIS EXECUTES CODE") && t.contains("confirm=true"), "{t}");
    let argv = t.lines().find(|l| l.starts_with("argv: ")).unwrap();
    assert!(argv.contains("--unshare-all") && !argv.contains("--share-net") && argv.contains("--ro-bind / /") && argv.contains(&format!("sh -c 'touch {}'", marker.display())), "{argv}");
    assert!(good("change", json!({"action": "run", "path": p(&d), "cmd": cmd, "net": true})).contains("NETWORK ON (net=true)"));
    let j = js("change", json!({"action": "run", "path": p(&d), "cmd": cmd, "timeout": 5}));
    assert_eq!((j["dry_run"].clone(), j["net"].clone(), j["timeout"].as_u64()), (json!(true), json!(false), Some(5)));
    assert!(j["argv"].as_array().unwrap().iter().any(|x| x == "--unshare-all"));
    assert!(!marker.exists(), "a dry run started the command");
    // the dry runs are audited with the command
    let a = js("repo", json!({"action": "audit"}));
    let e = &a["entries"][0];
    assert_eq!((e["action"].as_str(), e["dry_run"].clone()), (Some("run"), json!(true)));
    assert!(e["detail"].as_str().unwrap().contains("cmd=touch "), "{e}");
}

#[test]
fn run_in_the_real_sandbox_confines_writes_the_network_the_environment_and_time() {
    let _g = guard();
    if !bwrap_works() {
        eprintln!("SKIPPED the real run: bwrap is missing or cannot create a sandbox here (nested sandbox or no user namespaces)");
        return;
    }
    let d = repo("run-real");
    commit(&d, "a.txt", "x\n", "init");
    let _v = Env::set("GF_TEST_SECRET_VAR", "should-not-leak");
    let tok = token();
    let run = |cmd: &str, extra: Value| {
        let mut v = json!({"action": "run", "path": p(&d), "cmd": cmd, "confirm": true});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        good("change", v)
    };

    // writes: the repo yes, the rest of the disk no, .git no
    let t = run("echo hi; echo made > made.txt; touch /etc/gf-x 2>/dev/null; echo etc=$?; touch .git/gf-x 2>/dev/null; echo git=$?; touch /tmp/inside; echo tmp=$?", json!({}));
    assert!(t.starts_with("run in sandbox (no network)") && t.contains("exit 0 in "), "{t}");
    assert!(t.contains("hi\n") && t.contains("tmp=0"), "{t}");
    assert!(!t.contains("etc=0") && !t.contains("git=0"), "{t}");
    assert_eq!(std::fs::read_to_string(d.join("made.txt")).unwrap(), "made\n");
    assert!(!Path::new("/etc/gf-x").exists() && !d.join(".git/gf-x").exists() && !Path::new("/tmp/inside").exists());

    // the exit code, the working folder and the answer to a secret in the output
    assert!(run("exit 3", json!({})).contains("exit 3 in "));
    assert!(run("pwd", json!({})).contains(&std::fs::canonicalize(&d).unwrap().display().to_string()));
    let t = run(&format!("echo {tok}"), json!({}));
    assert!(!t.contains(&tok) && t.contains("***"), "{t}");

    // no network: only the loopback interface exists
    let t = run("cat /proc/net/dev", json!({}));
    let ifaces: Vec<&str> = t.lines().filter(|l| l.trim().split_once(':').is_some_and(|(a, b)| !a.contains(' ') && b.trim_start().starts_with(|c: char| c.is_ascii_digit()))).collect();
    assert!(ifaces.len() == 1 && ifaces[0].trim_start().starts_with("lo:"), "more than the loopback in the sandbox: {t}");
    assert!(run("cat /proc/net/dev", json!({"net": true})).contains("NETWORK ON"));

    // a cleared environment
    let t = run("env", json!({}));
    assert!(!t.contains("GF_TEST_SECRET_VAR") && !t.contains("should-not-leak") && t.contains("HOME=/tmp"), "{t}");

    // the output: 30 lines, the first 10 and the last 20
    let t = run("seq 1 100", json!({}));
    assert!(t.contains("... 70 lines cut ...") && t.lines().any(|l| l == "1") && t.lines().any(|l| l == "100") && !t.lines().any(|l| l == "50"), "{t}");
    assert_eq!(t.lines().count(), 2 + 31, "{t}");
    let j = js("change", json!({"action": "run", "path": p(&d), "cmd": "seq 1 5", "confirm": true}));
    assert_eq!((j["exit"].as_i64(), j["timed_out"].clone(), j["lines"].as_u64(), j["started"].clone()), (Some(0), json!(false), Some(5), json!(true)));

    // the time limit
    let t0 = std::time::Instant::now();
    let t = run("sleep 30; echo late", json!({"timeout": 1}));
    assert!(t.contains("STOPPED: ran over 1 s and was killed") && !t.lines().any(|l| l == "late"), "{t}");
    assert!(t0.elapsed().as_secs() < 10, "the command was not stopped: {:?}", t0.elapsed());

    // without confirm=true the command does not run, with it the audit has the run
    let marker = d.join("nope");
    good("change", json!({"action": "run", "path": p(&d), "cmd": format!("touch {}", marker.display())}));
    assert!(!marker.exists());
    let a = js("repo", json!({"action": "audit", "limit": 40}));
    let runs: Vec<&Value> = a["entries"].as_array().unwrap().iter().filter(|e| e["action"] == "run").collect();
    assert!(runs.iter().any(|e| e["dry_run"] == json!(false)) && runs.iter().any(|e| e["dry_run"] == json!(true)));
}
