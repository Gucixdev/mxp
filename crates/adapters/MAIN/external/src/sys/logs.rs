//! `sys logs` and `sys crashes`: what went wrong, in a few lines. The only programs run are `journalctl`,
//! `coredumpctl` and `systemctl --failed`, each with fixed arguments (the caller supplies only a number of days). The
//! journal is read at priority err and above; repeated messages are folded into one line with a count (numbers in
//! them are blanked before comparing), long tokens are replaced by `***`, every message is cut to 140 characters.
//! Core files are never opened, only listed.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Runs a fixed program, at most `secs` seconds, at most 4 MB of output.
fn run(prog: &str, args: &[&str], secs: u64) -> Result<String, String> {
    let mut c = Command::new(prog).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("{prog}: {e}"))?;
    let mut so = c.stdout.take().ok_or("no stdout")?;
    let t = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = (&mut so).take(4 << 20).read_to_end(&mut b);
        b
    });
    let start = Instant::now();
    loop {
        match c.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > Duration::from_secs(secs) => {
                let _ = c.kill();
                let _ = c.wait();
                return Err(format!("{prog} took longer than {secs} s and was stopped"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(String::from_utf8_lossy(&t.join().unwrap_or_default()).into_owned())
}

fn cut(s: &str, n: usize) -> String {
    let t: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let t = hide_tokens(&t);
    if t.chars().count() > n { t.chars().take(n - 1).collect::<String>() + "…" } else { t }
}

/// A run of 24 or more letters, digits, `_`, `-`, `+` or `/` is more likely a key than a word.
fn hide_tokens(s: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.chars().count() >= 24 && run.chars().any(|c| c.is_ascii_digit()) {
            out.push_str("***");
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || "_-+/".contains(c) {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

fn shape(msg: &str) -> String {
    let mut k = String::new();
    let mut digits = false;
    for c in msg.chars().take(160) {
        if c.is_ascii_digit() {
            if !digits {
                k.push('#');
            }
            digits = true;
        } else {
            digits = false;
            k.push(c);
        }
    }
    k
}

fn age(secs: f64) -> String {
    if secs < 90.0 {
        format!("{secs:.0} s")
    } else if secs < 5400.0 {
        format!("{:.0} min", secs / 60.0)
    } else if secs < 129600.0 {
        format!("{:.1} h", secs / 3600.0)
    } else {
        format!("{:.0} d", secs / 86400.0)
    }
}

pub struct Group {
    pub who: String,
    pub msg: String,
    pub n: usize,
    pub last_us: u64,
}

/// `journalctl -o json` lines (one object each) folded into groups, most frequent first.
pub fn group_journal(text: &str) -> (usize, Vec<Group>) {
    let mut by: HashMap<String, Group> = HashMap::new();
    let mut total = 0;
    for l in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        let Some(msg) = v["MESSAGE"].as_str() else { continue };
        total += 1;
        let who = v["SYSLOG_IDENTIFIER"].as_str().or(v["_SYSTEMD_UNIT"].as_str()).unwrap_or("?").to_string();
        let us = v["__REALTIME_TIMESTAMP"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0u64);
        let g = by.entry(format!("{who}\u{1}{}", shape(msg))).or_insert_with(|| Group { who: who.clone(), msg: cut(msg, 140), n: 0, last_us: 0 });
        g.n += 1;
        g.last_us = g.last_us.max(us);
    }
    let mut v: Vec<Group> = by.into_values().collect();
    v.sort_by(|a, b| b.n.cmp(&a.n).then(b.last_us.cmp(&a.last_us)));
    (total, v)
}

pub fn signal(n: i64) -> String {
    match n {
        4 => "SIGILL".into(),
        6 => "SIGABRT".into(),
        7 => "SIGBUS".into(),
        8 => "SIGFPE".into(),
        9 => "SIGKILL".into(),
        11 => "SIGSEGV".into(),
        _ => format!("signal {n}"),
    }
}

/// `coredumpctl list --json=short` grouped by program: (exe, count, last time in µs, signal, a core file is kept).
pub fn group_crashes(text: &str) -> Vec<(String, usize, u64, String, bool)> {
    let Ok(Value::Array(a)) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let mut by: HashMap<String, (usize, u64, String, bool)> = HashMap::new();
    for c in &a {
        let exe = c["exe"].as_str().unwrap_or("?").to_string();
        let e = by.entry(exe).or_insert((0, 0, String::new(), false));
        e.0 += 1;
        let t = c["time"].as_u64().unwrap_or(0);
        if t >= e.1 {
            e.1 = t;
            e.2 = c["sig"].as_i64().map(signal).unwrap_or_default();
        }
        e.3 |= c["corefile"].as_str() == Some("present");
    }
    let mut v: Vec<_> = by.into_iter().map(|(k, v)| (k, v.0, v.1, v.2, v.3)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)));
    v
}

fn now_us() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(0)
}

fn days_arg(days: Option<f64>, default: f64) -> String {
    let d = days.unwrap_or(default).clamp(0.1, 365.0);
    format!("-{}min", (d * 1440.0).round() as u64)
}

pub fn logs(days: Option<f64>) -> Result<String, String> {
    let since = days.map(|d| days_arg(Some(d), 0.0));
    let mut args = vec!["-p", "err", "--no-pager", "-q", "-o", "json", "-n", "3000"];
    let s;
    match &since {
        Some(x) => {
            s = format!("--since={x}");
            args.push(&s);
        }
        None => args.push("-b"),
    }
    let text = run("journalctl", &args, 15)?;
    let (total, groups) = group_journal(&text);
    let mut out = String::new();
    let scope = since.map(|_| format!("last {} days", days.unwrap_or(0.0))).unwrap_or_else(|| "this boot".into());
    let _ = writeln!(out, "journal, errors and worse, {scope}: {total} messages in {} kinds", groups.len());
    let now = now_us();
    for g in groups.iter().take(12) {
        let _ = writeln!(out, "x{:<4} {:<26} {}  (last {} ago)", g.n, cut(&g.who, 26), g.msg, age(now.saturating_sub(g.last_us) as f64 / 1e6));
    }
    if groups.len() > 12 {
        let _ = writeln!(out, "... and {} more kinds", groups.len() - 12);
    }
    out.push_str(&failed_units());
    out.push_str("Read only: the journal at priority err and above, folded and cut; nothing was changed.");
    Ok(out)
}

fn failed_units() -> String {
    match run("systemctl", &["--failed", "--no-legend", "--plain", "--no-pager"], 10) {
        Ok(t) => {
            let u: Vec<&str> = t.lines().filter_map(|l| l.split_whitespace().next()).collect();
            if u.is_empty() { "failed units: none\n".into() } else { format!("failed units: {}\n", u.join(", ")) }
        }
        Err(_) => "failed units: not readable\n".into(),
    }
}

pub fn crashes(days: Option<f64>) -> Result<String, String> {
    let since = format!("--since={}", days_arg(days, 14.0));
    let text = run("coredumpctl", &["list", "--json=short", "--no-pager", &since], 15)?;
    let g = group_crashes(&text);
    let total: usize = g.iter().map(|x| x.1).sum();
    let mut out = String::new();
    let _ = writeln!(out, "crashes, last {} days: {total} in {} programs", days.unwrap_or(14.0), g.len());
    let now = now_us();
    for (exe, n, last, sig, core) in g.iter().take(12) {
        let _ = writeln!(out, "x{n:<3} {sig:<9} {exe}  (last {} ago{})", age(now.saturating_sub(*last) as f64 / 1e6), if *core { ", core file kept" } else { "" });
    }
    out.push_str("Read only: coredumpctl list; no core file was opened.");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_fold_into_one_line() {
        let l = |m: &str, t: u64| format!("{{\"MESSAGE\":\"{m}\",\"SYSLOG_IDENTIFIER\":\"pipewire\",\"__REALTIME_TIMESTAMP\":\"{t}\"}}");
        let text = [l("client 0x5615 error -5 (Input/output error)", 10), l("client 0x9922 error -5 (Input/output error)", 30), l("other failure", 20)].join("\n");
        let (total, g) = group_journal(&text);
        assert_eq!((total, g.len()), (3, 2));
        assert_eq!((g[0].n, g[0].last_us), (2, 30));
        assert!(g[0].msg.contains("Input/output error"));
    }

    #[test]
    fn tokens_are_hidden_and_text_is_cut() {
        let key = format!("sk_{}_{}", "live", "4eC39HqLyjWDarjtT1zdp7dc");
        let s = cut(&format!("auth failed for key {key} at host"), 140);
        assert!(s.contains("***") && !s.contains(&key[8..]), "{s}");
        assert!(cut(&"word ".repeat(100), 140).chars().count() <= 140);
        assert_eq!(cut("a plain-long-hyphenated-word is fine", 140), "a plain-long-hyphenated-word is fine");
    }

    #[test]
    fn crashes_group_by_program() {
        let t = r#"[{"time":3000000,"sig":11,"corefile":"present","exe":"/bin/nnn"},{"time":1000000,"sig":11,"corefile":"missing","exe":"/bin/nnn"},{"time":2000000,"sig":6,"corefile":"missing","exe":"/bin/x"}]"#;
        let g = group_crashes(t);
        assert_eq!((g[0].0.as_str(), g[0].1, g[0].3.as_str(), g[0].4), ("/bin/nnn", 2, "SIGSEGV", true));
        assert_eq!(g[1].3, "SIGABRT");
        assert!(group_crashes("not json").is_empty());
    }

    #[test]
    fn only_fixed_programs_are_run() {
        let src = include_str!("logs.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        for p in ["journalctl", "systemctl", "coredumpctl"] {
            assert!(code.contains(&format!("\"{p}\"")));
        }
        assert_eq!(code.matches("run(\"").count(), 3, "three fixed calls and nothing built from input");
    }
}
