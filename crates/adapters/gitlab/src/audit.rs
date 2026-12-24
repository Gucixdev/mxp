//! `repo action=audit`: a read-only view over `audit.jsonl` in the state folder, newest first, paged. The file is
//! written by `gate::audit` (one JSON line per write call, dry runs included). Every string is masked again on the
//! way out, so a line written by an older build never shows a secret-shaped value.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{Value, json};

use crate::text::{cut_chars, date, line, state_dir};

/// The newest 4 MB of the file are read; older lines are not shown (the answer says so).
const TAIL: u64 = 4 * 1024 * 1024;
/// A JSON answer is cut by the server at 4000 bytes, which would break it; rows are dropped from the end to stay below.
pub const JSON_BUDGET: usize = 3600;

/// Drops rows from the end until the JSON of `head` plus the rows fits `JSON_BUDGET`; returns the JSON text.
pub fn fit(mut head: Value, key: &str, mut rows: Vec<Value>) -> String {
    let mut omitted = 0usize;
    loop {
        head[key] = Value::Array(rows.clone());
        let s = head.to_string();
        if s.len() <= JSON_BUDGET || rows.len() <= 1 {
            if omitted > 0 {
                head["omitted"] = json!(omitted);
                head["hint"] = json!("the rows did not fit one answer: ask for a smaller limit");
                return head.to_string();
            }
            return s;
        }
        rows.pop();
        omitted += 1;
    }
}

fn read_tail(file: &Path) -> Result<(Vec<String>, bool), String> {
    let mut f = match std::fs::File::open(file) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), false)),
        Err(e) => return Err(format!("cannot read the audit log: {e}")),
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(TAIL);
    f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    f.take(TAIL).read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw);
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0); // the first line is probably cut in the middle
    }
    Ok((lines, start > 0))
}

fn canon(p: &str, cache: &mut HashMap<String, String>) -> String {
    cache.entry(p.to_string()).or_insert_with(|| std::fs::canonicalize(p).map(|c| c.display().to_string()).unwrap_or_else(|_| p.to_string())).clone()
}

fn ids(e: &Value, k: &str) -> Vec<String> {
    e.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).take(5).map(|s| cut_chars(&line(s, 200), 80)).collect()).unwrap_or_default()
}

fn time(ts: i64) -> String {
    format!("{} {:02}:{:02}", date(ts), ts.rem_euclid(86400) / 3600, ts.rem_euclid(3600) / 60)
}

/// Other scalar fields worth one short phrase (`remote=origin cmd=...`); the full line stays in the file.
fn detail(e: &Value) -> String {
    const KEYS: [&str; 18] = ["remote", "old", "new", "onto", "commit", "hunk", "file", "take", "restored", "to", "backup", "stash", "kind", "cmd", "good", "bad", "net", "timeout"];
    let mut o = Vec::new();
    for k in KEYS {
        let s = match e.get(k) {
            Some(Value::String(s)) if !s.is_empty() && (k == "old" || k == "new") => s.chars().take(7).collect(),
            Some(Value::String(s)) if !s.is_empty() => line(s, 60),
            Some(Value::Number(n)) => n.to_string(),
            Some(Value::Bool(b)) => b.to_string(),
            _ => continue,
        };
        o.push(format!("{k}={}", cut_chars(&s, 60)));
    }
    o.join(" ")
}

/// One audit line as a row of the view. `blocked` is always a boolean (a push writes a boolean, the others a list of
/// finding ids); the ids, at most five, are in `blocked_ids`.
fn row(e: &Value) -> Value {
    let text = |k: &str, max: usize| e.get(k).and_then(Value::as_str).map(|s| line(s, max)).filter(|s| !s.is_empty());
    let ts = e.get("ts").and_then(Value::as_i64).unwrap_or(0);
    let (blocked, blocked_ids) = match e.get("blocked") {
        Some(Value::Bool(b)) => (*b, Vec::new()),
        Some(Value::Array(a)) => (!a.is_empty(), ids(e, "blocked")),
        _ => (false, Vec::new()),
    };
    json!({
        "ts": ts,
        "time": time(ts),
        "action": text("action", 40).unwrap_or_default(),
        "repo": text("repo", 120).unwrap_or_default(),
        "dry_run": e.get("dry_run").and_then(Value::as_bool).unwrap_or(false),
        "blocked": blocked,
        "blocked_ids": blocked_ids,
        "branch": text("branch", 80),
        "reason": text("reason", 160),
        "old": text("old", 40),
        "new": text("new", 40),
        "accepted": ids(e, "accepted"),
        "detail": detail(e),
    })
}

fn text_row(r: &Value) -> String {
    let s = |k: &str| r[k].as_str().unwrap_or("");
    let mut o = format!("{} {:<11} {}", s("time"), s("action"), if r["dry_run"] == true { "dry " } else { "done" });
    if r["blocked"] == true {
        o.push_str(&format!(" BLOCKED{}", if r["blocked_ids"].as_array().is_some_and(|a| !a.is_empty()) { format!("({})", r["blocked_ids"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(",")).unwrap_or_default()) } else { String::new() }));
    }
    if let Some(a) = r["accepted"].as_array().filter(|a| !a.is_empty()) {
        o.push_str(&format!(" accepted({})", a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(",")));
    }
    if let Some(b) = r["branch"].as_str() {
        o.push_str(&format!(" {b}"));
    }
    o.push_str(&format!("  {}", s("repo")));
    if let Some(x) = r["reason"].as_str() {
        o.push_str(&format!("  reason: {}", cut_chars(x, 100)));
    }
    if !s("detail").is_empty() {
        o.push_str(&format!("  {}", s("detail")));
    }
    o
}

/// `path` keeps only the lines of that repository; without it every repository is listed.
pub fn view(path: Option<&str>, limit: usize, page: usize, jm: bool) -> Result<String, String> {
    let (lines, truncated) = read_tail(&state_dir().join("audit.jsonl"))?;
    let mut cache = HashMap::new();
    let want = path.map(|p| canon(p, &mut cache));
    let mut rows: Vec<Value> = Vec::new();
    for l in lines.iter().rev() {
        let Ok(mut e) = serde_json::from_str::<Value>(l) else { continue };
        if !e.is_object() {
            continue;
        }
        crate::gate::mask(&mut e);
        if let Some(w) = &want {
            let r = e.get("repo").and_then(Value::as_str).unwrap_or("").to_string();
            if canon(&r, &mut cache) != *w {
                continue;
            }
        }
        rows.push(row(&e));
    }
    let total = rows.len();
    let from = (page - 1).saturating_mul(limit);
    let shown: Vec<Value> = rows.into_iter().skip(from).take(limit).collect();
    let more = total > from + shown.len();
    if jm {
        let head = json!({"view": "audit", "total": total, "page": page, "limit": limit, "next_page": more.then_some(page + 1), "older_not_read": truncated});
        return Ok(fit(head, "entries", shown));
    }
    if total == 0 {
        return Ok(if want.is_some() { "no audit lines for this repository".into() } else { "no audit lines yet".into() });
    }
    if shown.is_empty() {
        return Ok(format!("no audit lines on page {page}: there are {total} (page 1 to {})", total.div_ceil(limit)));
    }
    let mut o: Vec<String> = shown.iter().map(text_row).collect();
    if more {
        o.push(format!("[cut: {} of {total} shown, newest first; page={} for older ones]", shown.len(), page + 1));
    }
    if truncated && !more {
        o.push("[the file is larger than 4 MB: only the newest part was read]".into());
    }
    Ok(o.join("\n"))
}
