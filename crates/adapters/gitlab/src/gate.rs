//! The gate before anything leaves the machine, and the reviewed-false-positive override that goes with it.
//! `push` runs the `publish-check` program (secrets, identity, paths, filler) and refuses on a finding.
//! `commit` has its own secret scan; both can be told, by name and with a reason, that a finding was reviewed.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::text::{cut_chars, line, now, state_dir};

/// One thing the check does not like. `id` is `file:line` (or `file` when the check gave no line, `commit:SHA7` for a commit).
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub kind: String,
    pub id: String,
    pub text: String,
}

const KINDS: [&str; 6] = ["secret", "identity", "name", "path", "filler", "commit"];

fn file_line(rest: &str) -> String {
    let tok = rest.split_whitespace().next().unwrap_or("");
    let mut it = tok.splitn(3, ':');
    let f = it.next().unwrap_or("");
    match it.next().filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
        Some(n) => format!("{f}:{n}"),
        None => tok.to_string(),
    }
}

/// Findings from the output of `publish-check`: lines that start with a kind (`secret`, `identity`, ...).
pub fn parse(out: &str) -> Vec<Finding> {
    let mut v = Vec::new();
    for l in out.lines() {
        let Some((kind, rest)) = l.split_once(char::is_whitespace) else { continue };
        if !KINDS.contains(&kind) {
            continue;
        }
        let rest = rest.trim_start();
        let id = if kind == "commit" { format!("commit:{}", rest.split_whitespace().next().unwrap_or("").chars().take(7).collect::<String>()) } else { file_line(rest) };
        v.push(Finding { kind: kind.to_string(), id, text: line(rest, 140) });
    }
    v
}

/// Does the accept entry cover this id? `src/a.rs` covers `src/a.rs:12`, `src/` a folder, `src/a.rs:12` only that line.
pub fn covers(entry: &str, id: &str) -> bool {
    id == entry || (id.starts_with(entry) && (entry.ends_with('/') || id[entry.len()..].starts_with(':')))
}

/// Entries that would accept almost anything are refused: at least three characters, not a bare dot or star.
pub fn check_accept(accept: &[String], reason: Option<&str>) -> Result<(), String> {
    if accept.is_empty() {
        return Ok(());
    }
    if reason.map(|r| r.trim().len() < 8).unwrap_or(true) {
        return Err("`accept` needs `reason`: at least a sentence on why these findings were reviewed and are not a problem".into());
    }
    for e in accept {
        if e.len() < 3 || e.contains(['*', '?']) || e.trim_matches(['.', '/']).is_empty() {
            return Err(format!("accept entry {e:?} is too broad: give a finding id (file:line) or a file or folder path"));
        }
    }
    Ok(())
}

pub struct Split {
    pub blocking: Vec<Finding>,
    pub accepted: Vec<(Finding, String)>,
    pub unused: Vec<String>,
}

pub fn split(findings: Vec<Finding>, accept: &[String]) -> Split {
    let mut s = Split { blocking: Vec::new(), accepted: Vec::new(), unused: Vec::new() };
    let mut used = vec![false; accept.len()];
    for f in findings {
        match accept.iter().position(|e| covers(e, &f.id)) {
            Some(i) => {
                used[i] = true;
                s.accepted.push((f, accept[i].clone()));
            }
            None => s.blocking.push(f),
        }
    }
    s.unused = accept.iter().zip(&used).filter(|(_, u)| !**u).map(|(e, _)| e.clone()).collect();
    s
}

pub fn list(v: &[Finding], max: usize) -> String {
    let mut o: Vec<String> = v.iter().take(max).map(|f| format!("{} [{}]", cut_chars(&f.text, 120), f.kind)).collect();
    if v.len() > max {
        o.push(format!("(+{} more)", v.len() - max));
    }
    o.join("\n  ")
}

pub enum Verdict {
    Clean,
    Findings(Vec<Finding>),
    /// The checker could not decide (bad exit, timeout, or findings it printed in a shape this code does not read).
    Broken(String),
    Missing(String),
}

fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

/// `MXP_PUBCHECK` (a path), else `publish-check` on PATH.
pub fn find_checker() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("MXP_PUBCHECK").filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        return if is_exec(&p) { Ok(p) } else { Err(format!("MXP_PUBCHECK is {} and that is not an executable file", p.display())) };
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join("publish-check"))
        .find(|p| is_exec(p))
        .ok_or_else(|| "publish-check was not found on PATH".to_string())
}

/// A remote that is a folder on this machine is not public; anything else (https, ssh, a host name) counts as public or unknown.
pub fn remote_is_local(url: &str) -> bool {
    let u = url.trim();
    u.starts_with('/') || u.starts_with("./") || u.starts_with("../") || u.starts_with("file://") || (!u.contains("://") && !u.contains(':'))
}

pub fn run_check(dir: &Path) -> Verdict {
    let exe = match find_checker() {
        Ok(p) => p,
        Err(e) => return Verdict::Missing(e),
    };
    let mut c = Command::new(&exe);
    c.arg("-H").arg(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0");
    let mut child = match c.spawn() {
        Ok(c) => c,
        Err(e) => return Verdict::Broken(format!("cannot start {}: {e}", exe.display())),
    };
    let (mut so, mut se) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let t1 = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = so.by_ref().take(2_000_000).read_to_end(&mut b);
        b
    });
    let t2 = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = se.by_ref().take(100_000).read_to_end(&mut b);
        b
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > Duration::from_secs(180) => {
                let _ = child.kill();
                let _ = child.wait();
                return Verdict::Broken("publish-check ran longer than 180 s and was stopped".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => return Verdict::Broken(format!("publish-check: {e}")),
        }
    };
    let out = String::from_utf8_lossy(&t1.join().unwrap_or_default()).into_owned();
    let err = String::from_utf8_lossy(&t2.join().unwrap_or_default()).into_owned();
    match status.code() {
        Some(0) => Verdict::Clean,
        Some(1) => {
            let f = parse(&out);
            if f.is_empty() { Verdict::Broken(format!("publish-check reported findings in a shape I cannot read: {}", line(out.trim_end().rsplit('\n').next().unwrap_or(""), 120))) } else { Verdict::Findings(f) }
        }
        c => Verdict::Broken(format!("publish-check exited with {}: {}", c.map(|c| c.to_string()).unwrap_or("a signal".into()), line(err.trim(), 160))),
    }
}

/// Every string in a JSON value with known tokens and `user:password@` removed; a string that still holds a
/// secret shape (`find_secret`) is replaced as a whole. Used when an audit line is written and again when it is read,
/// so a line written by an older build is masked too.
pub fn mask(v: &mut Value) {
    match v {
        Value::String(s) => {
            let r = crate::text::redact(s);
            *s = match crate::text::find_secret(&r) {
                Some(kind) => format!("[masked: {kind}]"),
                None => r,
            };
        }
        Value::Array(a) => a.iter_mut().for_each(mask),
        Value::Object(o) => o.values_mut().for_each(mask),
        _ => {}
    }
}

/// One line per call in `audit.jsonl` under the state folder (mode 0600): when, what, the dry-run flag, and the override with its reason.
pub fn audit(action: &str, dir: &Path, dry: bool, extra: Value) {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let d = state_dir();
    if std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&d).is_err() {
        return;
    }
    let mut v = json!({"ts": now(), "server": "gitforge", "action": action, "repo": std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()).display().to_string(), "dry_run": dry});
    if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
    }
    mask(&mut v);
    let _ = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(d.join("audit.jsonl")).and_then(|mut f| writeln!(f, "{v}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "== secrets ==\nsecret    src/a.rs:12:token = ...\nsecret    k.txt:3 gitleaks generic-api-key\n== identity ==\nidentity  README.md:7:written by someone\n== unpushed commits ==\ncommit    0123456789abcdef author/committer e-mail is not a noreply address: a@b c@d\n\n4 findings\n";

    #[test]
    fn reads_the_ids_out_of_publish_check_output() {
        let f = parse(SAMPLE);
        let ids: Vec<&str> = f.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["src/a.rs:12", "k.txt:3", "README.md:7", "commit:0123456"]);
        assert_eq!(f[0].kind, "secret");
        assert!(parse("clean\n").is_empty() && parse("== secrets ==\n").is_empty());
    }

    #[test]
    fn accept_entries_cover_exactly_what_they_name() {
        let f = parse(SAMPLE);
        let s = split(f.clone(), &["src/a.rs:12".into(), "README.md".into(), "nothing/here.rs".into()]);
        assert_eq!(s.blocking.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["k.txt:3", "commit:0123456"]);
        assert_eq!(s.accepted.len(), 2);
        assert_eq!(s.unused, ["nothing/here.rs"]);
        // a line number is not a prefix of a longer one
        assert_eq!(split(f.clone(), &["src/a.rs:1".into()]).blocking.len(), 4);
        assert_eq!(split(f, &["src/".into(), "k.txt".into(), "commit:0123456".into()]).blocking.len(), 1);
    }

    #[test]
    fn an_override_needs_a_reason_and_is_not_a_blanket() {
        assert!(check_accept(&[], None).is_ok());
        assert!(check_accept(&["a.rs:1".into()], None).unwrap_err().contains("needs `reason`"));
        assert!(check_accept(&["a.rs:1".into()], Some("ok")).is_err());
        for e in [".", "*", "./", "**", "a"] {
            assert!(check_accept(&[e.into()], Some("reviewed: detection regex")).is_err(), "{e}");
        }
        assert!(check_accept(&["src/a.rs:12".into()], Some("reviewed: detection regex")).is_ok());
    }

    #[test]
    fn local_remotes_are_not_public() {
        for u in ["/srv/x.git", "../x.git", "file:///tmp/x.git", "bare.git"] {
            assert!(remote_is_local(u), "{u}");
        }
        for u in ["https://github.com/o/r.git", "git@github.com:o/r.git", "ssh://h/r"] {
            assert!(!remote_is_local(u), "{u}");
        }
    }
}
