//! One SQLite file per project (a shard). Nothing is held in memory between calls: a shard is opened
//! when a tool needs it and closed after, so a hundred indexed repos cost nothing while idle.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use rusqlite::{Connection, OpenFlags, hooks::{AuthAction, Authorization}, types::ValueRef};

/// bump when the tables change
/// table layout * 1000 + scanner version: a shard built by an older secret scanner is rebuilt, so it cannot keep a value that the new rules mask
const LAYOUT: i64 = 10 * 1000 + crate::secrets::VERSION;

pub const SCHEMA: &str = "
PRAGMA journal_mode=WAL;
PRAGMA foreign_keys=ON;
CREATE TABLE IF NOT EXISTS meta(k TEXT PRIMARY KEY, v TEXT);
CREATE TABLE IF NOT EXISTS files(
  id INTEGER PRIMARY KEY, path TEXT UNIQUE NOT NULL, lang TEXT, hash TEXT, size INTEGER, lines INTEGER, community INTEGER, mtime INTEGER);
CREATE TABLE IF NOT EXISTS nodes(
  id INTEGER PRIMARY KEY, file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  parent INTEGER, kind TEXT NOT NULL, name TEXT NOT NULL, qname TEXT, line INTEGER, end_line INTEGER, sig TEXT, community INTEGER, doc TEXT);
CREATE INDEX IF NOT EXISTS nodes_name ON nodes(name);
CREATE INDEX IF NOT EXISTS nodes_file ON nodes(file_id, line);
CREATE INDEX IF NOT EXISTS nodes_parent ON nodes(parent);
CREATE TABLE IF NOT EXISTS refs(
  src INTEGER REFERENCES nodes(id) ON DELETE CASCADE, file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  name TEXT NOT NULL, kind TEXT NOT NULL, line INTEGER, method INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS refs_file ON refs(file_id);
CREATE INDEX IF NOT EXISTS refs_name ON refs(name);  -- dead-code and caller lookups by name: a scan per symbol otherwise
CREATE INDEX IF NOT EXISTS refs_src ON refs(src);  -- cascade deletes scan this otherwise: quadratic
CREATE TABLE IF NOT EXISTS members(
  sym INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE, kind TEXT NOT NULL, name TEXT NOT NULL, type TEXT, line INTEGER);
CREATE INDEX IF NOT EXISTS members_sym ON members(sym);
CREATE TABLE IF NOT EXISTS typeuse(
  src INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE, name TEXT NOT NULL, role TEXT NOT NULL, builtin INTEGER NOT NULL, line INTEGER);
CREATE INDEX IF NOT EXISTS typeuse_src ON typeuse(src);
CREATE INDEX IF NOT EXISTS typeuse_name ON typeuse(name);
CREATE TABLE IF NOT EXISTS imports(file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE, target TEXT NOT NULL, line INTEGER, kind TEXT NOT NULL DEFAULT '');
CREATE INDEX IF NOT EXISTS imports_file ON imports(file_id);
CREATE TABLE IF NOT EXISTS edges(
  src INTEGER NOT NULL, dst INTEGER NOT NULL, kind TEXT NOT NULL, conf TEXT NOT NULL, line INTEGER,
  PRIMARY KEY(src, dst, kind)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS edges_dst ON edges(dst, kind);
CREATE TABLE IF NOT EXISTS secrets(file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE, line INTEGER NOT NULL, kind TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS communities(id INTEGER PRIMARY KEY, name TEXT, files INTEGER, nodes INTEGER);
CREATE VIEW IF NOT EXISTS calls AS
  SELECT s.qname AS caller, d.qname AS callee, e.conf AS conf, sf.path AS caller_file, df.path AS callee_file, e.line AS line
  FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst
  JOIN files sf ON sf.id=s.file_id JOIN files df ON df.id=d.file_id WHERE e.kind='calls';
-- every relation with the original graphify\'s confidence label: EXTRACTED (read in the source or resolved to one target), INFERRED (receiver.method() matched by name), AMBIGUOUS (2-3 candidates)
CREATE VIEW IF NOT EXISTS relations AS SELECT r.*, (SELECT v FROM meta WHERE k='commit') AS seen_in FROM (
  SELECT s.qname AS src, CASE WHEN e.kind='calls' AND d.kind IN ('class','struct') THEN 'instantiates' ELSE e.kind END AS rel, d.qname AS dst,
         CASE e.conf WHEN 'name' THEN 'INFERRED' WHEN 'ambiguous' THEN 'AMBIGUOUS' ELSE 'EXTRACTED' END AS confidence,
         sf.path AS src_file, df.path AS dst_file, e.line AS line
  FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst JOIN files sf ON sf.id=s.file_id JOIN files df ON df.id=d.file_id
  UNION ALL
  SELECT p.qname, 'contains', n.qname, 'EXTRACTED', f.path, f.path, n.line FROM nodes n JOIN nodes p ON p.id=n.parent JOIN files f ON f.id=n.file_id WHERE p.kind<>'file'
  UNION ALL
  SELECT p.qname, 'defines', n.qname, 'EXTRACTED', f.path, f.path, n.line FROM nodes n JOIN nodes p ON p.id=n.parent JOIN files f ON f.id=n.file_id WHERE p.kind='file' AND n.kind NOT IN ('note','cite')
  UNION ALL
  SELECT p.qname, 'method', n.qname, 'EXTRACTED', f.path, f.path, n.line FROM nodes n JOIN nodes p ON p.id=n.parent JOIN files f ON f.id=n.file_id WHERE p.kind IN ('class','struct','trait','interface','enum','impl') AND n.kind IN ('fn','method')
  UNION ALL
  SELECT o.qname, 'case_of', o.qname||'::'||m.name, 'EXTRACTED', f.path, f.path, m.line FROM members m JOIN nodes o ON o.id=m.sym JOIN files f ON f.id=o.file_id WHERE m.kind='variant'
  UNION ALL
  SELECT n.qname, 'rationale_for', coalesce((SELECT t.qname FROM nodes t WHERE t.file_id=n.file_id AND t.kind NOT IN ('note','cite','file') AND t.line BETWEEN n.line AND coalesce(n.end_line,n.line)+2 ORDER BY t.line LIMIT 1), p.qname), 'EXTRACTED', f.path, f.path, n.line
  FROM nodes n JOIN nodes p ON p.id=n.parent JOIN files f ON f.id=n.file_id WHERE n.kind='note'
  UNION ALL
  SELECT coalesce((SELECT t.qname FROM nodes t WHERE t.file_id=n.file_id AND t.kind NOT IN ('note','cite','file') AND t.line BETWEEN n.line AND coalesce(n.end_line,n.line)+2 ORDER BY t.line LIMIT 1), p.qname), 'cites', n.qname, 'EXTRACTED', f.path, f.path, n.line
  FROM nodes n JOIN nodes p ON p.id=n.parent JOIN files f ON f.id=n.file_id WHERE n.kind='cite') r;
-- file to file: how many imports, calls and type links go from one file to another (unresolved clashes left out)
CREATE VIEW IF NOT EXISTS file_edges AS
  SELECT sf.path AS src, df.path AS dst, count(*) AS n, sum(e.kind='imports') AS imports, sum(e.kind='calls') AS calls, sum(e.kind IN ('references','extends','implements')) AS types
  FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst JOIN files sf ON sf.id=s.file_id JOIN files df ON df.id=d.file_id
  WHERE s.file_id<>d.file_id AND (e.kind='imports' OR e.conf IN ('local','unique','near')) AND e.kind NOT IN ('inherits','imports_from','re_exports','dynamic_import','includes','mixes_in','embeds','indirect_call') GROUP BY 1,2;
CREATE VIEW IF NOT EXISTS symbols AS
  SELECT n.id, n.kind, n.name, n.qname, f.path AS file, n.line, n.end_line, n.sig, n.community, n.doc
  FROM nodes n JOIN files f ON f.id=n.file_id WHERE n.kind<>'file';
CREATE VIEW IF NOT EXISTS fields AS
  SELECT o.qname AS owner, o.kind AS owner_kind, m.kind, m.name, m.type, f.path AS file, m.line
  FROM members m JOIN nodes o ON o.id=m.sym JOIN files f ON f.id=o.file_id;
CREATE VIEW IF NOT EXISTS typeuses AS
  SELECT o.qname AS user, o.kind AS user_kind, t.name AS type, t.role, t.builtin, f.path AS file, t.line
  FROM typeuse t JOIN nodes o ON o.id=t.src JOIN files f ON f.id=o.file_id;
";

/// tests point every shard at a scratch folder, so no test touches the real data directory
#[cfg(test)]
pub static TEST_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn data_dir() -> PathBuf {
    #[cfg(test)]
    if let Some(d) = TEST_DIR.get() {
        return d.clone();
    }
    if let Some(d) = std::env::var_os("MXP_GRAPH_DIR") {
        return PathBuf::from(d);
    }
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share")
    });
    base.join("mxp/graph")
}

pub fn shard_path(root: &Path) -> PathBuf {
    let h = blake3::hash(root.to_string_lossy().as_bytes()).to_hex();
    let name = root.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "root".into());
    let name: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    data_dir().join(format!("{name}-{}.db", &h[..8]))
}

/// Held by the one process that builds or refreshes a shard; the OS drops it when that process ends, however it ends.
pub struct WriteLock(#[allow(dead_code)] std::fs::File);

/// Take the write lock of a shard, polling for up to `wait`. None: another process still holds it. Two writers on one
/// shard used to fail with "database is locked" as soon as the first one held its transaction longer than the busy
/// timeout, which on a big first index is minutes.
pub fn lock_shard(root: &Path, wait: Duration) -> Result<Option<WriteLock>> {
    use std::fs::{OpenOptions, TryLockError};
    let p = shard_path(root);
    std::fs::create_dir_all(p.parent().unwrap())?;
    let f = OpenOptions::new().create(true).write(true).truncate(false).open(format!("{}.lock", p.display()))?;
    let t0 = Instant::now();
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(Some(WriteLock(f))),
            Err(TryLockError::WouldBlock) if t0.elapsed() < wait => std::thread::sleep(Duration::from_millis(100)),
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

/// When the shard was last indexed (unix seconds); None when it was never finished
pub fn indexed_at(db: &Path) -> Option<i64> {
    if !db.exists() {
        return None;
    }
    open_ro(db).ok()?.query_row("SELECT v FROM meta WHERE k='indexed_at'", [], |r| r.get::<_, String>(0)).ok()?.parse().ok()
}

/// Call with the shard's write lock held (see `lock_shard`).
pub fn open_rw(root: &Path) -> Result<Connection> {
    let p = shard_path(root);
    std::fs::create_dir_all(p.parent().unwrap())?;
    // the shard is a cache of the source tree: when the layout changes, throw it away and rebuild
    if let Ok(old) = Connection::open_with_flags(&p, OpenFlags::SQLITE_OPEN_READ_ONLY) {
        let v: i64 = old.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(0);
        drop(old);
        if v != LAYOUT {
            for ext in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
            }
        }
    }
    let c = Connection::open(&p)?;
    // the timeout first: the pragmas below write, and without it a reader that holds the file for a moment fails them at once
    c.busy_timeout(Duration::from_secs(10))?;
    c.execute_batch(&format!("PRAGMA user_version={LAYOUT};"))?;
    c.execute_batch(SCHEMA)?;
    Ok(c)
}

#[derive(Debug)]
pub struct Project {
    pub root: PathBuf,
    pub db: PathBuf,
}

/// Every shard on disk, with the root it was built from.
pub fn projects() -> Vec<Project> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir(data_dir()) else { return v };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "db")
            && let Ok(c) = Connection::open_with_flags(&p, OpenFlags::SQLITE_OPEN_READ_ONLY)
                && let Ok(r) = c.query_row("SELECT v FROM meta WHERE k='root'", [], |r| r.get::<_, String>(0)) {
                    v.push(Project { root: PathBuf::from(r), db: p });
                }
    }
    v.sort_by(|a, b| a.root.cmp(&b.root));
    v
}

pub fn open_ro(db: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(Duration::from_secs(5))?;
    Ok(c)
}

pub struct Table {
    pub cols: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// more rows existed than were returned
    pub cut: bool,
}

fn cell(v: ValueRef) -> String {
    match v {
        ValueRef::Null => "".into(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(f) => format!("{f:.3}").trim_end_matches('0').trim_end_matches('.').to_string(),
        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
        ValueRef::Blob(b) => format!("<{} bytes>", b.len()),
    }
}

/// Run one SELECT on a read-only connection. The authorizer allows reading and nothing else, a progress
/// handler stops a runaway query after 3 s, and at most `limit` rows come back.
pub fn select(c: &mut Connection, sql: &str, limit: usize) -> Result<Table> {
    let s = sql.trim().trim_end_matches(';').trim();
    let low = s.to_ascii_lowercase();
    if !(low.starts_with("select") || low.starts_with("with") || low.starts_with("values")) {
        bail!("only SELECT (or WITH ... SELECT) is allowed");
    }
    if s.contains(';') {
        bail!("one statement only");
    }
    c.authorizer(Some(|ctx: rusqlite::hooks::AuthContext<'_>| match ctx.action {
        AuthAction::Select | AuthAction::Read { .. } | AuthAction::Recursive => Authorization::Allow,
        AuthAction::Function { function_name } if !function_name.eq_ignore_ascii_case("load_extension") => Authorization::Allow,
        _ => Authorization::Deny,
    }))?;
    let t0 = Instant::now();
    c.progress_handler(2000, Some(move || t0.elapsed() > Duration::from_secs(3)))?;
    let r = (|| {
        let mut st = c.prepare(s)?;
        let cols: Vec<String> = st.column_names().map(|x| x.to_string()).collect();
        let mut rows = st.query([])?;
        let mut out = Vec::new();
        let mut cut = false;
        while let Some(r) = rows.next()? {
            if out.len() >= limit {
                cut = true;
                break;
            }
            out.push((0..cols.len()).map(|i| cell(r.get_ref_unwrap(i))).collect());
        }
        Ok::<_, anyhow::Error>(Table { cols, rows: out, cut })
    })();
    let _ = c.authorizer(None::<fn(rusqlite::hooks::AuthContext<'_>) -> Authorization>);
    let _ = c.progress_handler(0, None::<fn() -> bool>);
    r.map_err(|e| {
        let m = e.to_string();
        if m.contains("interrupted") { anyhow::anyhow!("query stopped after 3 s: add a WHERE or an index-friendly filter") } else { anyhow::anyhow!(m) }
    })
}

fn cut(s: &str, n: usize) -> String {
    let s = s.replace(['\t', '\n', '\r'], " ");
    if s.chars().count() <= n { s } else { s.chars().take(n - 1).collect::<String>() + "…" }
}

/// Compact text for the model: a header line, tab separated rows, no padding, no borders.
/// `budget` is a character budget (about 4 per token); rows past it are dropped and counted.
pub fn render(t: &Table, budget: usize) -> String {
    let mut s = t.cols.join("\t");
    s.push('\n');
    let mut shown = 0;
    for r in &t.rows {
        let line = r.iter().map(|c| cut(c, 110)).collect::<Vec<_>>().join("\t");
        if s.len() + line.len() > budget && shown > 0 {
            break;
        }
        s.push_str(&line);
        s.push('\n');
        shown += 1;
    }
    let dropped = t.rows.len() - shown;
    if t.rows.is_empty() {
        s.push_str("(no rows)\n");
    } else if dropped > 0 || t.cut {
        s.push_str(&format!("({shown} rows shown{}; narrow the query or raise n or chars)\n", if t.cut { ", more exist" } else { "" }));
    }
    s
}
