//! Text hygiene used by every tool answer (`repo`, `blame`, `find`, `forge`, `change`, `grab` all end in `cut(redact(..))`):
//! control characters, secrets, quoting of forge text, head-and-tail cutting with the whole saved to a file, dates.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// Tokens seen in this process; every answer is scrubbed of them before it leaves.
static SECRETS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn register_secret(s: &str) {
    if s.len() >= 8 {
        let mut g = SECRETS.lock().unwrap_or_else(|e| e.into_inner());
        if !g.iter().any(|x| x == s) {
            g.push(s.to_string());
        }
    }
}

pub fn state_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("MXP_FORGE_DIR") {
        return PathBuf::from(d);
    }
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).unwrap_or_else(|| PathBuf::from("."));
    base.join("mxp/forge")
}

/// Removes ANSI escape sequences and control characters except newline and tab.
pub fn sanitize(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => {
                if it.peek() == Some(&'[') {
                    it.next();
                    for d in it.by_ref() {
                        if ('@'..='~').contains(&d) {
                            break;
                        }
                    }
                } else if it.peek() == Some(&']') {
                    for d in it.by_ref() {
                        if d == '\x07' || d == '\\' {
                            break;
                        }
                    }
                }
            }
            '\n' | '\t' => o.push(c),
            '\r' => {}
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o
}

/// First line only, control characters out, at most `max` characters.
pub fn line(s: &str, max: usize) -> String {
    let t = sanitize(s);
    let t = t.lines().next().unwrap_or("").trim();
    cut_chars(t, max)
}

pub fn cut_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut o: String = s.chars().take(max.saturating_sub(1)).collect();
    o.push('~');
    o
}

/// Text from a forge written as a quoted block, at most `max` characters, so it reads as data.
pub fn quote(s: &str, max: usize) -> String {
    let t = sanitize(s);
    let t = t.trim();
    if t.is_empty() {
        return String::new();
    }
    let t = cut_chars(t, max);
    t.lines().map(|l| format!("| {}", l.trim_end())).collect::<Vec<_>>().join("\n")
}

const PREFIXES: [(&str, &str); 14] = [
    ("github_pat_", "github token"),
    ("ghp_", "github token"),
    ("gho_", "github token"),
    ("ghu_", "github token"),
    ("ghs_", "github token"),
    ("ghr_", "github token"),
    ("glpat-", "gitlab token"),
    ("glptt-", "gitlab token"),
    ("gldt-", "gitlab token"),
    ("glrt-", "gitlab token"),
    ("xoxb-", "slack token"),
    ("xoxp-", "slack token"),
    ("AKIA", "aws key id"),
    ("sk-", "api key"),
];

fn is_tok(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Looks for a secret-looking string. Returns what kind it is.
pub fn find_secret(s: &str) -> Option<&'static str> {
    if s.contains("-----BEGIN") && s.contains("PRIVATE KEY-----") {
        return Some("private key");
    }
    for (p, kind) in PREFIXES {
        let mut from = 0;
        while let Some(i) = s[from..].find(p) {
            let at = from + i;
            from = at + p.len();
            let before_ok = s[..at].chars().next_back().is_none_or(|c| !is_tok(c));
            let run = s[from..].chars().take_while(|c| is_tok(*c)).count();
            let need = if p == "AKIA" {
                16
            } else if p == "sk-" {
                24
            } else {
                20
            };
            if before_ok && run >= need {
                return Some(kind);
            }
        }
    }
    None
}

/// The first line (counting from 1) that holds a secret-looking string, and what kind it is.
pub fn find_secret_line(s: &str) -> Option<(usize, &'static str)> {
    s.lines().enumerate().find_map(|(i, l)| find_secret(l).map(|k| (i + 1, k)))
}

/// Replaces tokens (known ones, well-known prefixes) and user:password in URLs with `***`.
pub fn redact(s: &str) -> String {
    let mut out = s.to_string();
    {
        let g = SECRETS.lock().unwrap_or_else(|e| e.into_inner());
        for t in g.iter() {
            if out.contains(t.as_str()) {
                out = out.replace(t.as_str(), "***");
            }
        }
    }
    let mut res = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(i) = rest.find("://") {
        res.push_str(&rest[..i + 3]);
        rest = &rest[i + 3..];
        let end = rest.find(|c: char| c == '/' || c.is_whitespace()).unwrap_or(rest.len());
        if let Some(at) = rest[..end].rfind('@') {
            res.push_str("***@");
            rest = &rest[at + 1..];
        }
    }
    res.push_str(rest);
    let mut out = res;
    for (p, _) in PREFIXES {
        if p == "AKIA" || p == "sk-" {
            continue;
        }
        let mut res = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(i) = rest.find(p) {
            let after = &rest[i + p.len()..];
            let run: usize = after.chars().take_while(|c| is_tok(*c)).map(char::len_utf8).sum();
            res.push_str(&rest[..i]);
            res.push_str("***");
            rest = &after[run..];
        }
        res.push_str(rest);
        out = res;
    }
    out
}

fn fnv(s: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Output longer than `max` bytes keeps head and tail; the whole is saved to a file (256 slots, reused).
pub fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let head = max * 6 / 10;
    let tail = max - head;
    let mut h = head;
    while !text.is_char_boundary(h) {
        h -= 1;
    }
    let mut t = text.len() - tail;
    while !text.is_char_boundary(t) {
        t += 1;
    }
    if let Some(p) = text[..h].rfind('\n').filter(|p| *p + 200 > h) {
        h = p;
    }
    if let Some(p) = text[t..].find('\n').filter(|p| *p < 200) {
        t += p + 1;
    }
    let dir = state_dir().join("out");
    let file = dir.join(format!("out-{:02x}.txt", fnv(text) % 256));
    let note = if save_private(&dir, &file, text.as_bytes()) { format!(", all of it in {}", file.display()) } else { String::new() };
    format!("{}\n... {} bytes cut{} ...\n{}", &text[..h], t - h, note, &text[t..])
}

fn save_private(dir: &std::path::Path, file: &std::path::Path, data: &[u8]) -> bool {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).is_err() {
        return false;
    }
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(file).and_then(|mut f| f.write_all(data)).is_ok()
}

/// Civil date (UTC) of a unix time, `YYYY-MM-DD`.
pub fn date(secs: i64) -> String {
    let z = secs.div_euclid(86400) + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// "3d", "5mo", "2.1y" for an age in seconds.
pub fn age(secs: i64) -> String {
    let d = secs.max(0) / 86400;
    if d < 1 {
        "today".into()
    } else if d < 60 {
        format!("{d}d")
    } else if d < 730 {
        format!("{}mo", d / 30)
    } else {
        format!("{:.1}y", d as f64 / 365.25)
    }
}

/// Percent-encodes everything except unreserved characters (URL path segments and query values).
pub fn enc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// A ref (branch, tag, range, `HEAD~2`): conservative characters, never an option.
pub fn ok_ref(s: &str) -> Result<&str, String> {
    let bad = s.is_empty() || s.starts_with('-') || s.len() > 200 || !s.chars().all(|c| c.is_ascii_alphanumeric() || "._/@^~{}+,-".contains(c));
    if bad { Err(format!("bad ref {s:?}: letters, digits and . _ / @ ^ ~ - only")) } else { Ok(s) }
}

/// A path inside a repository: relative, no `..`, not an option.
pub fn ok_rel(s: &str) -> Result<&str, String> {
    if s.is_empty() || s.starts_with('-') || s.starts_with('/') || s.contains('\0') || s.contains('\n') || s.split('/').any(|c| c == "..") {
        return Err(format!("bad path {s:?}: must be relative to the repository, without .."));
    }
    Ok(s)
}

/// Tests that change environment variables take this lock.
#[cfg(test)]
pub static ENV_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    // Test strings are built from pieces so that no real-looking secret sits in the source.
    fn fake(prefix: &str, n: usize) -> String {
        format!("{prefix}{}", "abcdefghij0123456789".repeat(3).chars().take(n).collect::<String>())
    }

    #[test]
    fn redacts_known_and_prefixed_tokens() {
        register_secret("supersecretvalue123");
        let (gh, gl) = (fake("ghp_", 30), fake("glpat-", 24));
        let s = redact(&format!("fatal: https://bob:hunter2@github.com/o/r failed; header supersecretvalue123; {gh} and {gl}")); // publish-check: ok
        assert!(!s.contains("hunter2") && !s.contains("supersecretvalue123") && !s.contains("ghp_abc") && !s.contains("glpat-ab"), "{s}");
        assert!(s.contains("https://***@github.com/o/r"), "{s}");
    }

    #[test]
    fn finds_secrets_not_words() {
        assert_eq!(find_secret(&format!("token = {}", fake("ghp_", 30))), Some("github token"));
        assert_eq!(find_secret(&["-----BEGIN RSA", " PRIVATE KEY-----\nabc"].concat()), Some("private key"));
        assert!(find_secret("the task-list is ok, ask-me sk-short").is_none());
        assert_eq!(find_secret(&["AKIA", "ABCDEFGHIJKLMNOP"].concat()), Some("aws key id"));
    }

    #[test]
    fn sanitize_strips_escapes() {
        assert_eq!(sanitize("a\x1b[31mred\x1b[0m\r\nb\x07"), "ared\nb");
    }

    #[test]
    fn dates_and_ages() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_798_000_000), "2026-12-23");
        assert_eq!(age(3 * 86400), "3d");
        assert_eq!(age(400 * 86400), "13mo");
    }

    #[test]
    fn cuts_head_and_tail_and_saves() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("forge-cut-{}", std::process::id()));
        unsafe { std::env::set_var("MXP_FORGE_DIR", &dir) };
        let text: String = (0..2000).map(|i| format!("line {i}\n")).collect();
        let c = cut(&text, 500);
        assert!(c.len() < 700 && c.contains("line 0") && c.contains("line 1999") && c.contains("bytes cut, all of it in"), "{c}");
        let path = c.split("all of it in ").nth(1).unwrap().split(" ...").next().unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    }

    #[test]
    fn refs_and_paths() {
        assert!(ok_ref("main").is_ok() && ok_ref("HEAD~2").is_ok() && ok_ref("a..b").is_ok());
        assert!(ok_ref("--output=x").is_err() && ok_ref("a b").is_err() && ok_ref("").is_err());
        assert!(ok_rel("src/a.rs").is_ok() && ok_rel("../x").is_err() && ok_rel("/etc/passwd").is_err() && ok_rel("-x").is_err());
    }
}
