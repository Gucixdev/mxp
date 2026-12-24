//! History of bash runs: every command that went through `run` with lang bash, whole, one JSON line each in
//! `history.jsonl` of the state dir (mode 0600). Append only. A file past 16 MiB is moved aside as
//! `history-<ts>.jsonl`; nothing is ever deleted, and a query reads the live file and every moved one.
//!
//! An entry holds the command (no size cap, secrets masked first, see `mask`), the working folder, the exit code, the
//! duration and the snippet name when the run came from a snippet. The output of a run is not stored.
//!
//! Runs from before this file existed were stored only as their first 60 characters (table `runs` of `codemode.db`);
//! `import` copies them once, read only, and takes the first line (up to 90 characters) from the gateway's `audit.jsonl`
//! when it is longer. Those entries carry `"partial": true`.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

const LIMIT: u64 = 16 << 20;
pub const MAX_PAGE: usize = 200;

pub struct History {
    dir: PathBuf,
    lock: Mutex<()>,
}

/// One run as the caller knows it.
pub struct Run<'a> {
    pub ts: i64,
    pub cwd: &'a str,
    pub exit: Option<i32>,
    pub ms: u64,
    pub snippet: Option<&'a str>,
    pub timed_out: bool,
    /// "bash" or "ts"
    pub lang: &'a str,
    pub cmd: &'a str,
}

/// A row of the old `runs` table (bash only).
pub struct OldRun {
    pub ts: i64,
    pub snippet: Option<String>,
    pub ms: i64,
    pub exit: Option<i64>,
    pub first: String,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl History {
    pub fn new(dir: &Path) -> Self {
        Self { dir: dir.to_path_buf(), lock: Mutex::new(()) }
    }

    fn live(&self) -> PathBuf {
        self.dir.join("history.jsonl")
    }

    /// Moved-aside files, newest first (by the number in the name).
    fn moved(&self) -> Vec<PathBuf> {
        let mut v: Vec<(i64, PathBuf)> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                let mid = n.strip_prefix("history-")?.strip_suffix(".jsonl")?;
                let ts: i64 = mid.split('-').next()?.parse().ok()?;
                Some((ts, e.path()))
            })
            .collect();
        v.sort_by(|a, b| b.cmp(a));
        v.into_iter().map(|x| x.1).collect()
    }

    fn append(&self, line: &Value) {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let p = self.live();
        if fs::metadata(&p).is_ok_and(|m| m.len() > LIMIT) {
            let t = now();
            let mut to = self.dir.join(format!("history-{t}.jsonl"));
            let mut n = 1;
            while to.exists() {
                to = self.dir.join(format!("history-{t}-{n}.jsonl"));
                n += 1;
            }
            let _ = fs::rename(&p, to);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).mode(0o600).open(&p) {
            let _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }

    /// A failed write is dropped: the history never makes a run fail.
    pub fn add(&self, r: &Run) {
        let mut v = json!({"ts": r.ts, "lang": r.lang, "cwd": r.cwd, "exit": r.exit, "ms": r.ms, "snippet": r.snippet, "cmd": mask(r.cmd)});
        if r.timed_out {
            v["timed_out"] = json!(true);
        }
        self.append(&v);
    }

    /// Newest first: entries (bash and ts runs) whose code, snippet name or folder match `q`, `page` (from 1) of `limit`. `q` is a
    /// case-insensitive substring, or a regular expression when written as `/pattern/`. The bool says that more follow.
    pub fn query(&self, q: &str, limit: usize, page: usize) -> Result<(Vec<Value>, bool), String> {
        let limit = limit.clamp(1, MAX_PAGE);
        let skip = page.max(1).saturating_sub(1) * limit;
        let m = Matcher::new(q)?;
        let (mut out, mut seen) = (Vec::new(), 0usize);
        let files: Vec<PathBuf> = std::iter::once(self.live()).chain(self.moved()).collect();
        for p in files {
            let Ok(bytes) = fs::read(&p) else { continue };
            let text = String::from_utf8_lossy(&bytes);
            for l in text.lines().rev() {
                let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
                if !m.hit(&v) {
                    continue;
                }
                seen += 1;
                if seen <= skip {
                    continue;
                }
                out.push(v);
                if out.len() > limit {
                    out.pop();
                    return Ok((out, true));
                }
            }
        }
        Ok((out, false))
    }

    /// Copy what exists from before this file: the old runs and the gateway's audit (read only), once. Does nothing when
    /// the history file is already there. Returns the number of entries written.
    pub fn import(&self, old: &[OldRun], audit: &Path) -> usize {
        if self.live().exists() {
            return 0;
        }
        let mut rows: Vec<Value> = Vec::new();
        let mut aud = read_audit(audit);
        for o in old {
            let (mut cmd, mut cwd) = (o.first.clone(), String::new());
            if o.snippet.is_none() {
                // the audit line is written a moment after the run row, so ts is equal or up to 3 s later
                if let Some(i) = aud.iter().position(|a| !a.used && a.ts >= o.ts && a.ts - o.ts <= 3 && (a.code.starts_with(o.first.as_str()) || o.first.starts_with(a.code.trim_end_matches(" …").trim_end_matches('…')))) {
                    aud[i].used = true;
                    cwd = aud[i].cwd.clone();
                    if aud[i].code.chars().count() > cmd.chars().count() {
                        cmd = aud[i].code.clone();
                    }
                }
            }
            rows.push(json!({"ts": o.ts, "lang": "bash", "cwd": cwd, "exit": o.exit, "ms": o.ms, "snippet": o.snippet, "cmd": mask(&cmd), "partial": true, "src": "import"}));
        }
        for a in aud.iter().filter(|a| !a.used) {
            rows.push(json!({"ts": a.ts, "lang": "bash", "cwd": a.cwd, "exit": a.exit, "ms": a.ms, "snippet": Value::Null, "cmd": mask(&a.code), "partial": true, "src": "import"}));
        }
        rows.sort_by_key(|v| v["ts"].as_i64().unwrap_or(0));
        let n = rows.len();
        let _ = OpenOptions::new().create(true).append(true).mode(0o600).open(self.live());
        for r in &rows {
            self.append(r);
        }
        n
    }
}

struct Aud {
    ts: i64,
    ms: i64,
    code: String,
    cwd: String,
    exit: Option<i64>,
    used: bool,
}

/// The `run` lines of the gateway's audit log: `args` is `code=<first line> cwd=.. lang=..` with the code cut at 90 characters.
fn read_audit(p: &Path) -> Vec<Aud> {
    let Ok(t) = fs::read_to_string(p) else { return Vec::new() };
    let mut v = Vec::new();
    for l in t.lines() {
        let Ok(j) = serde_json::from_str::<Value>(l) else { continue };
        if j["server"] != "codemode" || j["tool"] != "run" {
            continue;
        }
        let a = j["args"].as_str().unwrap_or("");
        let Some(rest) = a.strip_prefix("code=") else { continue };
        if a.contains(" lang=ts") {
            continue;
        }
        let cut = rest.rfind(" cwd=").or_else(|| [" lang=", " net=", " timeout_s=", " check="].iter().filter_map(|m| rest.find(m)).min());
        let (code, tail) = match cut {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        let cwd = tail.split_once(" cwd=").map(|x| x.1.split(" lang=").next().unwrap_or("").split(" timeout_s=").next().unwrap_or("").trim().to_string()).unwrap_or_default();
        let exit = j["out"].as_str().and_then(|o| o.strip_prefix("exit ")).and_then(|o| o.split_whitespace().next()).and_then(|n| n.parse().ok());
        v.push(Aud { ts: j["ts"].as_i64().unwrap_or(0), ms: j["ms"].as_i64().unwrap_or(0), code: code.to_string(), cwd, exit, used: false });
    }
    v
}

enum Matcher {
    All,
    Sub(String),
    Re(regex::Regex),
    /// `cmd:WORD`: the runs where WORD is a command (the words the commands tab counts: `db::command_words`, `db::ts_words` for a ts run).
    Word(String),
}

impl Matcher {
    fn new(q: &str) -> Result<Self, String> {
        let q = q.trim();
        if q.is_empty() {
            return Ok(Matcher::All);
        }
        if let Some(w) = q.strip_prefix("cmd:") {
            return Ok(if w.trim().is_empty() { Matcher::Sub("cmd:".into()) } else { Matcher::Word(w.trim().to_string()) });
        }
        if q.len() > 2 && q.starts_with('/') && q.ends_with('/') {
            return regex::Regex::new(&q[1..q.len() - 1]).map(Matcher::Re).map_err(|e| format!("q: not a regular expression: {e}"));
        }
        Ok(Matcher::Sub(q.to_lowercase()))
    }

    fn hit(&self, v: &Value) -> bool {
        let f = ["cmd", "snippet", "cwd"].map(|k| v[k].as_str().unwrap_or(""));
        match self {
            Matcher::All => true,
            Matcher::Sub(s) => f.iter().any(|x| x.to_lowercase().contains(s.as_str())),
            Matcher::Re(r) => f.iter().any(|x| r.is_match(x)),
            Matcher::Word(w) => (if v["lang"] == "ts" { crate::db::ts_words(f[0]) } else { crate::db::command_words(f[0]) }).iter().any(|x| x == w),
        }
    }
}

/// `YYYY-MM-DD HH:MM:SS` in UTC.
pub fn utc(ts: i64) -> String {
    let (days, secs) = (ts.div_euclid(86400), ts.rem_euclid(86400));
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// The answer of the tool in text, for a model: a header line, the whole command indented.
pub fn render_text(rows: &[Value], page: usize, more: bool) -> String {
    if rows.is_empty() {
        return "no bash runs match".into();
    }
    let mut s = String::new();
    for v in rows {
        let exit = v["exit"].as_i64().map(|x| x.to_string()).unwrap_or_else(|| if v["timed_out"] == true { "timeout".into() } else { "-".into() });
        s += &format!("{}Z  exit {exit}  {} ms", utc(v["ts"].as_i64().unwrap_or(0)), v["ms"].as_i64().unwrap_or(0));
        if let Some(c) = v["cwd"].as_str().filter(|c| !c.is_empty()) {
            s += &format!("  {c}");
        }
        if let Some(n) = v["snippet"].as_str() {
            s += &format!("  [snippet {n}]");
        }
        if v["partial"] == true {
            s += "  [partial: stored before the history file existed]";
        }
        s.push('\n');
        for l in v["cmd"].as_str().unwrap_or("").lines() {
            s += &format!("  {l}\n");
        }
        s.push('\n');
    }
    s += &format!("page {page}, {} shown{}", rows.len(), if more { format!(", more: page={}", page + 1) } else { String::new() });
    s
}

// ---- secret masking ----

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.'
}

/// Does a variable, flag or header name look like it holds a secret?
fn secret_name(n: &str) -> bool {
    let n = n.trim_matches(['-', '.', '_']).to_ascii_lowercase();
    if n.is_empty() {
        return false;
    }
    ["token", "secret", "passw", "pwd", "credential", "apikey", "api_key", "api-key", "private_key", "private-key", "authorization", "cookie", "bearer"].iter().any(|w| n.contains(w))
        || n.ends_with("key")
        || n == "auth"
        || n.ends_with("_auth")
        || n == "pat"
        || n.ends_with("_pat")
}

/// Hide secrets in a command before it is stored: `NAME=value` and `--name value` with a secret-looking name, `"name": "value"`
/// and `Name: value` headers, `Authorization`/`Bearer` values, passwords in URLs, private key blocks and well-known token
/// shapes (GitHub, GitLab, Slack, OpenAI and similar `sk-`, AWS access key ids, Google API keys, JWTs, Hugging Face, npm, Stripe).
/// A value that starts with `$` (a variable) is not a literal and stays. Over-masking is the safe side.
pub fn mask(s: &str) -> String {
    let s = mask_pem(s);
    let s = mask_pairs(&s);
    let s = mask_bearer(&s);
    let s = mask_urls(&s);
    mask_shapes(&s)
}

fn apply(chars: &[char], ranges: &[(usize, usize)]) -> String {
    let mut o = String::with_capacity(chars.len());
    let mut at = 0;
    for &(a, b) in ranges {
        if a >= at {
            o.extend(&chars[at..a]);
            o.push_str("***");
            at = b;
        }
    }
    o.extend(&chars[at..]);
    o
}

fn mask_pem(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("-----BEGIN ") {
        let after = &rest[i..];
        let head_end = after[11..].find("-----").map(|j| 11 + j + 5).unwrap_or(after.len());
        if !after[..head_end].contains("PRIVATE KEY") {
            out.push_str(&rest[..i + 11]);
            rest = &rest[i + 11..];
            continue;
        }
        out.push_str(&rest[..i]);
        out.push_str("[private key]");
        match after.find("-----END ").and_then(|e| after[e + 9..].find("-----").map(|k| e + 9 + k + 5)) {
            Some(e) => rest = &after[e..],
            None => rest = "",
        }
    }
    out.push_str(rest);
    out
}

fn mask_pairs(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        // the name before a `=`, a `":` or a `: `
        let mut name_end = None;
        let mut vstart = i + 1;
        let mut header = false;
        if ch == '=' && i > 0 {
            name_end = Some(i);
        } else if ch == ':' && i > 0 && c[i - 1] == '"' {
            name_end = Some(i - 1);
            while vstart < c.len() && c[vstart] == ' ' {
                vstart += 1;
            }
        } else if ch == ':' && i > 0 && c.get(i + 1) == Some(&' ') && name_char(c[i - 1]) {
            name_end = Some(i);
            header = true;
            while vstart < c.len() && c[vstart] == ' ' {
                vstart += 1;
            }
        } else if ch == '-' && c.get(i + 1) == Some(&'-') && (i == 0 || c[i - 1].is_whitespace() || c[i - 1] == '"' || c[i - 1] == '\'') {
            // `--name value`
            let mut j = i + 2;
            while j < c.len() && name_char(c[j]) {
                j += 1;
            }
            if j < c.len() && c[j] == ' ' && secret_name(&c[i + 2..j].iter().collect::<String>()) {
                let mut k = j;
                while k < c.len() && c[k] == ' ' {
                    k += 1;
                }
                if k < c.len() && c[k] != '-' {
                    let end = value_end(&c, k, false);
                    if !literal_skip(&c[k..end]) {
                        ranges.push(inner(&c, k, end));
                    }
                    i = end.max(i + 1);
                    continue;
                }
            }
        }
        if let Some(ne) = name_end {
            let mut j = ne;
            while j > 0 && name_char(c[j - 1]) {
                j -= 1;
            }
            if j < ne && secret_name(&c[j..ne].iter().collect::<String>()) && vstart < c.len() {
                let end = value_end(&c, vstart, header);
                if !literal_skip(&c[vstart..end]) {
                    ranges.push(inner(&c, vstart, end));
                }
                i = end.max(i + 1);
                continue;
            }
        }
        i += 1;
    }
    apply(&c, &ranges)
}

/// The end of a value that starts at `at`: the matching quote for a quoted one, else the next space (a header runs to the end of
/// its line or its closing quote).
fn value_end(c: &[char], at: usize, line: bool) -> usize {
    let mut j = at;
    if matches!(c[at], '"' | '\'') {
        let q = c[at];
        j += 1;
        while j < c.len() && c[j] != q {
            j += 1;
        }
        return (j + 1).min(c.len());
    }
    while j < c.len() && !(c[j].is_whitespace() && !line || c[j] == '\n' || line && matches!(c[j], '"' | '\'') || matches!(c[j], ';' | '&' | '|' | ')')) {
        j += 1;
    }
    j
}

/// The range to replace: without the quotes of a quoted value.
fn inner(c: &[char], a: usize, b: usize) -> (usize, usize) {
    if b >= a + 2 && matches!(c[a], '"' | '\'') && c[b - 1] == c[a] {
        (a + 1, b - 1)
    } else if matches!(c[a], '"' | '\'') {
        (a + 1, b)
    } else {
        (a, b)
    }
}

/// Values that are not secret literals: empty, a variable (`$X`, `${X}`, `$(cmd)`), or already masked.
fn literal_skip(v: &[char]) -> bool {
    let s: String = v.iter().collect();
    let t = s.trim_matches(['"', '\'']);
    t.is_empty() || t.starts_with('$') || t.starts_with("***")
}

fn mask_bearer(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let low: Vec<char> = s.to_ascii_lowercase().chars().collect();
    let mut ranges = Vec::new();
    let mut i = 0;
    while i + 7 < c.len() {
        if low[i..].starts_with(&['b', 'e', 'a', 'r', 'e', 'r', ' ']) && (i == 0 || !c[i - 1].is_ascii_alphanumeric()) {
            let end = value_end(&c, i + 7, false);
            if end - (i + 7) >= 8 && !literal_skip(&c[i + 7..end]) {
                ranges.push((i + 7, end));
            }
            i = end.max(i + 1);
        } else {
            i += 1;
        }
    }
    apply(&c, &ranges)
}

fn mask_urls(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut ranges = Vec::new();
    let mut i = 0;
    while i + 3 < c.len() {
        if c[i] == ':' && c[i + 1] == '/' && c[i + 2] == '/' {
            let start = i + 3;
            let mut j = start;
            while j < c.len() && !matches!(c[j], '/' | '?' | '#' | '@' | '"' | '\'' | ' ' | '\n' | '\t') {
                j += 1;
            }
            if j < c.len() && c[j] == '@' {
                if let Some(k) = c[start..j].iter().position(|x| *x == ':') {
                    let (a, b) = (start + k + 1, j);
                    if b > a && !literal_skip(&c[a..b]) {
                        ranges.push((a, b));
                    }
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    apply(&c, &ranges)
}

/// Well-known token shapes, found as whole words of `[A-Za-z0-9_.-]`.
fn shape(w: &str) -> bool {
    let n = w.len();
    let up = |s: &str| w.starts_with(s);
    if up("github_pat_") {
        return n >= 30;
    }
    if ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "glpat-", "hf_", "npm_", "shpat_", "gsk_", "pplx-", "sk_live_", "sk_test_", "rk_live_", "xapp-"].iter().any(|p| up(p)) {
        return n >= 20;
    }
    if up("xoxb-") || up("xoxp-") || up("xoxa-") || up("xoxr-") || up("xoxs-") {
        return n >= 15;
    }
    if up("sk-") {
        return n >= 20;
    }
    if up("AKIA") || up("ASIA") {
        return n >= 20 && w[4..20].bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    }
    if up("AIza") {
        return n >= 35;
    }
    if up("eyJ") {
        return n >= 30 && w.matches('.').count() >= 2;
    }
    false
}

fn mask_shapes(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if name_char(c[i]) {
            let mut j = i;
            while j < c.len() && name_char(c[j]) {
                j += 1;
            }
            let w: String = c[i..j].iter().collect();
            if w.is_ascii() && shape(&w) {
                ranges.push((i, j));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    apply(&c, &ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(n: &str) -> PathBuf {
        // unique per call, so nothing has to be cleaned up first
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let d = std::env::temp_dir().join(format!("codemode-hist-{n}-{}-{t}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn run(cmd: &str, ts: i64) -> Run<'_> {
        Run { ts, cwd: "/work", exit: Some(0), ms: 5, snippet: None, timed_out: false, lang: "bash", cmd }
    }

    #[test]
    fn a_command_is_stored_whole_and_read_back_newest_first() {
        let d = tmp("whole");
        let h = History::new(&d);
        let long = format!("echo {}\nls -la | head\n# {}", "x".repeat(5000), "y".repeat(3000));
        h.add(&run("git status", 1));
        h.add(&run(&long, 2));
        h.add(&Run { snippet: Some("ctest"), exit: None, timed_out: true, ..run("cargo test", 3) });
        let (rows, more) = h.query("", 50, 1).unwrap();
        assert!(!more);
        assert_eq!(rows.iter().map(|r| r["ts"].as_i64().unwrap()).collect::<Vec<_>>(), [3, 2, 1]);
        assert_eq!(rows[1]["cmd"].as_str().unwrap(), long, "no cap on the command");
        assert_eq!((rows[0]["snippet"].clone(), rows[0]["timed_out"].clone(), rows[0]["exit"].clone()), (json!("ctest"), json!(true), Value::Null));
        assert_eq!((rows[2]["cwd"].clone(), rows[2]["exit"].clone(), rows[2]["ms"].clone()), (json!("/work"), json!(0), json!(5)));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(h.live()).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn search_pages_and_regex() {
        let d = tmp("search");
        let h = History::new(&d);
        for i in 1..=7 {
            h.add(&run(&format!("echo run{i}"), i));
        }
        h.add(&run("grep -rn Needle src", 8));
        let (p1, more1) = h.query("", 3, 1).unwrap();
        let (p3, more3) = h.query("", 3, 3).unwrap();
        assert_eq!((p1.len(), more1, p3.len(), more3), (3, true, 2, false));
        assert_eq!(p1[0]["ts"], 8);
        assert_eq!(h.query("needle", 10, 1).unwrap().0.len(), 1, "substring ignores case");
        assert_eq!(h.query("/run[1-3]$/", 10, 1).unwrap().0.len(), 3);
        assert_eq!(h.query("/Needle/", 10, 1).unwrap().0.len(), 1);
        assert_eq!(h.query("/needle/", 10, 1).unwrap().0.len(), 0, "a regex is case sensitive unless it says (?i)");
        assert!(h.query("/(/", 10, 1).unwrap_err().contains("regular expression"));
        assert_eq!(h.query("/work", 10, 1).unwrap().0.len(), 8, "the folder is searched too");
    }

    #[test]
    fn cmd_word_finds_the_runs_that_ran_that_command() {
        let d = tmp("cmdword");
        let h = History::new(&d);
        h.add(&run("echo rg is a word here", 1));
        h.add(&run("git ls-files | xargs rg -n foo", 2));
        h.add(&run("x=$(fd a) && echo ok", 3));
        h.add(&Run { snippet: Some("rgq"), ..run("out=$(rg -n \"$1\")", 4) });
        h.add(&run("ls -la src/rg", 5));
        h.add(&Run { lang: "ts", ..run("await tools.mem0.search({}); new Deno.Command('rg', {})", 6) });
        let ts = |q: &str| h.query(q, 10, 1).unwrap().0.iter().map(|r| r["ts"].as_i64().unwrap()).collect::<Vec<_>>();
        assert_eq!(ts("cmd:rg"), [6, 4, 2], "only runs where rg is a command, not a word in an echo or a folder name; a ts run counts by what it calls");
        assert_eq!(ts("cmd:tools.mem0.search"), [6], "a ts run is in the history and found by what it called");
        let ts_row = h.query("cmd:tools.mem0.search", 10, 1).unwrap().0.remove(0);
        assert_eq!(ts_row["lang"], "ts");
        assert_eq!(ts("cmd:fd"), [3]);
        assert_eq!(ts("cmd:xargs"), [2]);
        assert!(ts("cmd:zzz").is_empty());
        assert_eq!(ts("cmd:").len(), 0, "an empty word matches nothing");
    }

    #[test]
    fn a_full_file_is_moved_aside_and_still_read() {
        let d = tmp("rot");
        let h = History::new(&d);
        h.add(&run("echo first", 1));
        let big = "z".repeat(LIMIT as usize + 10);
        h.add(&run(&format!("echo {big}"), 2));
        h.add(&run("echo third", 3));
        let moved = h.moved();
        assert_eq!(moved.len(), 1, "{moved:?}");
        let (rows, _) = h.query("", 10, 1).unwrap();
        assert_eq!(rows.iter().map(|r| r["ts"].as_i64().unwrap()).collect::<Vec<_>>(), [3, 2, 1], "live file first, then the moved one");
        h.add(&run(&format!("echo {big}"), 4));
        h.add(&run("echo fifth", 5));
        assert_eq!(h.moved().len(), 2, "a second move does not overwrite the first");
        assert_eq!(h.query("", 10, 1).unwrap().0.len(), 5);
    }

    fn fake(parts: &[&str]) -> String {
        parts.concat()
    }

    #[test]
    fn a_token_never_lands_in_the_file() {
        let d = tmp("secret");
        let h = History::new(&d);
        let gh = fake(&["ghp", "_", &"a1B2".repeat(9)]);
        let pat = fake(&["github", "_pat_", &"Q9".repeat(20)]);
        let gl = fake(&["glpat", "-", &"x7".repeat(12)]);
        let sk = fake(&["sk", "-ant-", &"k3".repeat(20)]);
        let aws = fake(&["AKIA", "ABCDEFGH12345678"]);
        let jwt = fake(&["eyJ", "hbGciOiJIUzI1NiJ9", ".", "eyJzdWIiOiIxMjM0NTY3ODkwIn0", ".", "abcdefghijklmnop"]);
        let slack = fake(&["xox", "b-", "1234567890-", "abcdefghijkl"]);
        let plain = fake(&["hunter", "2hunter2"]);
        let url_pw = fake(&["pw", "Z9Z9Z9"]);
        let bearer = fake(&["tok", "en0123456789abcdef"]);
        let pem = fake(&["-----BEGIN ", "RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA1234\n-----END ", "RSA PRIVATE KEY-----"]);
        let cmds = [
            format!("export GITHUB_TOKEN={gh}; curl -H 'Authorization: token {gh}' x"),
            format!("git clone https://oauth2:{url_pw}@gitlab.example.test/a/b.git"),
            format!("curl -H \"Authorization: Bearer {bearer}\" https://api.example.test"),
            format!("curl -H 'X-Api-Key: {plain}' https://api.example.test"),
            format!("mysql --password {plain} -u root; mysql --password={plain}"),
            format!("echo '{{\"password\": \"{plain}\", \"api_key\":\"{plain}\"}}' > c.json"),
            format!("echo {pat} {gl} {sk} {aws} {jwt} {slack}"),
            format!("AWS_SECRET_ACCESS_KEY=\"{plain}\" aws s3 ls"),
            format!("cat <<'E'\n{pem}\nE"),
            format!("curl https://{gh}@github.example.test/x"),
        ];
        for (i, c) in cmds.iter().enumerate() {
            h.add(&run(c, i as i64));
        }
        let raw = fs::read_to_string(h.live()).unwrap();
        for t in [&gh, &pat, &gl, &sk, &aws, &jwt, &slack, &plain, &url_pw, &bearer, "MIIEowIBAAKCAQEA1234"] {
            assert!(!raw.contains(t), "{t} is in the file");
        }
        assert!(raw.contains("***") && raw.contains("[private key]"));
    }

    #[test]
    fn masking_keeps_what_is_not_a_secret() {
        assert_eq!(mask("git commit -m 'fix the token parser' && ls"), "git commit -m 'fix the token parser' && ls");
        assert_eq!(mask("TOKEN=$HOME/x cargo build"), "TOKEN=$HOME/x cargo build", "a variable is not a literal");
        assert_eq!(mask("export API_KEY=\"$(cat k)\""), "export API_KEY=\"$(cat k)\"");
        assert_eq!(mask("git log --author=Ada --format='%an: %s'"), "git log --author=Ada --format='%an: %s'");
        assert_eq!(mask("curl https://example.test/a?b=c"), "curl https://example.test/a?b=c");
        assert_eq!(mask("echo task-force sk-learn ghp_short"), "echo task-force sk-learn ghp_short");
        assert_eq!(mask("ssh user@host 'ls'"), "ssh user@host 'ls'");
        assert_eq!(mask("PASSWORD=abc1 make"), "PASSWORD=*** make");
        let url = ["curl -u u:p https://u:", "pw", "@h/x"].concat();
        assert_eq!(mask(&url), ["curl -u u:p https://u:", "***", "@h/x"].concat());
        // masking twice changes nothing
        let once = mask("A_TOKEN=abc Authorization: Bearer abcdefghijkl");
        assert_eq!(mask(&once), once);
    }

    #[test]
    fn old_runs_are_imported_once_and_marked_partial() {
        let d = tmp("import");
        let audit = d.join("audit.jsonl");
        let long = "find . -name '*.rs' | xargs grep -n 'fn main' | head -20";
        let lines = [
            json!({"server": "codemode", "tool": "run", "ts": 1001, "ms": 30, "out": "exit 0 30 ms …", "args": format!("code={long} cwd=/work lang=bash timeout_s=100")}),
            json!({"server": "codemode", "tool": "run", "ts": 2000, "ms": 7, "out": "exit 3 7 ms …", "args": "code=make all cwd=/other"}),
            json!({"server": "codemode", "tool": "run", "ts": 1500, "ms": 7, "out": "exit 0 7 ms", "args": "code=const x = 1 cwd=/w lang=ts"}),
            json!({"server": "graphify", "tool": "find", "ts": 1001, "args": "x"}),
        ];
        fs::write(&audit, lines.iter().map(|l| l.to_string()).collect::<Vec<_>>().join("\n")).unwrap();
        let old = [
            OldRun { ts: 1000, snippet: None, ms: 30, exit: Some(0), first: long.chars().take(60).collect() },
            OldRun { ts: 1200, snippet: Some("ctest".into()), ms: 9, exit: Some(1), first: "cargo test -p codemode".into() },
        ];
        let h = History::new(&d);
        assert_eq!(h.import(&old, &audit), 3);
        assert_eq!(h.import(&old, &audit), 0, "only once");
        let (rows, _) = h.query("", 10, 1).unwrap();
        assert_eq!(rows.iter().map(|r| r["ts"].as_i64().unwrap()).collect::<Vec<_>>(), [2000, 1200, 1000]);
        assert_eq!(rows[2]["cmd"].as_str().unwrap(), long, "the audit line is longer than the 60 stored characters");
        assert_eq!(rows[2]["cwd"], "/work");
        assert_eq!((rows[0]["cmd"].clone(), rows[0]["exit"].clone(), rows[1]["snippet"].clone()), (json!("make all"), json!(3), json!("ctest")));
        assert!(rows.iter().all(|r| r["partial"] == true && r["src"] == "import"));
        // a new run goes after the imported ones
        h.add(&run("echo new", 9000));
        assert_eq!(h.query("", 1, 1).unwrap().0[0]["cmd"], "echo new");
    }

    #[test]
    fn text_view_shows_the_whole_command() {
        assert_eq!(utc(0), "1970-01-01 00:00:00");
        assert_eq!(utc(1_798_127_370), "2026-12-24 15:49:30");
        let d = tmp("text");
        let h = History::new(&d);
        h.add(&Run { snippet: Some("s"), ..run("echo a\necho b", 1_798_127_370) });
        let (rows, more) = h.query("", 5, 1).unwrap();
        let t = render_text(&rows, 1, more);
        assert!(t.contains("2026-12-24 15:49:30Z  exit 0  5 ms  /work  [snippet s]\n  echo a\n  echo b\n"), "{t}");
        assert_eq!(render_text(&[], 1, false), "no bash runs match");
    }
}
