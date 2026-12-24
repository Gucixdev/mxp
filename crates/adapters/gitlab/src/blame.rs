//! Tool `blame`: who changed these lines, the history of a line range or function, who owns a file, a summary of a
//! file or repository in the spirit of GitLens (authors, last change, age).

use std::collections::HashMap;
use std::path::Path;

use crate::git;
use crate::repo::{tidy, ONE_LINE};
use crate::text::{age, cut_chars, date, line, now, ok_ref, ok_rel};

const ACTIONS: &str = "lines, history, who, summary";

pub fn run(a: &crate::Args) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let file = a.s("file").map(ok_rel).transpose()?;
    let rf = a.s("ref").map(ok_ref).transpose()?;
    let range = a.s("lines").map(range_arg).transpose()?;
    let n = a.n("n").unwrap_or(20).clamp(1, 200);
    let jm = a.s("as") == Some("json");
    match a.s("action").unwrap_or("lines") {
        "lines" => lines(&dir, need(file)?, range.as_deref().unwrap_or("1,40"), rf, jm),
        "history" => history(&dir, need(file)?, range.as_deref(), rf, n, jm),
        "who" if range.is_some() => who_range(&dir, need(file)?, range.as_deref().unwrap_or(""), rf, jm),
        "who" => who(&dir, file, rf, n, jm),
        "summary" => summary(&dir, file, range.as_deref(), rf, jm),
        x => Err(format!("unknown action {x:?}; use {ACTIONS}")),
    }
}

fn need(f: Option<&str>) -> Result<&str, String> {
    f.ok_or_else(|| "this action needs `file`, a path inside the repository".to_string())
}

/// `10`, `10,20`, `10-20` become `a,b`; `:name` (a function) stays.
pub fn range_arg(s: &str) -> Result<String, String> {
    if let Some(f) = s.strip_prefix(':') {
        if f.is_empty() || f.len() > 100 || f.chars().any(|c| c.is_control() || c == '"') {
            return Err("bad function name in `lines`".into());
        }
        return Ok(s.to_string());
    }
    let parts: Vec<&str> = s.split([',', '-']).map(str::trim).collect();
    let num = |x: &str| x.parse::<u32>().ok().filter(|n| *n >= 1);
    match parts.as_slice() {
        [a] => num(a).map(|a| format!("{a},{a}")),
        [a, b] => match (num(a), num(b)) {
            (Some(a), Some(b)) if b >= a => Some(format!("{a},{b}")),
            _ => None,
        },
        _ => None,
    }
    .ok_or_else(|| format!("`lines` is {s:?}; use 10, 10-20 or :function_name"))
}

#[derive(Clone, Debug, Default)]
pub struct Commit {
    pub author: String,
    pub time: i64,
    pub summary: String,
}

#[derive(Debug)]
pub struct Entry {
    pub sha: String,
    pub line: u32,
    pub text: String,
    pub commit: Commit,
}

/// Parses `git blame --porcelain`: the commit's facts come once, with its first line.
pub fn parse_porcelain(raw: &str) -> Vec<Entry> {
    let mut commits: HashMap<String, Commit> = HashMap::new();
    let mut out = Vec::new();
    let mut cur: Option<(String, u32)> = None;
    for l in raw.lines() {
        if let Some(t) = l.strip_prefix('\t') {
            if let Some((sha, n)) = cur.take() {
                let commit = commits.get(&sha).cloned().unwrap_or_default();
                out.push(Entry { sha, line: n, text: t.to_string(), commit });
            }
            continue;
        }
        let mut it = l.split(' ');
        let first = it.next().unwrap_or("");
        if cur.is_none() && first.len() == 40 && first.bytes().all(|b| b.is_ascii_hexdigit()) {
            let fin = it.nth(1).and_then(|x| x.parse().ok()).unwrap_or(0);
            commits.entry(first.to_string()).or_default();
            cur = Some((first.to_string(), fin));
            continue;
        }
        if let Some((sha, _)) = &cur {
            let c = commits.entry(sha.clone()).or_default();
            if let Some(v) = l.strip_prefix("author ") {
                c.author = v.to_string();
            } else if let Some(v) = l.strip_prefix("author-time ") {
                c.time = v.parse().unwrap_or(0);
            } else if let Some(v) = l.strip_prefix("summary ") {
                c.summary = v.to_string();
            }
        }
    }
    out
}

fn blame(dir: &Path, file: &str, range: Option<&str>, rf: Option<&str>) -> Result<Vec<Entry>, String> {
    let mut args = vec!["blame", "--porcelain", "-w", "--no-progress"];
    if let Some(r) = range {
        args.extend(["-L", r]);
    }
    if let Some(r) = rf {
        args.push(r);
    }
    args.extend(["--", file]);
    Ok(parse_porcelain(&git::ok(dir, &args)?))
}

fn who_is(sha: &str, c: &Commit) -> String {
    if sha.bytes().all(|b| b == b'0') { "uncommitted".into() } else { format!("{} {} ({}) {}", &sha[..7], date(c.time), age(now() - c.time), line(&c.author, 40)) }
}

pub fn format_lines(file: &str, e: &[Entry]) -> String {
    const MAX: usize = 200;
    let mut o = vec![format!("{file} lines {}-{}", e.first().map(|x| x.line).unwrap_or(0), e.last().map(|x| x.line).unwrap_or(0))];
    let mut prev = "";
    for x in e.iter().take(MAX) {
        if x.sha != prev {
            let s = if x.sha.bytes().all(|b| b == b'0') { String::new() } else { format!("  {}", line(&x.commit.summary, 90)) };
            o.push(format!("{}{s}", who_is(&x.sha, &x.commit)));
            prev = &x.sha;
        }
        o.push(format!("  {}| {}", x.line, cut_chars(&crate::text::sanitize(&x.text).replace('\t', "  "), 110)));
    }
    if e.len() > MAX {
        o.push(format!("(+{} more lines)", e.len() - MAX));
    }
    o.join("\n")
}

fn lines(dir: &Path, file: &str, range: &str, rf: Option<&str>, jm: bool) -> Result<String, String> {
    let e = blame(dir, file, Some(range), rf)?;
    if jm {
        let t0 = now();
        let rows: Vec<serde_json::Value> = e
            .iter()
            .take(500)
            .map(|x| {
                let un = x.sha.bytes().all(|b| b == b'0');
                serde_json::json!({"line": x.line, "sha": if un { "uncommitted" } else { &x.sha[..7] }, "author": line(&x.commit.author, 60), "date": if un { String::new() } else { date(x.commit.time) }, "age": if un { String::new() } else { age(t0 - x.commit.time) }, "summary": line(&x.commit.summary, 120), "text": cut_chars(&crate::text::sanitize(&x.text), 200)})
            })
            .collect();
        return Ok(serde_json::json!({"view": "blame", "file": file, "lines": rows}).to_string());
    }
    if e.is_empty() {
        return Ok("no lines".into());
    }
    Ok(format_lines(file, &e))
}

/// Who touched a range (a function or lines of one file): lines per author now, and the last commit that changed it.
fn who_range(dir: &Path, file: &str, range: &str, rf: Option<&str>, jm: bool) -> Result<String, String> {
    let e = blame(dir, file, Some(range), rf)?;
    if e.is_empty() {
        return Ok("no lines".into());
    }
    let t = tally(e.iter().map(|x| (x.commit.author.as_str(), "")));
    let l = format!("-L{range}:{file}");
    let mut args = vec!["log", "-1", "-s", "--no-color", "--no-ext-diff", "--format=%h%x1f%as%x1f%an%x1f%s", l.as_str()];
    if let Some(r) = rf {
        args.push(r);
    }
    let last = git::ok(dir, &args).unwrap_or_default();
    let f: Vec<&str> = last.lines().next().unwrap_or("").splitn(4, '\x1f').collect();
    let total = e.len();
    if jm {
        let au: Vec<serde_json::Value> = t.iter().take(15).map(|(n, c, _)| serde_json::json!({"name": n, "lines": c, "percent": c * 100 / total})).collect();
        let lastj = if f.len() == 4 { serde_json::json!({"sha": f[0], "date": f[1], "author": line(f[2], 60), "summary": line(f[3], 120)}) } else { serde_json::Value::Null };
        return Ok(serde_json::json!({"view": "who", "file": file, "lines": range, "total": total, "authors": au, "last": lastj}).to_string());
    }
    let mut o = vec![format!("{file} lines {range}: {total} lines, {} authors", t.len())];
    for (n, c, _) in t.iter().take(15) {
        o.push(format!("{n} {c} ({}%)", c * 100 / total));
    }
    if f.len() == 4 {
        o.push(format!("last change {} {} {}  {}", f[0], f[1], line(f[2], 30), line(f[3], 100)));
    }
    Ok(o.join("\n"))
}

fn history(dir: &Path, file: &str, range: Option<&str>, rf: Option<&str>, n: usize, jm: bool) -> Result<String, String> {
    let ns = format!("-n{n}");
    let l;
    let fmt = if jm { "--format=%H%x1f%as%x1f%an%x1f%s" } else { ONE_LINE };
    let mut args = vec!["log", "--no-color", "--no-ext-diff", "-s", fmt, ns.as_str()];
    match range {
        Some(r) => {
            // `-L start,end:file` or `-L :func:file`
            l = format!("-L{r}:{file}");
            args.push(&l);
            if let Some(r) = rf {
                args.push(r);
            }
        }
        None => {
            args.push("--follow");
            if let Some(r) = rf {
                args.push(r);
            }
            args.extend(["--", file]);
        }
    }
    let o = git::ok(dir, &args)?;
    if jm {
        let rows: Vec<serde_json::Value> = o.lines().filter_map(|l| {
            let f: Vec<&str> = l.splitn(4, '\x1f').collect();
            (f.len() == 4).then(|| serde_json::json!({"sha": f[0], "short": &f[0][..f[0].len().min(7)], "date": f[1], "author": line(f[2], 60), "subject": line(f[3], 160)}))
        }).collect();
        return Ok(serde_json::json!({"view": "history", "file": file, "range": range, "commits": rows}).to_string());
    }
    if o.trim().is_empty() {
        return Ok("no history for that".into());
    }
    Ok(tidy(&o, 160))
}

struct Row {
    author: String,
    date: String,
    time: i64,
    sha: String,
    subject: String,
}

fn rows(dir: &Path, file: Option<&str>, rf: Option<&str>, follow: bool) -> Result<Vec<Row>, String> {
    let mut args = vec!["log", "--no-color", "--no-ext-diff", "-n5000", "--format=%an%x1f%as%x1f%at%x1f%h%x1f%s"];
    if follow && file.is_some() {
        args.push("--follow");
    }
    if let Some(r) = rf {
        args.push(r);
    }
    args.push("--");
    if let Some(f) = file {
        args.push(f);
    }
    let o = git::ok(dir, &args)?;
    Ok(o.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(5, '\x1f').collect();
            (f.len() == 5).then(|| Row { author: f[0].to_string(), date: f[1].to_string(), time: f[2].parse().unwrap_or(0), sha: f[3].to_string(), subject: f[4].to_string() })
        })
        .collect())
}

/// Counts per name, most first: (name, count, newest date).
fn tally<'a>(items: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<(String, usize, String)> {
    let mut m: HashMap<&str, (usize, &str)> = HashMap::new();
    let mut order = Vec::new();
    for (name, d) in items {
        let e = m.entry(name).or_insert_with(|| {
            order.push(name);
            (0, d)
        });
        e.0 += 1;
    }
    let mut v: Vec<(String, usize, String)> = order.into_iter().map(|n| (line(n, 40), m[n].0, m[n].1.to_string())).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v
}

fn who(dir: &Path, file: Option<&str>, rf: Option<&str>, n: usize, jm: bool) -> Result<String, String> {
    let r = rows(dir, file, rf, false)?;
    if r.is_empty() {
        return Ok(if jm { serde_json::json!({"view": "who", "commits": 0, "authors": []}).to_string() } else { "no commits".into() });
    }
    let t = tally(r.iter().map(|x| (x.author.as_str(), x.date.as_str())));
    let total = r.len();
    if jm {
        let a: Vec<serde_json::Value> = t.iter().take(n.min(15)).map(|(name, c, d)| serde_json::json!({"author": name, "commits": c, "percent": c * 100 / total, "last": d})).collect();
        return Ok(serde_json::json!({"view": "who", "file": file, "commits": total, "authors_total": t.len(), "authors": a}).to_string());
    }
    let mut o = vec![format!("{total} commits, {} authors", t.len())];
    for (name, c, d) in t.iter().take(n.min(15)) {
        o.push(format!("{name}  {c} ({}%)  last {d}", c * 100 / total));
    }
    Ok(o.join("\n"))
}

fn summary(dir: &Path, file: Option<&str>, range: Option<&str>, rf: Option<&str>, jm: bool) -> Result<String, String> {
    let t0 = now();
    let r = rows(dir, file, rf, true)?;
    if r.is_empty() {
        return Ok(if jm { serde_json::json!({"view": "summary", "commits": 0}).to_string() } else { "no commits".into() });
    }
    let (first, last) = (r.last().unwrap(), r.first().unwrap());
    let t = tally(r.iter().map(|x| (x.author.as_str(), x.date.as_str())));
    let recent = r.iter().filter(|x| t0 - x.time < 90 * 86400).count();
    if jm {
        let mut j = serde_json::json!({"view": "summary", "file": file, "commits": r.len(), "capped": r.len() == 5000, "authors_total": t.len(),
            "first": {"date": first.date, "age": age(t0 - first.time)}, "last": {"date": last.date, "age": age(t0 - last.time), "sha": last.sha, "author": line(&last.author, 30), "subject": line(&last.subject, 80)},
            "last_90_days": recent, "by_commits": t.iter().take(5).map(|(n, c, _)| serde_json::json!({"author": n, "commits": c, "percent": c * 100 / r.len()})).collect::<Vec<_>>()});
        if let Some(f) = file {
            let e = blame(dir, f, range, rf)?;
            if !e.is_empty() {
                let own = tally(e.iter().map(|x| (x.commit.author.as_str(), "")));
                j["owns"] = serde_json::json!({"lines": e.len(), "range": range, "by": own.iter().take(5).map(|(n, c, _)| serde_json::json!({"author": n, "lines": c, "percent": c * 100 / e.len()})).collect::<Vec<_>>()});
            }
        }
        return Ok(j.to_string());
    }
    let mut o = Vec::new();
    o.push(file.unwrap_or("repository").to_string());
    o.push(format!("commits {}{} by {} authors; first {} ({}), last {} ({}) {} {}: {}", r.len(), if r.len() == 5000 { "+" } else { "" }, t.len(), first.date, age(t0 - first.time), last.date, age(t0 - last.time), last.sha, line(&last.author, 30), line(&last.subject, 80)));
    o.push(format!("last 90 days: {} commits", recent));
    o.push(format!("by commits: {}", t.iter().take(5).map(|(n, c, _)| format!("{n} {c} ({}%)", c * 100 / r.len())).collect::<Vec<_>>().join(", ")));
    if let Some(f) = file {
        let e = blame(dir, f, range, rf)?;
        if !e.is_empty() {
            let own = tally(e.iter().map(|x| (x.commit.author.as_str(), "")));
            let label = range.map(|r| format!("lines {r}")).unwrap_or_else(|| format!("{} lines", e.len()));
            o.push(format!("owns {label}: {}", own.iter().take(5).map(|(n, c, _)| format!("{n} {c} ({}%)", c * 100 / e.len())).collect::<Vec<_>>().join(", ")));
            let newest = e.iter().filter(|x| x.commit.time > 0).max_by_key(|x| x.commit.time);
            let oldest = e.iter().filter(|x| x.commit.time > 0).min_by_key(|x| x.commit.time);
            if let (Some(n), Some(old)) = (newest, oldest) {
                o.push(format!("newest line {} ({}) {}; oldest line {} ({})", date(n.commit.time), age(t0 - n.commit.time), n.sha[..7].to_string() + " " + &line(&n.commit.summary, 60), date(old.commit.time), age(t0 - old.commit.time)));
            }
        }
    }
    Ok(o.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testutil::*;

    fn call(v: serde_json::Value) -> Result<String, String> {
        crate::blame::run(&crate::Args(v.as_object().unwrap()))
    }

    #[test]
    fn ranges() {
        assert_eq!(range_arg("10").unwrap(), "10,10");
        assert_eq!(range_arg("10-20").unwrap(), "10,20");
        assert_eq!(range_arg(":main").unwrap(), ":main");
        assert!(range_arg("20,10").is_err() && range_arg("a").is_err() && range_arg("0").is_err() && range_arg("--x").is_err());
    }

    #[test]
    fn parses_porcelain_with_repeated_commit() {
        let sha = "a".repeat(40);
        let raw = format!("{sha} 1 1 2\nauthor Ann\nauthor-mail <a@x>\nauthor-time 86400\nsummary first one\nfilename f\n\tl1\n{sha} 2 2\n\tl2\n");
        let e = parse_porcelain(&raw);
        assert_eq!(e.len(), 2);
        assert_eq!((e[1].line, e[1].commit.author.as_str(), e[1].commit.time), (2, "Ann", 86400));
        assert_eq!(e[1].text, "l2");
        let s = format_lines("f", &e);
        assert_eq!(s, format!("f lines 1-2\naaaaaaa 1970-01-02 ({}) Ann  first one\n  1| l1\n  2| l2", age(now() - 86400)));
    }

    #[test]
    fn lines_history_who_summary_on_a_real_repo() {
        let d = repo("blame");
        commit(&d, "f.rs", "fn a() {\n    1\n}\nfn b() {\n    2\n}\n", "add a and b");
        sh(&d, &["-c", "user.name=Other Dev", "-c", "user.email=o@example.com", "commit", "-q", "--allow-empty", "-m", "empty"]);
        std::fs::write(d.join("f.rs"), "fn a() {\n    1\n}\nfn b() {\n    22\n}\n").unwrap();
        sh(&d, &["add", "f.rs"]);
        sh(&d, &["-c", "user.name=Other Dev", "-c", "user.email=o@example.com", "commit", "-q", "-m", "change b"]);
        let p = d.to_str().unwrap();
        let l = call(serde_json::json!({"action": "lines", "path": p, "file": "f.rs", "lines": "4-6"})).unwrap();
        assert!(l.starts_with("f.rs lines 4-6"), "{l}");
        assert!(l.contains("Other Dev  change b") && l.contains("  5|     22") && l.contains("Test User  add a and b"), "{l}");
        let h = call(serde_json::json!({"action": "history", "path": p, "file": "f.rs", "lines": ":b"})).unwrap();
        assert_eq!(h.lines().count(), 2, "{h}");
        assert!(h.lines().next().unwrap().ends_with("change b"), "{h}");
        let hf = call(serde_json::json!({"action": "history", "path": p, "file": "f.rs"})).unwrap();
        assert_eq!(hf.lines().count(), 2, "{hf}");
        let w = call(serde_json::json!({"action": "who", "path": p})).unwrap();
        assert!(w.starts_with("3 commits, 2 authors\nOther Dev  2 (66%)"), "{w}");
        let s = call(serde_json::json!({"action": "summary", "path": p, "file": "f.rs"})).unwrap();
        assert!(s.contains("commits 2 by 2 authors") && s.contains("owns 6 lines: Test User 5 (83%), Other Dev 1 (16%)") && s.contains("last 90 days: 2 commits"), "{s}");
        assert!(call(serde_json::json!({"action": "lines", "path": p})).unwrap_err().contains("needs `file`"));
        assert!(call(serde_json::json!({"action": "lines", "path": p, "file": "../x"})).is_err());
        let sr = call(serde_json::json!({"action": "summary", "path": p})).unwrap();
        assert!(sr.starts_with("repository\ncommits 3"), "{sr}");
    }
}
