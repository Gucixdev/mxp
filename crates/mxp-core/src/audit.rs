//! The audit trail: one line per call in `audit.jsonl` (mode 0600), with the session, the tool, the arguments and the
//! first line of the answer, both cut short and with secrets hidden (see `activity`). Unlike the 300-call ring it
//! survives a restart, so the dashboard can scroll back through days and across sessions. A file past 8 MB is moved
//! aside as `audit-<ts>.jsonl`; nothing is ever deleted. Reading looks at the live file and the newest moved one.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::Value;

const LIMIT: u64 = 8 << 20;

pub struct Audit {
    dir: PathBuf,
    file: Mutex<Option<File>>,
}

impl Audit {
    pub fn new(dir: &Path) -> Self {
        Self { dir: dir.to_path_buf(), file: Mutex::new(None) }
    }

    fn live(&self) -> PathBuf {
        self.dir.join("audit.jsonl")
    }

    /// A failed write is dropped: the audit never makes a call fail.
    pub fn add(&self, entry: &Value, ts: i64) {
        let mut g = self.file.lock().unwrap();
        if g.as_ref().and_then(|f| f.metadata().ok()).is_some_and(|m| m.len() > LIMIT) {
            *g = None;
            let _ = fs::rename(self.live(), self.dir.join(format!("audit-{ts}.jsonl")));
        }
        if g.is_none() {
            *g = OpenOptions::new().create(true).append(true).mode(0o600).open(self.live()).ok();
        }
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "{entry}");
        }
    }

    fn moved(&self) -> Option<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(&self.dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("audit-") && n.ends_with(".jsonl"))).collect();
        v.sort();
        v.pop()
    }

    /// Newest first: entries with `after` < t < `before` (ms), filtered, at most `limit`. A line that does not parse is
    /// skipped. The files are read from their end in 64 KB blocks, so a poll for what is new touches one block.
    pub fn page(&self, after: i64, before: i64, limit: usize, session: &str, q: &str, only_failed: bool) -> Value {
        let q = q.to_lowercase();
        let mut out = Vec::new();
        for path in [Some(self.live()), self.moved()].into_iter().flatten() {
            for l in RevLines::open(&path) {
                let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
                let t = v["t"].as_i64().unwrap_or(0);
                if t <= after {
                    return Value::Array(out); // older than what the caller has, and so is everything after it
                }
                if t >= before || (only_failed && v["ok"] == true) || (!session.is_empty() && v["session"] != session) {
                    continue;
                }
                if !q.is_empty() && !["tool", "server", "args", "out", "project", "client", "agent"].iter().any(|k| v[*k].as_str().is_some_and(|s| s.to_lowercase().contains(&q))) {
                    continue;
                }
                out.push(v);
                if out.len() >= limit {
                    return Value::Array(out);
                }
            }
        }
        Value::Array(out)
    }
}

/// The lines of a file from the last to the first. Only the blocks that are asked for are read.
struct RevLines {
    f: Option<File>,
    pos: u64,
    head: Vec<u8>,
    lines: Vec<Vec<u8>>,
}

impl RevLines {
    const BLOCK: u64 = 64 << 10;

    fn open(path: &Path) -> Self {
        let f = File::open(path).ok();
        let pos = f.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
        Self { f, pos, head: Vec::new(), lines: Vec::new() }
    }
}

impl Iterator for RevLines {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        use std::io::{Read, Seek, SeekFrom};
        loop {
            if let Some(l) = self.lines.pop() {
                if !l.is_empty() {
                    return Some(String::from_utf8_lossy(&l).into_owned());
                }
                continue;
            }
            if self.pos == 0 {
                let h = std::mem::take(&mut self.head);
                return if h.is_empty() { None } else { Some(String::from_utf8_lossy(&h).into_owned()) };
            }
            let n = self.pos.min(Self::BLOCK);
            self.pos -= n;
            let mut data = vec![0u8; n as usize];
            let f = self.f.as_mut()?;
            if f.seek(SeekFrom::Start(self.pos)).is_err() || f.read_exact(&mut data).is_err() {
                return None;
            }
            data.extend_from_slice(&self.head);
            let mut parts = data.split(|b| *b == b'\n').map(<[u8]>::to_vec);
            self.head = parts.next().unwrap_or_default();
            self.lines = parts.collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mxp-audit-{n}-{}", std::process::id()));
        let _ = fs::create_dir_all(&d);
        d
    }

    #[test]
    fn pages_newest_first_and_filters() {
        let d = tmp("page");
        let a = Audit::new(&d);
        for i in 1..=5 {
            a.add(&json!({"t": i * 1000, "session": if i % 2 == 0 { "7" } else { "8" }, "ok": i != 3, "tool": "x", "args": format!("n={i}"), "out": ""}), i);
        }
        let all = a.page(-1, i64::MAX, 100, "", "", false);
        assert_eq!(all.as_array().unwrap().len(), 5);
        assert_eq!(all[0]["t"], 5000);
        let older = a.page(-1, 3000, 100, "", "", false);
        assert_eq!(older.as_array().unwrap().iter().map(|v| v["t"].as_i64().unwrap()).collect::<Vec<_>>(), vec![2000, 1000]);
        assert_eq!(a.page(-1, i64::MAX, 100, "7", "", false).as_array().unwrap().len(), 2);
        assert_eq!(a.page(-1, i64::MAX, 100, "", "", true).as_array().unwrap().len(), 1);
        assert_eq!(a.page(-1, i64::MAX, 100, "", "N=4", false).as_array().unwrap().len(), 1);
        assert_eq!(a.page(-1, i64::MAX, 2, "", "", false).as_array().unwrap().len(), 2);
        let fresh = a.page(3000, i64::MAX, 100, "", "", false);
        assert_eq!(fresh.as_array().unwrap().iter().map(|v| v["t"].as_i64().unwrap()).collect::<Vec<_>>(), vec![5000, 4000], "after: only what is newer");
        assert_eq!(a.page(5000, i64::MAX, 100, "", "", false).as_array().unwrap().len(), 0, "nothing new is an empty list");
    }

    #[test]
    fn reads_from_the_end_across_blocks() {
        let d = tmp("blocks");
        let a = Audit::new(&d);
        // ~700 KB: many 64 KB blocks, so lines straddle block borders
        for i in 1..=2000 {
            a.add(&json!({"t": i, "pad": "z".repeat(300 + (i as usize % 90))}), i);
        }
        let all = a.page(-1, i64::MAX, 5000, "", "", false);
        let ts: Vec<i64> = all.as_array().unwrap().iter().map(|v| v["t"].as_i64().unwrap()).collect();
        assert_eq!(ts.len(), 2000, "no line lost or cut at a block border");
        assert!(ts.windows(2).all(|w| w[0] == w[1] + 1), "newest first, no gaps");
        let top = a.page(-1, i64::MAX, 3, "", "", false);
        assert_eq!(top[0]["t"], 2000);
    }

    #[test]
    fn file_is_private_and_rotates_without_deleting() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("rot");
        let a = Audit::new(&d);
        a.add(&json!({"t": 1, "pad": "x".repeat(100)}), 1);
        assert_eq!(fs::metadata(a.live()).unwrap().permissions().mode() & 0o777, 0o600);
        // pretend the file is full by writing past the limit
        let big = "y".repeat(LIMIT as usize + 10);
        a.add(&json!({"t": 2, "pad": big}), 2);
        a.add(&json!({"t": 3}), 3);
        assert!(d.join("audit-3.jsonl").exists(), "the full file was moved aside");
        let all = a.page(-1, i64::MAX, 10, "", "", false);
        assert_eq!(all.as_array().unwrap().len(), 3, "live file and the moved one are both read");
    }
}
