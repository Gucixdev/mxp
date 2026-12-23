//! Call log in SQLite, written by one thread so a call never waits for the disk.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub struct Row {
    pub ts: i64,
    pub server: String,
    pub tool: String,
    pub ms: u64,
    pub ok: bool,
    pub bytes: usize,
}

pub struct Stats {
    tx: mpsc::SyncSender<Row>,
    path: PathBuf,
}

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS calls(ts INTEGER NOT NULL, server TEXT NOT NULL, tool TEXT NOT NULL, ms INTEGER NOT NULL, ok INTEGER NOT NULL, bytes INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS calls_ts ON calls(ts);";

impl Stats {
    pub fn open(path: &Path) -> Self {
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        // bounded: if the writer falls behind, rows are dropped, never the call
        let (tx, rx) = mpsc::sync_channel::<Row>(4096);
        let p = path.to_path_buf();
        std::thread::Builder::new()
            .name("mxp-stats".into())
            .spawn(move || {
                let Ok(mut c) = Connection::open(&p) else { return };
                let _ = c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;");
                let _ = c.execute_batch(SCHEMA);
                let mut buf: Vec<Row> = Vec::new();
                loop {
                    match rx.recv_timeout(Duration::from_millis(250)) {
                        Ok(r) => buf.push(r),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            flush(&mut c, &mut buf);
                            return;
                        }
                    }
                    while let Ok(r) = rx.try_recv() {
                        buf.push(r);
                        if buf.len() >= 500 {
                            break;
                        }
                    }
                    flush(&mut c, &mut buf);
                }
            })
            .ok();
        Self { tx, path: path.to_path_buf() }
    }

    pub fn record(&self, r: Row) {
        let _ = self.tx.try_send(r);
    }

    /// Calls per weekday (Monday first) and hour, local time, last 30 days.
    pub fn heatmap(&self) -> Value {
        let mut g = vec![vec![0i64; 24]; 7];
        if let Ok(c) = Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) {
            if let Ok(mut st) = c.prepare("SELECT CAST(strftime('%w',ts,'unixepoch','localtime') AS INTEGER), CAST(strftime('%H',ts,'unixepoch','localtime') AS INTEGER), COUNT(*) FROM calls WHERE ts>=?1 GROUP BY 1,2") {
                if let Ok(rows) = st.query_map(params![now() - 30 * 86400], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))) {
                    for (d, h, n) in rows.flatten() {
                        if (0..7).contains(&d) && (0..24).contains(&h) {
                            g[((d + 6) % 7) as usize][h as usize] = n;
                        }
                    }
                }
            }
        }
        json!(g)
    }

    /// Per server, last 24 h: calls, errors, avg and max ms.
    pub fn summary(&self) -> Value {
        let Ok(c) = Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else { return json!({}) };
        let since = now() - 86400;
        let mut out = serde_json::Map::new();
        let Ok(mut st) = c.prepare("SELECT server, COUNT(*), SUM(1-ok), CAST(AVG(ms) AS INTEGER), MAX(ms) FROM calls WHERE ts>=?1 GROUP BY server") else { return json!({}) };
        let rows = st.query_map(params![since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)));
        if let Ok(rows) = rows {
            for (s, n, e, avg, max) in rows.flatten() {
                out.insert(s, json!({"calls_24h": n, "errors_24h": e, "avg_ms": avg, "max_ms": max}));
            }
        }
        Value::Object(out)
    }
}

fn flush(c: &mut Connection, buf: &mut Vec<Row>) {
    if buf.is_empty() {
        return;
    }
    if let Ok(tx) = c.transaction() {
        if let Ok(mut st) = tx.prepare_cached("INSERT INTO calls(ts,server,tool,ms,ok,bytes) VALUES(?1,?2,?3,?4,?5,?6)") {
            for r in buf.iter() {
                let _ = st.execute(params![r.ts, r.server, r.tool, r.ms as i64, r.ok as i64, r.bytes as i64]);
            }
        }
        let _ = tx.commit();
    }
    buf.clear();
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}
