//! `bisect`: find the commit that broke something. `step=start` (`base` = a good commit, `ref` = a bad one, default
//! HEAD), `good`, `bad`, `skip`, `result`, `reset`, and `run`, which does everything in one call: start, `git bisect
//! run` with the caller's command, the first bad commit with `file:line`, and `bisect reset`, whatever happens.
//!
//! `run` EXECUTES CODE: the command (`cmd`, run by `sh -c`) is started in the repository checkout at every commit
//! the search visits, so it runs whatever those commits contain. It needs `confirm=true`; there is no dry run that
//! runs it. Each run is limited by `timeout` seconds (default 60, at most 600; a run over the limit is killed and
//! aborts the search instead of counting as bad) and what it prints is cut to the last lines. The worktree must be clean
//! and HEAD is saved as a backup first (see `undo`).

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::backup;
use crate::git;
use crate::pick::commit_of;
use crate::state;
use crate::text::{cut_chars, line, sanitize};

const STEPS: [&str; 7] = ["start", "good", "bad", "skip", "run", "result", "reset"];

fn active(dir: &Path) -> bool {
    state::git_path(dir, "BISECT_LOG").map(|p| p.exists()).unwrap_or(false)
}

fn clean(dir: &Path) -> Result<(), String> {
    let o = git::ok(dir, &["status", "--porcelain=v1", "-uno", "-z"])?;
    let n = o.split('\0').filter(|s| !s.is_empty()).count();
    if n > 0 {
        return Err(format!("{n} tracked file(s) have uncommitted changes: bisect checks out other commits. Commit or stash them first."));
    }
    Ok(())
}

fn tail(s: &str, n: usize) -> String {
    let t = sanitize(s);
    let v: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    let from = v.len().saturating_sub(n);
    v[from..].iter().map(|l| cut_chars(l, 160)).collect::<Vec<_>>().join("\n")
}

/// `file:line` of every hunk the commit adds, from a zero-context diff.
fn locations(dir: &Path, sha: &str) -> Vec<(String, u64)> {
    let d = git::ok(dir, &["diff-tree", "-p", "-U0", "--root", "-r", "--no-ext-diff", "--no-color", "--no-renames", sha]).unwrap_or_default();
    let mut file = String::new();
    let mut out = Vec::new();
    for l in d.lines() {
        if let Some(f) = l.strip_prefix("+++ b/") {
            file = f.to_string();
        } else if l.starts_with("+++ ") {
            file.clear(); // /dev/null: a deleted file has no line to point at
        } else if l.starts_with("@@ ") && !file.is_empty() {
            let plus = l.split(' ').find(|p| p.starts_with('+')).unwrap_or("+0");
            let n: u64 = plus[1..].split(',').next().and_then(|n| n.parse().ok()).unwrap_or(0);
            if n > 0 {
                out.push((file.clone(), n));
            }
        }
    }
    out
}

fn found(dir: &Path, sha: &str, jm: bool, tail_text: &str) -> Result<String, String> {
    let head = git::ok(dir, &["log", "-1", "--format=%h%x1f%as%x1f%s", sha, "--"])?;
    let f: Vec<&str> = head.trim().splitn(3, '\x1f').collect();
    let loc = locations(dir, sha);
    if jm {
        return Ok(json!({"view": "bisect", "first_bad": {"sha": sha, "short": f.first(), "date": f.get(1), "subject": f.get(2).map(|s| line(s, 160)),
            "locations": loc.iter().take(30).map(|(a, n)| json!({"file": a, "line": n})).collect::<Vec<_>>()}, "output_tail": tail_text}).to_string());
    }
    let mut o = format!("first bad commit: {} {} {}", f.first().unwrap_or(&""), f.get(1).unwrap_or(&""), line(f.get(2).unwrap_or(&""), 100));
    if loc.is_empty() {
        o.push_str("\n  no added or changed line to point at (a merge, a delete or a mode change)");
    } else {
        let shown: Vec<String> = loc.iter().take(10).map(|(a, n)| format!("{a}:{n}")).collect();
        o.push_str(&format!("\n  where it changed: {}{}", shown.join(", "), if loc.len() > 10 { format!(" and {} more", loc.len() - 10) } else { String::new() }));
    }
    Ok(o)
}

/// The first bad commit named in `git bisect log`, if the search has finished.
fn first_bad(dir: &Path) -> Option<String> {
    let log = git::ok(dir, &["bisect", "log"]).ok()?;
    // git words it "# first bad commit: [sha]" or "# first 'bad' commit: [sha]", by version
    let l = log.lines().find(|l| l.starts_with("# first ") && l.contains(" commit: ["))?;
    let sha = l.split(" commit: [").nth(1)?.split(']').next()?;
    git::ok(dir, &["rev-parse", "--verify", sha]).ok().map(|s| s.trim().to_string())
}

fn status_text(dir: &Path, jm: bool) -> Result<String, String> {
    if !active(dir) {
        return Ok(if jm { json!({"view": "bisect", "active": false, "steps": STEPS}).to_string() } else {
            "no bisect in progress\nstart: step=start base=<good commit> [ref=<bad commit, default HEAD>]\nor in one call: step=run base=<good> cmd=\"<test command>\" confirm=true (runs the command: code execution)".into()
        });
    }
    if let Some(sha) = first_bad(dir) {
        return found(dir, &sha, jm, "");
    }
    let log = git::ok(dir, &["bisect", "log"]).unwrap_or_default();
    let marks: Vec<&str> = log.lines().filter(|l| l.starts_with("git bisect ")).collect();
    let cur = git::ok(dir, &["log", "-1", "--format=%h %s"]).unwrap_or_default();
    if jm {
        return Ok(json!({"view": "bisect", "active": true, "current": line(&cur, 120), "marked": marks.len()}).to_string());
    }
    Ok(format!("bisect in progress: test {} then step=good, step=bad or step=skip\n{} command(s) recorded; step=reset ends it", line(&cur, 100), marks.len()))
}

pub fn run(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let jm = a.s("as") == Some("json");
    let Some(step) = a.s("step") else { return status_text(&dir, jm) };
    if !STEPS.contains(&step) {
        return Err(format!("`step` of bisect is one of {}, not {step:?}", STEPS.join(", ")));
    }
    match step {
        "result" => status_text(&dir, jm).and_then(|t| if active(&dir) { Ok(t) } else { Err("no bisect in progress: nothing to report".into()) }),
        "reset" => {
            if !active(&dir) {
                return Err("no bisect in progress: nothing to reset".into());
            }
            if !go {
                return Ok("DRY RUN, nothing was changed.\nbisect reset: go back to the branch you started from and forget the search\nTo do it, call again with confirm=true.".into());
            }
            git::ok(&dir, &["bisect", "reset"])?;
            Ok(format!("bisect reset; HEAD is {}", git::ok(&dir, &["log", "-1", "--format=%h %s"])?.trim()))
        }
        "start" | "run" => start_or_run(a, &dir, step == "run", go, jm),
        _ => mark(a, &dir, step, go, jm),
    }
}

fn range_info(dir: &Path, good: &str, bad: &str) -> Result<(usize, usize), String> {
    let anc = git::run(dir, &["merge-base", "--is-ancestor", good, bad])?;
    if !anc.ok {
        return Err("`base` (the good commit) must be an ancestor of `ref` (the bad one)".into());
    }
    let n: usize = git::ok(dir, &["rev-list", "--count", &format!("{good}..{bad}"), "--"])?.trim().parse().unwrap_or(0);
    if n == 0 {
        return Err("the good and the bad commit are the same: nothing to search".into());
    }
    Ok((n, (usize::BITS - n.leading_zeros()) as usize))
}

fn start_or_run(a: &crate::Args, dir: &Path, running: bool, go: bool, jm: bool) -> Result<String, String> {
    state::require_idle(dir).or_else(|e| if active(dir) && running { Ok(()) } else { Err(e) })?;
    let was_active = active(dir);
    let cmd = a.raw("cmd");
    let timeout = a.n("timeout").unwrap_or(60);
    if !(1..=600).contains(&timeout) {
        return Err("`timeout` is 1 to 600 seconds per run".into());
    }
    if running {
        let c = cmd.ok_or("`cmd` is required: the command that exits 0 on a good commit and 1 to 124 on a bad one (125 skips)")?;
        if c.len() > 2000 || c.contains('\0') {
            return Err("`cmd` is at most 2000 bytes and has no NUL".into());
        }
    }
    let (good, bad) = if was_active { (String::new(), String::new()) } else {
        let g = a.s("base").ok_or("`base` is required: a commit known to be good")?;
        let b = a.s("ref").unwrap_or("HEAD");
        (commit_of(dir, g)?, commit_of(dir, b)?)
    };
    let (n, steps) = if was_active { (0, 0) } else { range_info(dir, &good, &bad)? };
    let br = git::branch(dir).unwrap_or_else(|| "(detached HEAD)".into());
    if !was_active {
        clean(dir)?;
    }
    let mut l = Vec::new();
    if was_active {
        l.push("bisect continues from where it stands".to_string());
    } else {
        l.push(format!("bisect {br}: good {} .. bad {}, {n} commit(s) in between, about {steps} step(s)", &good[..7], &bad[..7]));
    }
    if running {
        l.push(format!("then for each commit tested: sh -c {:?}  (at most {timeout} s each, output cut to the last lines)", cut_chars(&sanitize(cmd.unwrap_or("")), 160)));
        l.push("THIS EXECUTES CODE: the command runs in your checkout at every commit visited, so it runs whatever those commits contain. It needs confirm=true.".into());
        l.push("at the end: the first bad commit with file:line, and `bisect reset` back to the branch".into());
    } else {
        l.push("the checkout moves to the middle commit; mark it with step=good, bad or skip, end with step=reset".into());
    }
    if !go {
        return Ok(format!("DRY RUN, nothing was changed.\n{}\nTo do it, call again with confirm=true.", l.join("\n")));
    }
    let b = if was_active { None } else { Some(backup::record_head(dir, "bisect", &format!("HEAD on {br} before bisect"))?) };
    if !was_active {
        let o = git::run(dir, &["bisect", "start", &bad, &good, "--"])?;
        if !o.ok {
            let _ = git::run(dir, &["bisect", "reset"]);
            return Err(format!("bisect start failed: {}", line(&format!("{} {}", o.err, o.text), 200)));
        }
    }
    crate::gate::audit(if running { "bisect-run" } else { "bisect-start" }, dir, false, json!({"cmd": cmd.map(|c| cut_chars(c, 200)), "good": good, "bad": bad, "timeout": timeout}));
    if !running {
        let first = git::ok(dir, &["log", "-1", "--format=%h %s"]).unwrap_or_default();
        return Ok(format!("bisect started: {n} commit(s), about {steps} step(s); test {}\nmark it with step=good, bad or skip{}", line(&first, 100), b.map(|b| format!("\nbackup {} of HEAD", b.id)).unwrap_or_default()));
    }
    // the wrapper turns a run over the limit into exit 255, which stops the search instead of marking the commit bad
    let folder = backup::state_folder(dir)?;
    let script = {
        use std::os::unix::fs::PermissionsExt;
        let f = folder.join("bisect-run.sh");
        std::fs::write(&f, format!("#!/bin/sh\ntimeout -k 2 {timeout} sh -c \"$1\"\nrc=$?\nif [ \"$rc\" -eq 124 ] || [ \"$rc\" -eq 137 ]; then\n  echo \"gitforge: the command ran over {timeout} s and was stopped\" >&2\n  exit 255\nfi\nexit \"$rc\"\n")).map_err(|e| format!("cannot write {}: {e}", f.display()))?;
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        f.display().to_string()
    };
    let o = git::run_env(dir, &["bisect", "run", &script, cmd.unwrap_or("")], &[], Duration::from_secs(900))?;
    let said = format!("{}\n{}", o.text, o.err);
    let t = tail(&said, 30);
    let sha = said.lines().find_map(|l| l.split_once(" is the first ").map(|(s, _)| s.trim().to_string())).filter(|s| s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())).or_else(|| first_bad(dir));
    let verdict = match sha {
        Some(s) => found(dir, &s, jm, &t),
        _ => Err(format!("bisect did not finish: {}\n{}", if said.contains("ran over") { "a run went over the time limit" } else { "the command did not give a clean good/bad answer" }, t)),
    };
    let reset = git::run(dir, &["bisect", "reset"]);
    let back = match reset {
        Ok(r) if r.ok => format!("bisect reset; HEAD is {}", git::ok(dir, &["log", "-1", "--format=%h %s"]).map(|s| line(&s, 100)).unwrap_or_default()),
        _ => "bisect reset FAILED: run step=reset".to_string(),
    };
    let steps_run = said.lines().filter(|l| l.starts_with("running ")).count();
    match verdict {
        Ok(v) if jm => {
            let mut j: Value = serde_json::from_str(&v).unwrap_or(Value::Null);
            j["steps_run"] = json!(steps_run);
            j["reset"] = json!(back);
            Ok(j.to_string())
        }
        Ok(v) => Ok(format!("{v}\nruns: {steps_run}\n{back}\nlast output:\n{}", if t.is_empty() { "(none)".into() } else { t })),
        Err(e) => Err(format!("{e}\n{back}")),
    }
}

fn mark(a: &crate::Args, dir: &Path, step: &str, go: bool, jm: bool) -> Result<String, String> {
    if !active(dir) {
        return Err("no bisect in progress: start one with step=start".into());
    }
    let target = match a.s("ref") {
        Some(r) => Some(commit_of(dir, r)?),
        None => None,
    };
    let now = git::ok(dir, &["log", "-1", "--format=%h %s"]).unwrap_or_default();
    if !go {
        return Ok(format!("DRY RUN, nothing was changed.\nmark {} as {step}{}\nTo do it, call again with confirm=true.", target.as_ref().map(|t| t[..7].to_string()).unwrap_or_else(|| line(&now, 80)), if step == "skip" { " (it cannot be tested)" } else { "" }));
    }
    let mut args = vec!["bisect", step];
    if let Some(t) = &target {
        args.push(t);
    }
    let o = git::run(dir, &args)?;
    if !o.ok {
        return Err(format!("bisect {step} failed: {}", line(&format!("{} {}", o.err, o.text), 200)));
    }
    if let Some(sha) = first_bad(dir) {
        return found(dir, &sha, jm, "").map(|f| format!("{f}\nthe search is over: step=reset goes back to your branch"));
    }
    status_text(dir, jm).map(|s| format!("{}\n{s}", tail(&o.text, 2)))
}
