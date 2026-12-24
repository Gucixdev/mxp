//! `repo action=scan`: what `publish-check` looks for, done here, so a push gate check does not need the script.
//! It reads the working tree (tracked files and untracked ones that are not ignored) and the commits that are not
//! pushed yet (`@{u}..HEAD`, else the newest 2000), and reports `file:line` ids with the kind of the problem. A value
//! is never printed: a secret is named by its kind, an e-mail keeps its first letter and its domain.
//! The ids are the ones `change push` takes in `accept` (`src/a.rs:12`, `commit:0123456`).

use std::path::Path;

use serde_json::{Value, json};

use crate::change::{PLACEHOLDERS, has_word, personal_paths, sensitive_name};
use crate::gate::Finding;
use crate::git;
use crate::text::{find_secret, line};

const MAX_FILE: usize = 1_000_000;
const MAX_FILES: usize = 20_000;
const MAX_FINDINGS: usize = 500;
const MAX_COMMITS: usize = 2000;
/// A line that holds this text was reviewed by its author and is skipped (the same marker `publish-check` honours).
const OK_MARK: &str = "publish-check: ok";

pub struct Report {
    pub files: usize,
    pub skipped: usize,
    pub commits: usize,
    pub range: String,
    pub stopped: bool,
    pub findings: Vec<Finding>,
}

/// Words that mark text written by a model, not by a person. Same list as `publish-check`.
const FILLER: [&str; 21] = [
    "let's ", "certainly", "robust", "seamless", "comprehensive", "leverage", "delve", "it's important to", "note that", "not theater", "not theatre", "honest gap", "documented, not hidden", "documented not hidden", "blazing", "battle-tested", "production-ready", "elegant", "powerful", "game-changer", "cutting-edge",
];
const COMMENT_MARKS: [&str; 8] = ["#", "//", "/*", "*", "--", ";;", "\"\"\"", "<!--"];
/// Key words of an assignment that carries a literal secret (`password = "..."`).
const KEYS: [&str; 5] = ["password", "passwd", "secret", "token", "api_key"];

fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F300..=0x1FAFF | 0x2600..=0x27BF)
}

/// The mark of generated filler in a comment line, if any.
fn filler(l: &str) -> Option<&'static str> {
    let t = l.trim_start();
    let body = COMMENT_MARKS.iter().find_map(|m| t.strip_prefix(m))?;
    if body.chars().any(is_emoji) {
        return Some("emoji");
    }
    let low = body.to_lowercase();
    FILLER.iter().find(|w| low.find(*w).is_some_and(|i| !low[..i].contains(['"', '\''])) ).copied()
}

/// `password = "<literal>"` or `API_KEY: <literal>`: a key word, `=` or `:`, then a literal of 8 or more characters.
/// Values that read as placeholders or references (`$VAR`, `<token>`, `your-key`, `example`, `...`) are not findings.
fn assigned_secret(l: &str) -> Option<&'static str> {
    let low = l.to_lowercase();
    for k in KEYS {
        let mut from = 0;
        while let Some(i) = low[from..].find(k) {
            let at = from + i;
            from = at + k.len();
            let rest = low[from..].trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '-' || c == '"' || c == '\'');
            let rest = rest.trim_start();
            let Some(v) = rest.strip_prefix('=').or_else(|| rest.strip_prefix(':')) else { continue };
            let v = v.trim_start().trim_start_matches(['"', '\'']);
            let lit: String = v.chars().take_while(|c| c.is_ascii_alphanumeric() || "/+_.-".contains(*c)).collect();
            let quoted = low[from..].contains(['"', '\'']);
            let placeholder = ["your", "example", "changeme", "xxxx", "..."].iter().any(|p| v.contains(p)) || v.starts_with(['$', '<', '{', '(']) || lit.starts_with("getenv") || lit.starts_with("environ");
            let mixed = lit.chars().any(|c| c.is_ascii_digit()) && lit.chars().any(|c| c.is_ascii_alphabetic());
            if lit.len() >= 8 && (quoted || mixed) && !placeholder {
                return Some(KEYS.iter().find(|x| **x == k).copied().unwrap_or("secret"));
            }
        }
    }
    None
}

/// a password after `://user:` and before `@host` where the host is not a reserved example host (RFC 2606).
fn url_password(l: &str) -> bool {
    let mut rest = l;
    while let Some(i) = rest.find("://") {
        rest = &rest[i + 3..];
        let end = rest.find(|c: char| c == '/' || c.is_whitespace() || c == '"' || c == '\'').unwrap_or(rest.len());
        let auth = &rest[..end];
        if let Some((cred, host)) = auth.rsplit_once('@') {
            let host = host.to_lowercase();
            let reserved = host == "localhost" || ["example", "example.com", "example.org", "example.net", "invalid", "test"].iter().any(|r| host == *r || host.ends_with(&format!(".{r}")));
            if cred.contains(':') && !cred.starts_with(':') && !cred.ends_with(':') && !reserved && !cred.contains('$') {
                return true;
            }
        }
    }
    false
}

fn mask_name(n: &str) -> String {
    format!("{}***", n.chars().next().map(String::from).unwrap_or_default())
}

pub fn mask_email(e: &str) -> String {
    match e.split_once('@') {
        Some((l, d)) => format!("{}***@{}", l.chars().next().map(String::from).unwrap_or_default(), line(d, 60)),
        None => mask_name(e),
    }
}

/// This machine's login name and home folder name: a public file must not carry them.
fn logins() -> Vec<String> {
    let mut v: Vec<String> = ["USER", "LOGNAME"].iter().filter_map(|k| std::env::var(k).ok()).collect();
    if let Some(h) = std::env::var_os("HOME") {
        if let Some(b) = Path::new(&h).file_name() {
            v.push(b.to_string_lossy().into_owned());
        }
    }
    v.retain(|u| u.len() >= 4 && !PLACEHOLDERS.contains(&u.to_lowercase().as_str()));
    v.sort();
    v.dedup();
    v
}

fn push(r: &mut Report, kind: &str, id: String, text: String) {
    if r.findings.len() >= MAX_FINDINGS {
        r.stopped = true;
        return;
    }
    r.findings.push(Finding { kind: kind.into(), id, text });
}

fn skip_name(f: &str) -> bool {
    f.ends_with(".lock") || f.ends_with(".min.js") || f.ends_with(".svg") || f.contains("/vendor/") || f.contains("/node_modules/") || f.starts_with("vendor/") || f.starts_with("node_modules/")
}

fn scan_tree(dir: &Path, r: &mut Report, who: &[String], email: Option<&str>) -> Result<(), String> {
    let email_low = email.map(str::to_lowercase);
    let list = git::ok(dir, &["ls-files", "-co", "--exclude-standard", "-z"])?;
    let mut files: Vec<&str> = list.split('\0').filter(|s| !s.is_empty()).collect();
    files.sort();
    files.dedup();
    for f in files.into_iter().take(MAX_FILES) {
        if r.stopped {
            break;
        }
        if sensitive_name(f) {
            push(r, "name", f.to_string(), format!("{f} name looks like a key or credential file"));
        }
        let p = dir.join(f);
        let ok = !skip_name(f) && std::fs::symlink_metadata(&p).map(|m| m.is_file() && m.len() as usize <= MAX_FILE).unwrap_or(false);
        let Some(bytes) = ok.then(|| std::fs::read(&p).ok()).flatten().filter(|b| !b[..b.len().min(8000)].contains(&0)) else {
            r.skipped += 1;
            continue;
        };
        r.files += 1;
        let text = String::from_utf8_lossy(&bytes);
        for (i, l) in text.lines().enumerate() {
            if l.contains(OK_MARK) {
                continue;
            }
            let id = format!("{f}:{}", i + 1);
            if let Some(k) = find_secret(l) {
                push(r, "secret", id.clone(), format!("{id} contains a {k}"));
            } else if let Some(k) = assigned_secret(l) {
                push(r, "secret", id.clone(), format!("{id} assigns a literal value to {k}"));
            } else if url_password(l) {
                push(r, "secret", id.clone(), format!("{id} has a password in a URL"));
            }
            for n in personal_paths(l) {
                push(r, "path", id.clone(), format!("{id} personal path with the name {}", mask_name(&n)));
            }
            if who.iter().any(|u| has_word(l, u)) {
                push(r, "identity", id.clone(), format!("{id} holds the login name of this machine"));
            }
            if email_low.as_deref().is_some_and(|e| l.to_lowercase().contains(e)) {
                push(r, "identity", id.clone(), format!("{id} holds this repository's commit e-mail"));
            }
            if let Some(w) = filler(l) {
                push(r, "filler", id.clone(), format!("{id} comment with the mark of generated text ({})", w.trim()));
            }
        }
    }
    Ok(())
}

fn scan_commits(dir: &Path, r: &mut Report, who: &[String]) -> Result<(), String> {
    let has_up = git::run(dir, &["rev-parse", "--verify", "-q", "@{u}"])?.ok;
    if !git::run(dir, &["rev-parse", "--verify", "-q", "HEAD"])?.ok {
        r.range = "no commits".into();
        return Ok(());
    }
    let range = if has_up { "@{u}..HEAD" } else { "HEAD" };
    r.range = if has_up { range.to_string() } else { format!("no upstream: the newest {MAX_COMMITS} commits") };
    let max = format!("--max-count={MAX_COMMITS}");
    let o = git::ok(dir, &["log", "--no-color", "--no-ext-diff", &max, "--format=%H%x1f%ae%x1f%ce%x1f%an%x1f%cn%x1f%B%x1e", range, "--"])?;
    for rec in o.split('\x1e').map(|s| s.trim_start_matches('\n')).filter(|s| !s.trim().is_empty()) {
        let f: Vec<&str> = rec.splitn(6, '\x1f').collect();
        if f.len() < 6 {
            continue;
        }
        r.commits += 1;
        let (sha, ae, ce, an, cn, msg) = (f[0], f[1].trim(), f[2].trim(), f[3], f[4], f[5]);
        let id = format!("commit:{}", &sha[..sha.len().min(7)]);
        let bad = |e: &str| !e.to_lowercase().contains("noreply");
        if bad(ae) || bad(ce) {
            let who_is = if ae == ce { format!("author and committer e-mail {}", mask_email(ae)) } else if bad(ae) && bad(ce) { format!("author e-mail {} and committer e-mail {}", mask_email(ae), mask_email(ce)) } else if bad(ae) { format!("author e-mail {}", mask_email(ae)) } else { format!("committer e-mail {}", mask_email(ce)) };
            push(r, "commit", id.clone(), format!("{id} {who_is} is not a noreply address"));
        }
        if who.iter().any(|u| [an, cn, msg].iter().any(|t| has_word(t, u))) {
            push(r, "commit", id.clone(), format!("{id} author name, committer name or message holds the login name of this machine"));
        }
        if let Some((n, k)) = crate::text::find_secret_line(msg) {
            push(r, "secret", id.clone(), format!("{id} message line {n} contains a {k}"));
        }
    }
    // secrets in the lines the unpushed commits added, also when a later commit took them out again
    if r.commits > 0 {
        let d = git::ok(dir, &["log", "-p", "-U0", "--no-color", "--no-ext-diff", "--no-textconv", &max, "--format=%x1e%H", range, "--"])?;
        let (mut sha, mut file, mut ln) = (String::new(), String::new(), 0usize);
        for l in d.lines() {
            if let Some(h) = l.strip_prefix('\x1e') {
                sha = h.chars().take(7).collect();
            } else if let Some(f) = l.strip_prefix("+++ b/") {
                file = f.to_string();
            } else if let Some(h) = l.strip_prefix("@@ ") {
                ln = h.split(' ').find(|x| x.starts_with('+')).and_then(|x| x[1..].split(',').next()).and_then(|x| x.parse().ok()).unwrap_or(1);
            } else if let Some(t) = l.strip_prefix('+') {
                if !l.starts_with("+++") && !t.contains(OK_MARK) && !skip_name(&file) {
                    if let Some(k) = find_secret(t) {
                        let id = format!("commit:{sha}:{file}:{ln}");
                        push(r, "secret", id.clone(), format!("{id} added a line with a {k}"));
                    }
                }
                ln += 1;
            }
        }
    }
    Ok(())
}

pub fn scan(dir: &Path) -> Result<Report, String> {
    let mut r = Report { files: 0, skipped: 0, commits: 0, range: String::new(), stopped: false, findings: Vec::new() };
    let who = logins();
    let email = git::run(dir, &["config", "--get", "user.email"]).ok().filter(|o| o.ok).map(|o| o.text.trim().to_string()).filter(|e| e.contains('@'));
    scan_tree(dir, &mut r, &who, email.as_deref())?;
    scan_commits(dir, &mut r, &who)?;
    let order = |k: &str| ["secret", "name", "identity", "path", "filler", "commit"].iter().position(|x| *x == k).unwrap_or(9);
    r.findings.sort_by(|a, b| order(&a.kind).cmp(&order(&b.kind)).then_with(|| a.id.cmp(&b.id)));
    r.findings.dedup_by(|a, b| a.kind == b.kind && a.id == b.id && a.text == b.text);
    Ok(r)
}

pub fn view(dir: &Path, limit: usize, page: usize, jm: bool) -> Result<String, String> {
    let r = scan(dir)?;
    let total = r.findings.len();
    let from = (page - 1).saturating_mul(limit);
    let shown: Vec<&Finding> = r.findings.iter().skip(from).take(limit).collect();
    let more = total > from + shown.len();
    let what = format!("{} files read, {} not read (binary, over 1 MB, lock or vendored), {} unpushed commits ({})", r.files, r.skipped, r.commits, r.range);
    if jm {
        let rows: Vec<Value> = shown.iter().map(|f| json!({"kind": f.kind, "id": f.id, "text": f.text})).collect();
        let head = json!({"view": "scan", "clean": total == 0, "files": r.files, "skipped": r.skipped, "commits": r.commits, "range": r.range, "total": total, "stopped_at_cap": r.stopped, "page": page, "limit": limit, "next_page": more.then_some(page + 1)});
        return Ok(crate::audit::fit(head, "findings", rows));
    }
    if total == 0 {
        return Ok(format!("clean: {what}\nchecked: secret shapes, key files, personal paths, login name, commit e-mail, generated-text marks in comments"));
    }
    let mut o = vec![format!("{total} finding(s){}: {what}", if r.stopped { format!(" (stopped at {MAX_FINDINGS})") } else { String::new() })];
    if shown.is_empty() {
        o.push(format!("nothing on page {page}: page 1 to {}", total.div_ceil(limit)));
    }
    for f in &shown {
        o.push(format!("{:<9} {}", f.kind, f.text));
    }
    if more {
        o.push(format!("[cut: {} of {total} shown; page={} for the rest]", shown.len(), page + 1));
    }
    o.push("a reviewed false positive is passed to `change push` by id: accept=[\"<id>\"] and reason".into());
    Ok(o.join("\n"))
}
