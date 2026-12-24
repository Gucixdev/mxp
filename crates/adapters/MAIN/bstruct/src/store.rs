//! The record store: one SQLite file. Every save of changed text is a new version (old ones stay and can be
//! read), FTS5 indexes only the current version of each record, ratings are rows of their own.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, OptionalExtension, params};

use crate::doc;

pub const KINDS: [&str; 4] = ["skill", "playbook", "hook", "eval"];
const MAX_BODY: usize = 200_000;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS recs(
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, version INTEGER NOT NULL, kind TEXT NOT NULL,
  about TEXT NOT NULL, tags TEXT NOT NULL, requires TEXT NOT NULL, priority INTEGER NOT NULL,
  body TEXT NOT NULL, hash TEXT NOT NULL, deleted INTEGER NOT NULL DEFAULT 0,
  ts TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')), UNIQUE(name, version));
CREATE INDEX IF NOT EXISTS recs_name ON recs(name);
CREATE VIRTUAL TABLE IF NOT EXISTS rec_fts USING fts5(name, about, tags, body, tokenize='porter unicode61');
CREATE TABLE IF NOT EXISTS rates(
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, score INTEGER NOT NULL, note TEXT NOT NULL, who TEXT NOT NULL,
  ts TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')));
CREATE INDEX IF NOT EXISTS rates_name ON rates(name);";

#[derive(Clone, Debug)]
pub struct Rec {
    pub name: String,
    pub version: i64,
    pub kind: String,
    pub about: String,
    pub tags: String,
    pub requires: String,
    pub priority: i64,
    pub body: String,
    pub ts: String,
    pub deleted: bool,
}

pub struct New {
    pub name: String,
    pub kind: String,
    pub about: String,
    pub tags: String,
    pub requires: String,
    pub priority: i64,
    pub body: String,
}

pub struct Hit {
    pub rec: Rec,
    pub avg: Option<f64>,
    pub votes: i64,
}

pub struct Store {
    c: Mutex<Connection>,
}

const COLS: &str = "name, version, kind, about, tags, requires, priority, body, ts, deleted";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Rec> {
    Ok(Rec { name: r.get(0)?, version: r.get(1)?, kind: r.get(2)?, about: r.get(3)?, tags: r.get(4)?, requires: r.get(5)?, priority: r.get(6)?, body: r.get(7)?, ts: r.get(8)?, deleted: r.get::<_, i64>(9)? != 0 })
}

/// Letters, digits and `- _ . : /`, starting with a letter or digit.
pub fn good_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 80 && n.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) && n.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:/".contains(c)) && !n.contains("..")
}

/// FTS5 query from free words: each word in quotes with a prefix star, so no word can be read as syntax.
fn fts_query(q: &str, any: bool) -> Option<String> {
    let w: Vec<String> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"*")).collect();
    if w.is_empty() { None } else { Some(w.join(if any { " OR " } else { " " })) }
}

impl Store {
    pub fn open(p: &Path) -> anyhow::Result<Self> {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        let c = Connection::open(p)?;
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=2000;")?;
        c.execute_batch(SCHEMA)?;
        Ok(Self { c: Mutex::new(c) })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.c.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Saves a record. Returns the version and whether anything changed (the same text again is not a new version).
    pub fn put(&self, n: New) -> Result<(i64, bool), String> {
        if !good_name(&n.name) {
            return Err("name: letters, digits and - _ . : / only, at most 80, starting with a letter or digit".into());
        }
        if !KINDS.contains(&n.kind.as_str()) {
            return Err(format!("kind must be one of {}", KINDS.join(", ")));
        }
        if n.body.trim().is_empty() || n.body.len() > MAX_BODY {
            return Err(format!("body must be 1..{MAX_BODY} bytes"));
        }
        let h = doc::hash(&[&n.kind, &n.about, &n.tags, &n.requires, &n.priority.to_string(), &n.body]);
        let mut c = self.conn();
        let tx = c.transaction().map_err(|e| e.to_string())?;
        let cur: Option<(i64, i64, String, i64)> = tx
            .query_row("SELECT id, version, hash, deleted FROM recs WHERE name=? ORDER BY version DESC LIMIT 1", [&n.name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some((_, v, ch, 0)) = &cur {
            if *ch == h {
                return Ok((*v, false));
            }
        }
        let version = cur.as_ref().map(|c| c.1 + 1).unwrap_or(1);
        tx.execute("INSERT INTO recs(name,version,kind,about,tags,requires,priority,body,hash) VALUES(?,?,?,?,?,?,?,?,?)", params![n.name, version, n.kind, n.about, n.tags, n.requires, n.priority, n.body, h]).map_err(|e| e.to_string())?;
        let id = tx.last_insert_rowid();
        if let Some((old, ..)) = cur {
            tx.execute("DELETE FROM rec_fts WHERE rowid=?", [old]).map_err(|e| e.to_string())?;
        }
        tx.execute("INSERT INTO rec_fts(rowid,name,about,tags,body) VALUES(?,?,?,?,?)", params![id, n.name.replace(['-', '_', '.', ':', '/'], " "), n.about, n.tags, n.body]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok((version, true))
    }

    /// The current version (or a given one). A deleted record is not current.
    pub fn get(&self, name: &str, version: Option<i64>) -> Option<Rec> {
        let c = self.conn();
        match version {
            Some(v) => c.query_row(&format!("SELECT {COLS} FROM recs WHERE name=? AND version=?"), params![name, v], row).optional().ok().flatten(),
            None => c.query_row(&format!("SELECT {COLS} FROM recs WHERE name=? ORDER BY version DESC LIMIT 1"), [name], row).optional().ok().flatten().filter(|r| !r.deleted),
        }
    }

    /// Records named `name/...`: the parts of a skill that were imported from its references folder.
    pub fn children(&self, name: &str) -> Vec<(String, String)> {
        let c = self.conn();
        let Ok(mut s) = c.prepare("SELECT r.name, r.about FROM recs r WHERE r.deleted=0 AND r.name LIKE ? ESCAPE '\\' AND r.version=(SELECT max(version) FROM recs WHERE name=r.name) ORDER BY r.name") else { return vec![] };
        let pat = format!("{}/%", name.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        s.query_map([pat], |r| Ok((r.get(0)?, r.get(1)?))).map(|i| i.flatten().collect()).unwrap_or_default()
    }

    pub fn exists(&self, name: &str) -> bool {
        self.get(name, None).is_some()
    }

    pub fn versions(&self, name: &str) -> Vec<(i64, String, usize, bool)> {
        let c = self.conn();
        let Ok(mut s) = c.prepare("SELECT version, ts, length(body), deleted FROM recs WHERE name=? ORDER BY version") else { return vec![] };
        s.query_map([name], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as usize, r.get::<_, i64>(3)? != 0))).map(|i| i.flatten().collect()).unwrap_or_default()
    }

    /// Takes the record out of search and `get`; every version stays and can be read with `version`.
    pub fn delete(&self, name: &str) -> Result<(), String> {
        let cur = self.get(name, None).ok_or_else(|| format!("no record {name}"))?;
        let mut c = self.conn();
        let tx = c.transaction().map_err(|e| e.to_string())?;
        let id: i64 = tx.query_row("SELECT id FROM recs WHERE name=? AND version=?", params![name, cur.version], |r| r.get(0)).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM rec_fts WHERE rowid=?", [id]).map_err(|e| e.to_string())?;
        tx.execute("INSERT INTO recs(name,version,kind,about,tags,requires,priority,body,hash,deleted) SELECT name,?,kind,about,tags,requires,priority,body,hash,1 FROM recs WHERE id=?", params![cur.version + 1, id]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn rate(&self, name: &str, score: i64, note: &str, who: &str) -> Result<(), String> {
        if !(1..=5).contains(&score) {
            return Err("score is 1..5".into());
        }
        if !self.exists(name) {
            return Err(format!("no record {name}"));
        }
        self.conn().execute("INSERT INTO rates(name,score,note,who) VALUES(?,?,?,?)", params![name, score, note, who]).map(|_| ()).map_err(|e| e.to_string())
    }

    pub fn rating(&self, name: &str) -> (Option<f64>, i64) {
        self.conn().query_row("SELECT avg(score), count(*) FROM rates WHERE name=?", [name], |r| Ok((r.get::<_, Option<f64>>(0)?, r.get(1)?))).unwrap_or((None, 0))
    }

    pub fn notes(&self, name: &str, n: usize) -> Vec<(i64, String, String)> {
        let c = self.conn();
        let Ok(mut s) = c.prepare("SELECT score, who, note FROM rates WHERE name=? AND note<>'' ORDER BY id DESC LIMIT ?") else { return vec![] };
        s.query_map(params![name, n as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|i| i.flatten().collect()).unwrap_or_default()
    }

    /// With words: BM25 over name, about, tags, body (weights 10, 5, 3, 1), all words first, any word if that finds nothing;
    /// a record rated above 3 moves up, below 3 down. Without words: by priority, then name.
    pub fn find(&self, query: &str, kind: Option<&str>, tag: Option<&str>, limit: usize) -> Vec<Hit> {
        let tag = tag.map(|t| t.trim_start_matches('#').to_lowercase());
        let keep = |r: &Rec| kind.is_none_or(|k| r.kind == k) && tag.as_ref().is_none_or(|t| r.tags.split(' ').any(|x| x.eq_ignore_ascii_case(t)));
        let mut hits: Vec<(f64, Rec)> = Vec::new();
        {
            let c = self.conn();
            let cols: String = COLS.split(", ").map(|x| format!("r.{x}")).collect::<Vec<_>>().join(", ");
            for any in [false, true] {
                let Some(q) = fts_query(query, any) else { break };
                let sql = format!("SELECT {cols}, bm25(rec_fts, 10.0, 5.0, 3.0, 1.0) FROM rec_fts JOIN recs r ON r.id=rec_fts.rowid WHERE rec_fts MATCH ? ORDER BY 11 LIMIT 200");
                if let Ok(mut s) = c.prepare(&sql) {
                    if let Ok(it) = s.query_map([q], |r| Ok((r.get::<_, f64>(10)?, row(r)?))) {
                        hits = it.flatten().filter(|(_, r)| keep(r)).collect();
                    }
                }
                if !hits.is_empty() {
                    break;
                }
            }
            if fts_query(query, false).is_none() {
                let sql = format!("SELECT {cols}, 0.0 FROM recs r WHERE r.deleted=0 AND r.version=(SELECT max(version) FROM recs WHERE name=r.name) ORDER BY r.priority, r.name");
                if let Ok(mut s) = c.prepare(&sql) {
                    if let Ok(it) = s.query_map([], |r| Ok((r.get::<_, f64>(10)?, row(r)?))) {
                        hits = it.flatten().filter(|(_, r)| keep(r)).collect();
                    }
                }
            }
        }
        let mut out: Vec<(f64, Hit)> = hits
            .into_iter()
            .map(|(b, rec)| {
                let (avg, votes) = self.rating(&rec.name);
                let adj = avg.map(|a| (a - 3.0) * 0.5).unwrap_or(0.0);
                (b - adj, Hit { rec, avg, votes })
            })
            .collect();
        out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.rec.priority.cmp(&b.1.rec.priority)));
        out.into_iter().take(limit).map(|x| x.1).collect()
    }

    pub fn count(&self) -> i64 {
        self.conn().query_row("SELECT count(*) FROM recs r WHERE r.deleted=0 AND r.version=(SELECT max(version) FROM recs WHERE name=r.name)", [], |r| r.get(0)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Store {
        Store::open(Path::new(":memory:")).unwrap()
    }
    fn rec(name: &str, about: &str, body: &str) -> New {
        New { name: name.into(), kind: "skill".into(), about: about.into(), tags: "dev rust".into(), requires: String::new(), priority: 1, body: body.into() }
    }

    #[test]
    fn same_text_is_not_a_new_version_and_changed_text_is() {
        let s = mem();
        assert_eq!(s.put(rec("a", "x", "one")).unwrap(), (1, true));
        assert_eq!(s.put(rec("a", "x", "one")).unwrap(), (1, false));
        assert_eq!(s.put(rec("a", "x", "two")).unwrap(), (2, true));
        assert_eq!(s.get("a", None).unwrap().body, "two");
        assert_eq!(s.get("a", Some(1)).unwrap().body, "one");
        assert_eq!(s.versions("a").len(), 2);
    }

    #[test]
    fn bad_input_is_refused() {
        let s = mem();
        assert!(s.put(rec("../x", "", "b")).is_err());
        assert!(s.put(rec("ok", "", "  ")).is_err());
        let mut n = rec("ok", "", "b");
        n.kind = "poem".into();
        assert!(s.put(n).is_err());
        assert!(s.rate("ok", 3, "", "me").is_err(), "no such record");
    }

    #[test]
    fn find_ranks_name_over_body_and_old_text_is_not_found() {
        let s = mem();
        s.put(rec("borrow-checker", "lifetimes", "ownership rules")).unwrap();
        s.put(rec("notes", "misc", "the borrow checker is mentioned once here")).unwrap();
        let h = s.find("borrow", None, None, 5);
        assert_eq!(h.iter().map(|h| h.rec.name.as_str()).collect::<Vec<_>>(), ["borrow-checker", "notes"]);
        s.put(rec("notes", "misc", "something else now")).unwrap();
        assert_eq!(s.find("mentioned", None, None, 5).len(), 0, "the old version is not indexed");
        assert_eq!(s.find("something", None, None, 5).len(), 1);
    }

    #[test]
    fn find_without_words_lists_by_priority_and_filters() {
        let s = mem();
        let mut a = rec("zeta", "", "b");
        a.priority = 0;
        s.put(a).unwrap();
        s.put(rec("alpha", "", "b")).unwrap();
        let mut h = rec("hook1", "", "b");
        h.kind = "hook".into();
        h.tags = "git".into();
        s.put(h).unwrap();
        let names = |v: Vec<Hit>| v.into_iter().map(|h| h.rec.name).collect::<Vec<_>>();
        assert_eq!(names(s.find("", None, None, 9)), ["zeta", "alpha", "hook1"]);
        assert_eq!(names(s.find("", Some("hook"), None, 9)), ["hook1"]);
        assert_eq!(names(s.find("", None, Some("#git"), 9)), ["hook1"]);
    }

    #[test]
    fn any_word_is_the_fallback_and_syntax_in_words_is_harmless() {
        let s = mem();
        s.put(rec("one", "", "alpha beta")).unwrap();
        assert_eq!(s.find("alpha gamma", None, None, 5).len(), 1);
        assert_eq!(s.find("\"alpha\" AND (", None, None, 5).len(), 1);
    }

    #[test]
    fn ratings_move_a_record_and_delete_hides_it() {
        let s = mem();
        s.put(rec("good", "same words", "same words")).unwrap();
        s.put(rec("poor", "same words", "same words")).unwrap();
        s.rate("poor", 1, "wrong advice", "model").unwrap();
        s.rate("good", 5, "", "user").unwrap();
        let h = s.find("same words", None, None, 5);
        assert_eq!(h[0].rec.name, "good");
        assert_eq!(s.rating("poor"), (Some(1.0), 1));
        assert_eq!(s.notes("poor", 3)[0].2, "wrong advice");
        s.delete("poor").unwrap();
        assert!(s.get("poor", None).is_none() && s.get("poor", Some(1)).is_some());
        assert_eq!(s.find("same words", None, None, 5).len(), 1);
        assert_eq!(s.put(rec("poor", "x", "back")).unwrap().1, true);
        assert_eq!(s.count(), 2);
    }
}
