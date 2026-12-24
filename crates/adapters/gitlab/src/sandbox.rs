//! `change action=run`: one command in a bubblewrap sandbox. Never without it: when `bwrap` is missing the call is an
//! error, the dry run included. The sandbox: the whole disk read-only, the home folder and `/tmp` empty, the repository
//! writable (its `.git` read-only), a cleared environment, no network unless `net=true`, a deadline, a capped answer.
//! Needs `confirm=true`; without it the answer is the exact argument list and nothing runs.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::git;
use crate::text::{cut_chars, line, redact, sanitize};

const SHOWN_LINES: usize = 30;
const HEAD_LINES: usize = 10;
const MAX_OUT: u64 = 4 * 1024 * 1024;

/// `MXP_BWRAP` (a path, for tests), else `bwrap` on PATH.
pub fn find_bwrap() -> Result<PathBuf, String> {
    let exec = |p: &Path| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    };
    if let Some(p) = std::env::var_os("MXP_BWRAP").filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        return if exec(&p) { Ok(p) } else { Err(format!("MXP_BWRAP is {} and that is not an executable file", p.display())) };
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join("bwrap"))
        .find(|p| exec(p))
        .ok_or_else(|| "bwrap (bubblewrap) was not found on PATH. `run` never runs a command without the sandbox, so nothing was started. Install bubblewrap, or set MXP_BWRAP=/path/to/bwrap in the environment of this server.".to_string())
}

/// The argument list, `bwrap` first. `top` is the work tree (writable), `cwd` the folder to start in, `home` the home
/// folder to hide (when it is a real folder other than `/`).
pub fn argv(bwrap: &Path, top: &Path, cwd: &Path, home: Option<&str>, path_env: &str, cmd: &str, net: bool) -> Vec<String> {
    let s = |p: &Path| p.display().to_string();
    let mut a: Vec<String> = vec![s(bwrap), "--die-with-parent".into(), "--new-session".into(), "--unshare-all".into()];
    if net {
        a.push("--share-net".into());
    }
    a.extend(["--clearenv", "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp"].map(String::from));
    // a mount point must exist: the root is read-only, so nothing can be created on it
    for h in home.into_iter().chain(["/root"]).filter(|h| h.starts_with('/') && *h != "/" && *h != "/tmp" && Path::new(h).is_dir()) {
        if !a.windows(2).any(|w| w[0] == "--tmpfs" && w[1] == h) {
            a.extend(["--tmpfs".into(), h.to_string()]);
        }
    }
    let (t, g) = (s(top), s(&top.join(".git")));
    a.extend(["--bind".into(), t.clone(), t]);
    if top.join(".git").exists() {
        a.extend(["--ro-bind".into(), g.clone(), g]);
    }
    a.extend(["--chdir".into(), s(cwd)]);
    for (k, v) in [("PATH", path_env), ("HOME", "/tmp"), ("TMPDIR", "/tmp"), ("LANG", "C.UTF-8"), ("TERM", "dumb")] {
        a.extend(["--setenv".into(), k.into(), v.into()]);
    }
    a.extend(["--".into(), "sh".into(), "-c".into(), cmd.to_string()]);
    a
}

fn quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-=:,+@".contains(c)) { s.to_string() } else { format!("'{}'", s.replace('\'', "'\\''")) }
}

/// Last lines of the output: at most `SHOWN_LINES` in all, the first `HEAD_LINES` and the rest from the end.
fn shorten(out: &str) -> (String, usize) {
    let all: Vec<String> = sanitize(&redact(out)).lines().map(|l| cut_chars(l, 200)).collect();
    let n = all.len();
    if n <= SHOWN_LINES {
        return (all.join("\n"), n);
    }
    let tail = SHOWN_LINES - HEAD_LINES;
    let mut v: Vec<String> = all[..HEAD_LINES].to_vec();
    v.push(format!("... {} lines cut ...", n - SHOWN_LINES));
    v.extend_from_slice(&all[n - tail..]);
    (v.join("\n"), n)
}

pub fn run(a: &crate::Args, go: bool) -> Result<String, String> {
    let cmd = a.raw("cmd").ok_or("`cmd` is required: the command to run in the sandbox (through `sh -c`)")?;
    if cmd.len() > 2000 || cmd.contains('\0') {
        return Err("`cmd` is at most 2000 bytes and has no NUL".into());
    }
    let timeout = a.n("timeout").unwrap_or(60);
    if !(1..=600).contains(&timeout) {
        return Err("`timeout` is 1 to 600 seconds, default 60".into());
    }
    let net = a.b("net");
    let jm = a.s("as") == Some("json");
    let bwrap = find_bwrap()?;
    let dir = git::repo_dir(a.s("path"))?;
    let top = PathBuf::from(git::ok(&dir, &["rev-parse", "--show-toplevel"])?.trim());
    let top = std::fs::canonicalize(&top).unwrap_or(top);
    let cwd = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
    let home = std::env::var("HOME").ok();
    let path_env = std::env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin:/bin".into());
    let argv = argv(&bwrap, &top, &cwd, home.as_deref(), &path_env, cmd, net);
    let shown = argv.iter().map(|x| quote(x)).collect::<Vec<_>>().join(" ");
    let rules = format!("{} the disk is read-only, home and /tmp are empty, only {} is writable (its .git is read-only), the environment is cleared, {} s limit", if net { "NETWORK ON (net=true);" } else { "no network;" }, top.display(), timeout);
    crate::gate::audit("run", &dir, !go, json!({"cmd": cut_chars(&sanitize(cmd), 200), "net": net, "timeout": timeout}));
    if !go {
        if jm {
            return Ok(json!({"view": "run", "dry_run": true, "net": net, "timeout": timeout, "argv": argv}).to_string());
        }
        return Ok(format!("DRY RUN, nothing was run.\nsandbox: {rules}\nargv: {shown}\nTHIS EXECUTES CODE, inside the sandbox. To do it, call again with confirm=true."));
    }
    let (rd, wr) = std::io::pipe().map_err(|e| format!("cannot open a pipe: {e}"))?;
    let wr2 = wr.try_clone().map_err(|e| e.to_string())?;
    let mut child = Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(wr).stderr(wr2).spawn().map_err(|e| format!("cannot start bwrap: {e}"))?;
    let reader = std::thread::spawn(move || {
        let mut rd = rd;
        let mut b = Vec::new();
        let _ = (&mut rd).take(MAX_OUT).read_to_end(&mut b);
        let mut sink = [0u8; 8192];
        while rd.read(&mut sink).map(|n| n > 0).unwrap_or(false) {}
        b
    });
    let start = Instant::now();
    let (code, timed_out) = loop {
        match child.try_wait() {
            Ok(Some(s)) => break (s.code(), false),
            Ok(None) if start.elapsed() > Duration::from_secs(timeout as u64) => {
                let _ = child.kill();
                let _ = child.wait();
                break (None, true);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => return Err(format!("bwrap: {e}")),
        }
    };
    let secs = start.elapsed().as_secs_f64();
    let out = String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned();
    let (text, n) = shorten(&out);
    let started = !out.starts_with("bwrap:");
    let verdict = if timed_out { format!("STOPPED: ran over {timeout} s and was killed") } else { format!("exit {} in {secs:.1} s", code.map(|c| c.to_string()).unwrap_or_else(|| "by signal".into())) };
    if jm {
        return Ok(json!({"view": "run", "dry_run": false, "net": net, "timeout": timeout, "exit": code, "timed_out": timed_out, "seconds": (secs * 10.0).round() / 10.0, "lines": n, "started": started, "output": text}).to_string());
    }
    let mut o = vec![format!("run in sandbox ({}): sh -c {:?}", if net { "NETWORK ON" } else { "no network" }, cut_chars(&line(cmd, 200), 100)), verdict];
    if !started {
        o.push("the sandbox itself did not start (bubblewrap needs user namespaces; a container or an outer sandbox may forbid a nested one): the command did not run".into());
    }
    o.push(if text.is_empty() { "(no output)".into() } else { text });
    Ok(o.join("\n"))
}
