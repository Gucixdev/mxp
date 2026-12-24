//! Text hygiene for every answer: control characters out, secrets out, long output cut with the whole saved to a file.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// Tokens seen in this process; every answer is scrubbed of them before it leaves.
static SECRETS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Serialises tests that change the environment.
#[cfg(test)]
pub static ENV_LOCK: Mutex<()> = Mutex::new(());

pub fn register_secret(s: &str) {
    if s.len() >= 8 {
        let mut g = SECRETS.lock().unwrap_or_else(|e| e.into_inner());
        if !g.iter().any(|x| x == s) {
            g.push(s.to_string());
        }
    }
}

pub fn state_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("MXP_DCC_DIR") {
        return PathBuf::from(d);
    }
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).unwrap_or_else(|| PathBuf::from("."));
    base.join("mxp/dcc")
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
    cut_chars(t.lines().next().unwrap_or("").trim(), max)
}

pub fn cut_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut o: String = s.chars().take(max.saturating_sub(1)).collect();
    o.push('~');
    o
}

const PREFIXES: [&str; 7] = ["github_pat_", "ghp_", "glpat-", "xoxb-", "xoxp-", "Bearer ", "bearer "];

fn is_tok(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '=' | '+' | '/')
}

/// Replaces known tokens, `user:password@` in URLs and values after `Bearer ` with `***`.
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
    for p in PREFIXES {
        let keep = if p.starts_with(['B', 'b']) { p } else { "" };
        let mut res = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(i) = rest.find(p) {
            let after = &rest[i + p.len()..];
            let run: usize = after.chars().take_while(|c| is_tok(*c)).map(char::len_utf8).sum();
            res.push_str(&rest[..i]);
            res.push_str(keep);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_bearer_values_and_url_passwords() {
        assert_eq!(redact("Authorization: Bearer abc123.def-456 end"), "Authorization: Bearer *** end");
        assert_eq!(redact("http://user:pw@127.0.0.1:1/x"), "http://***@127.0.0.1:1/x");  // publish-check: ok (fake credentials)
    }

    #[test]
    fn cuts_long_text_and_keeps_both_ends() {
        let t: String = (0..400).map(|i| format!("line {i}\n")).collect();
        let c = cut(&t, 600);
        assert!(c.len() < 800 && c.contains("line 0") && c.contains("line 399") && c.contains("bytes cut"));
    }

    #[test]
    fn strips_escape_codes() {
        assert_eq!(sanitize("a\x1b[31mb\x07\n"), "ab\n");
    }
}
