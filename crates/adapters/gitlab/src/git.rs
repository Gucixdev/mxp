//! The only place that starts `git`: fixed argument lists, no shell, hooks and external programs switched off,
//! a deadline and an output limit. Callers (`repo`, `blame`, `find`, `change`) pass arguments, never a command line.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::text::redact;

/// `-c` settings put in front of every call: no hooks, no fsmonitor program, no `ext::` transport, no gpg in `log`,
/// no background maintenance, no colour, no prompts.
const HARDEN: [&str; 16] = [
    "-c", "core.hooksPath=/dev/null",
    "-c", "core.fsmonitor=false",
    "-c", "protocol.ext.allow=never",
    "-c", "log.showSignature=false",
    "-c", "gc.auto=0",
    "-c", "maintenance.auto=false",
    "-c", "color.ui=never",
    "-c", "core.quotepath=off",
];

pub struct Out {
    pub text: String,
    pub ok: bool,
    pub err: String,
}

/// The deadline for one local git call and the largest output kept.
const DEADLINE: Duration = Duration::from_secs(60);
const MAX_OUT: usize = 8 * 1024 * 1024;

/// Runs git in `dir`. `Err` only when git could not be started or timed out; a non-zero exit is `Out.ok == false`.
pub fn run(dir: &Path, args: &[&str]) -> Result<Out, String> {
    run_for(dir, args, DEADLINE)
}

/// Same with another deadline (a push talks to the network).
pub fn run_for(dir: &Path, args: &[&str], deadline: Duration) -> Result<Out, String> {
    run_in(dir, args, deadline, None, &[])
}

/// Same with extra environment variables (`GIT_SEQUENCE_EDITOR` for a rebase plan).
pub fn run_env(dir: &Path, args: &[&str], env: &[(&str, &str)], deadline: Duration) -> Result<Out, String> {
    run_in(dir, args, deadline, None, env)
}

/// Runs git with `input` on its standard input (`git apply --cached -` takes a patch that way).
pub fn run_with(dir: &Path, args: &[&str], input: &str) -> Result<Out, String> {
    run_in(dir, args, DEADLINE, Some(input.as_bytes().to_vec()), &[])
}

fn run_in(dir: &Path, args: &[&str], deadline: Duration, input: Option<Vec<u8>>, env: &[(&str, &str)]) -> Result<Out, String> {
    let mut c = Command::new("git");
    c.arg("-C").arg(dir).args(HARDEN).args(args);
    c.env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_EDITOR", "true")
        .env("LC_ALL", "C")
        .env_remove("GIT_EXTERNAL_DIFF")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .envs(env.iter().copied())
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("cannot start git: {e}"))?;
    if let (Some(data), Some(mut si)) = (input, child.stdin.take()) {
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = si.write_all(&data);
        });
    }
    let mut so = child.stdout.take().ok_or("no stdout")?;
    let mut se = child.stderr.take().ok_or("no stderr")?;
    let t_out = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = so.by_ref().take(MAX_OUT as u64).read_to_end(&mut b);
        let mut sink = [0u8; 8192];
        while so.read(&mut sink).map(|n| n > 0).unwrap_or(false) {}
        b
    });
    let t_err = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = se.by_ref().take(64 * 1024).read_to_end(&mut b);
        let mut sink = [0u8; 8192];
        while se.read(&mut sink).map(|n| n > 0).unwrap_or(false) {}
        b
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("git {} timed out after {} s", args.first().unwrap_or(&""), deadline.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(e) => return Err(format!("git: {e}")),
        }
    };
    let out = t_out.join().unwrap_or_default();
    let err = t_err.join().unwrap_or_default();
    Ok(Out { text: String::from_utf8_lossy(&out).into_owned(), ok: status.success(), err: redact(&String::from_utf8_lossy(&err)) })
}

/// Runs git and returns stdout, or the first lines of stderr as the error.
pub fn ok(dir: &Path, args: &[&str]) -> Result<String, String> {
    let o = run(dir, args)?;
    if o.ok {
        Ok(o.text)
    } else {
        let e = o.err.trim();
        let e = if e.is_empty() { o.text.trim() } else { e };
        Err(format!("git {}: {}", args.first().unwrap_or(&""), e.lines().take(4).collect::<Vec<_>>().join(" / ")))
    }
}

/// The folder to work in: `path` (a leading `~` is expanded) or the current directory, checked to be inside a work tree.
pub fn repo_dir(path: Option<&str>) -> Result<PathBuf, String> {
    let p = match path {
        Some(p) if p == "~" || p.starts_with("~/") => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(p.trim_start_matches("~/").trim_start_matches('~')),
        Some(p) => PathBuf::from(p),
        None => PathBuf::from("."),
    };
    if p.to_string_lossy().contains('\0') || !p.is_dir() {
        return Err(format!("not a folder: {}", p.display()));
    }
    let o = run(&p, &["rev-parse", "--is-inside-work-tree"])?;
    if !o.ok || o.text.trim() != "true" {
        return Err(format!("not a git work tree: {} (pass `path` of a repository)", p.display()));
    }
    Ok(p)
}

/// Branch name of HEAD, `None` when detached.
pub fn branch(dir: &Path) -> Option<String> {
    let o = run(dir, &["symbolic-ref", "--short", "-q", "HEAD"]).ok()?;
    let b = o.text.trim();
    (o.ok && !b.is_empty()).then(|| b.to_string())
}

/// Remote URLs of the repository: (name, url), fetch URLs only, userinfo removed.
pub fn remotes(dir: &Path) -> Vec<(String, String)> {
    let Ok(o) = run(dir, &["config", "--get-regexp", r"^remote\..*\.url$"]) else { return Vec::new() };
    let mut v = Vec::new();
    for l in o.text.lines() {
        if let Some((k, url)) = l.split_once(' ') {
            let name = k.trim_start_matches("remote.").trim_end_matches(".url");
            v.push((name.to_string(), redact(url.trim())));
        }
    }
    v
}

#[cfg(test)]
pub mod testutil {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// A throwaway repository in a fresh temp folder with a local identity.
    pub fn repo(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-t-{}-{}-{}", tag, std::process::id(), super::super::text::now() % 100000));
        let d = d.join(format!("{:x}", std::ptr::addr_of!(d) as usize));
        std::fs::create_dir_all(&d).unwrap();
        sh(&d, &["init", "-q", "-b", "main"]);
        sh(&d, &["config", "user.name", "Test User"]);
        sh(&d, &["config", "user.email", "test@example.com"]);
        sh(&d, &["config", "commit.gpgsign", "false"]);
        d
    }

    pub fn sh(d: &Path, args: &[&str]) -> String {
        let o = Command::new("git").arg("-C").arg(d).args(args).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    pub fn commit(d: &Path, file: &str, content: &str, msg: &str) {
        if let Some(p) = Path::new(file).parent() {
            std::fs::create_dir_all(d.join(p)).unwrap();
        }
        std::fs::write(d.join(file), content).unwrap();
        sh(d, &["add", "--", file]);
        sh(d, &["commit", "-q", "-m", msg]);
    }
}
