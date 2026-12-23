//! The memory store: one SQLite file, FTS5 for finding candidates, a history row for every change.
//! Like mem0: memories are scoped by user_id / agent_id / run_id, carry metadata, and every ADD, UPDATE
//! and DELETE is kept in `history`. Unlike mem0 there is no LLM in here: the calling model extracts the
//! facts and this decides the cheap part (exact duplicate, near duplicate, new) and shows the neighbours.

use std::collections::HashSet;
use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, OptionalExtension, ToSql, params};
use serde_json::{Map, Value, json};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS memories(
  id TEXT PRIMARY KEY, text TEXT NOT NULL, hash TEXT NOT NULL, user_id TEXT, agent_id TEXT, run_id TEXT,
  metadata TEXT NOT NULL DEFAULT '{}', created INTEGER NOT NULL, updated INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS mem_user ON memories(user_id, agent_id, run_id);
CREATE INDEX IF NOT EXISTS mem_hash ON memories(hash);
CREATE VIRTUAL TABLE IF NOT EXISTS mem_fts USING fts5(id UNINDEXED, stems);
CREATE TABLE IF NOT EXISTS history(
  id INTEGER PRIMARY KEY, memory_id TEXT NOT NULL, old_memory TEXT, new_memory TEXT, event TEXT NOT NULL,
  created_at INTEGER NOT NULL, is_deleted INTEGER NOT NULL DEFAULT 0, actor_id TEXT);
CREATE INDEX IF NOT EXISTS hist_mem ON history(memory_id);";

/// Who a memory belongs to. At least one is required, as in mem0.
#[derive(Default, Clone)]
pub struct Scope {
    pub user_id: Option<String>,
    pub agent_id: Option<String>,
    pub run_id: Option<String>,
}

impl Scope {
    pub fn is_empty(&self) -> bool {
        self.user_id.is_none() && self.agent_id.is_none() && self.run_id.is_none()
    }
    fn sql(&self, meta: &Map<String, Value>) -> (String, Vec<String>) {
        let (mut w, mut p) = (String::from("1=1"), Vec::new());
        for (col, v) in [("user_id", &self.user_id), ("agent_id", &self.agent_id), ("run_id", &self.run_id)] {
            if let Some(v) = v {
                w += &format!(" AND m.{col}=?");
                p.push(v.clone());
            }
        }
        for (k, v) in meta {
            w += " AND json_extract(m.metadata, ?)=?";
            p.push(format!("$.\"{}\"", k.replace('"', "")));
            p.push(match v {
                Value::String(s) => s.clone(),
                o => o.to_string(),
            });
        }
        (w, p)
    }
}

pub struct Mem {
    pub id: String,
    pub text: String,
    pub score: f64,
    pub scope: Scope,
    pub metadata: Value,
    pub created: i64,
    pub updated: i64,
}

impl Mem {
    pub fn json(&self) -> Value {
        let mut o = json!({"id": self.id, "memory": self.text, "metadata": self.metadata, "created_at": self.created, "updated_at": self.updated});
        for (k, v) in [("user_id", &self.scope.user_id), ("agent_id", &self.scope.agent_id), ("run_id", &self.scope.run_id)] {
            if let Some(v) = v {
                o[k] = json!(v);
            }
        }
        if self.score > 0.0 {
            o["score"] = json!((self.score * 1000.0).round() / 1000.0);
        }
        o
    }
}

pub struct Store {
    c: Mutex<Connection>,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// 128 random bits as hex (a uuid without dashes).
fn new_id() -> String {
    let mut b = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        b = n.to_le_bytes();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn hash(t: &str) -> String {
    let mut h = 0xcbf29ce484222325u64;
    for x in t.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().bytes() {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// Words of a text, lower case, cut to 6 letters: a cheap stemmer that also folds Polish and English endings.
pub fn stems(t: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    t.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2)
        .map(|w| w.to_lowercase().chars().take(6).collect::<String>())
        .filter(|w| seen.insert(w.clone()))
        .collect()
}

/// Dice overlap of two stem sets, 0..1: the near-duplicate measure.
pub fn dice(a: &[String], b: &[String]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let s: HashSet<&String> = a.iter().collect();
    let k = b.iter().filter(|x| s.contains(x)).count() as f64;
    2.0 * k / (a.len() + b.len()) as f64
}

fn coverage(q: &[String], d: &[String]) -> f64 {
    if q.is_empty() {
        return 0.0;
    }
    let s: HashSet<&String> = d.iter().collect();
    q.iter().filter(|x| s.contains(x)).count() as f64 / q.len() as f64
}

pub enum Event {
    Add,
    Update { old: String },
    None,
}

pub struct Added {
    pub event: Event,
    pub mem: Mem,
    /// Neighbours that are alike but not the same: the model decides if one of them is now wrong.
    pub similar: Vec<Mem>,
}

fn row(r: &rusqlite::Row, score: f64) -> rusqlite::Result<Mem> {
    let meta: String = r.get(5)?;
    Ok(Mem {
        id: r.get(0)?,
        text: r.get(1)?,
        score,
        scope: Scope { user_id: r.get(2)?, agent_id: r.get(3)?, run_id: r.get(4)? },
        metadata: serde_json::from_str(&meta).unwrap_or(json!({})),
        created: r.get(6)?,
        updated: r.get(7)?,
    })
}
const COLS: &str = "m.id,m.text,m.user_id,m.agent_id,m.run_id,m.metadata,m.created,m.updated";

impl Store {
    pub fn open(p: &Path) -> anyhow::Result<Self> {
        let c = Connection::open(p)?;
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=2000;")?;
        c.execute_batch(SCHEMA)?;
        Ok(Self { c: Mutex::new(c) })
    }

    fn log(c: &Connection, id: &str, old: Option<&str>, new: Option<&str>, ev: &str, actor: Option<&str>) -> rusqlite::Result<()> {
        c.execute("INSERT INTO history(memory_id,old_memory,new_memory,event,created_at,is_deleted,actor_id) VALUES(?,?,?,?,?,?,?)", params![id, old, new, ev, now(), (ev == "DELETE") as i64, actor])?;
        Ok(())
    }

    fn fts_put(c: &Connection, id: &str, text: &str) -> rusqlite::Result<()> {
        c.execute("DELETE FROM mem_fts WHERE id=?", [id])?;
        c.execute("INSERT INTO mem_fts(id,stems) VALUES(?,?)", params![id, stems(text).join(" ")])?;
        Ok(())
    }

    /// Candidates by BM25 over the stems, scored by overlap; best first.
    fn near(c: &Connection, text: &str, sc: &Scope, meta: &Map<String, Value>, limit: usize, by_dice: bool) -> anyhow::Result<Vec<Mem>> {
        let q = stems(text);
        if q.is_empty() {
            return Ok(vec![]);
        }
        let m = q.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" OR ");
        let (w, p) = sc.sql(meta);
        let sql = format!("SELECT {COLS} FROM mem_fts f JOIN memories m ON m.id=f.id WHERE mem_fts MATCH ? AND {w} ORDER BY bm25(mem_fts) LIMIT 60");
        let mut args: Vec<&dyn ToSql> = vec![&m];
        args.extend(p.iter().map(|x| x as &dyn ToSql));
        let mut st = c.prepare(&sql)?;
        let mut v: Vec<Mem> = st
            .query_map(args.as_slice(), |r| row(r, 0.0))?
            .filter_map(Result::ok)
            .map(|mut x| {
                let d = stems(&x.text);
                x.score = if by_dice { dice(&q, &d) } else { 0.7 * coverage(&q, &d) + 0.3 * dice(&q, &d) };
                x
            })
            .collect();
        v.sort_by(|a, b| b.score.total_cmp(&a.score));
        v.truncate(limit);
        Ok(v)
    }

    /// Add one fact. `replaces` makes it an explicit UPDATE of that memory. Otherwise: the same text is NONE,
    /// a near duplicate (dice >= `dup`) updates the nearest, anything else is ADD with its neighbours shown.
    pub fn add(&self, text: &str, sc: &Scope, meta: &Map<String, Value>, replaces: Option<&str>, dup: f64, actor: Option<&str>) -> anyhow::Result<Added> {
        let text = text.trim();
        if text.is_empty() {
            anyhow::bail!("empty fact");
        }
        let c = self.c.lock().unwrap();
        let h = hash(text);
        let same: Option<Mem> = {
            let (w, p) = sc.sql(&Map::new());
            let sql = format!("SELECT {COLS} FROM memories m WHERE m.hash=? AND {w} LIMIT 1");
            let mut args: Vec<&dyn ToSql> = vec![&h];
            args.extend(p.iter().map(|x| x as &dyn ToSql));
            c.query_row(&sql, args.as_slice(), |r| row(r, 1.0)).optional()?
        };
        if let Some(m) = same {
            return Ok(Added { event: Event::None, mem: m, similar: vec![] });
        }
        let target = match replaces {
            Some(id) => Some(Self::get_in(&c, id)?.ok_or_else(|| anyhow::anyhow!("no memory {id} to replace"))?),
            None => None,
        };
        let neigh = Self::near(&c, text, sc, &Map::new(), 5, true)?;
        let target = target.or_else(|| neigh.first().filter(|m| m.score >= dup).map(|m| Mem { id: m.id.clone(), text: m.text.clone(), score: m.score, scope: m.scope.clone(), metadata: m.metadata.clone(), created: m.created, updated: m.updated }));
        if let Some(t) = target {
            let mut merged = t.metadata.as_object().cloned().unwrap_or_default();
            merged.extend(meta.clone());
            let t_now = now();
            c.execute("UPDATE memories SET text=?,hash=?,metadata=?,updated=? WHERE id=?", params![text, h, Value::Object(merged.clone()).to_string(), t_now, t.id])?;
            Self::fts_put(&c, &t.id, text)?;
            Self::log(&c, &t.id, Some(&t.text), Some(text), "UPDATE", actor)?;
            let mem = Self::get_in(&c, &t.id)?.unwrap();
            let similar = neigh.into_iter().filter(|m| m.id != t.id && m.score >= 0.3).collect();
            return Ok(Added { event: Event::Update { old: t.text }, mem, similar });
        }
        let id = new_id();
        let t_now = now();
        c.execute(
            "INSERT INTO memories(id,text,hash,user_id,agent_id,run_id,metadata,created,updated) VALUES(?,?,?,?,?,?,?,?,?)",
            params![id, text, h, sc.user_id, sc.agent_id, sc.run_id, Value::Object(meta.clone()).to_string(), t_now, t_now],
        )?;
        Self::fts_put(&c, &id, text)?;
        Self::log(&c, &id, None, Some(text), "ADD", actor)?;
        let mem = Self::get_in(&c, &id)?.unwrap();
        let similar = neigh.into_iter().filter(|m| m.score >= 0.3).collect();
        Ok(Added { event: Event::Add, mem, similar })
    }

    fn get_in(c: &Connection, id: &str) -> anyhow::Result<Option<Mem>> {
        Ok(c.query_row(&format!("SELECT {COLS} FROM memories m WHERE m.id=?"), [id], |r| row(r, 0.0)).optional()?)
    }

    pub fn get(&self, id: &str) -> anyhow::Result<Option<Mem>> {
        Self::get_in(&self.c.lock().unwrap(), id)
    }

    pub fn search(&self, q: &str, sc: &Scope, meta: &Map<String, Value>, top_k: usize, threshold: f64) -> anyhow::Result<Vec<Mem>> {
        let c = self.c.lock().unwrap();
        let mut v = Self::near(&c, q, sc, meta, top_k.max(1), false)?;
        v.retain(|m| m.score >= threshold);
        Ok(v)
    }

    pub fn get_all(&self, sc: &Scope, meta: &Map<String, Value>, top_k: usize) -> anyhow::Result<Vec<Mem>> {
        let c = self.c.lock().unwrap();
        let (w, p) = sc.sql(meta);
        let sql = format!("SELECT {COLS} FROM memories m WHERE {w} ORDER BY m.updated DESC LIMIT {}", top_k.max(1));
        let args: Vec<&dyn ToSql> = p.iter().map(|x| x as &dyn ToSql).collect();
        let mut st = c.prepare(&sql)?;
        Ok(st.query_map(args.as_slice(), |r| row(r, 0.0))?.filter_map(Result::ok).collect())
    }

    pub fn update(&self, id: &str, text: Option<&str>, meta: Option<&Map<String, Value>>, actor: Option<&str>) -> anyhow::Result<Mem> {
        let c = self.c.lock().unwrap();
        let old = Self::get_in(&c, id)?.ok_or_else(|| anyhow::anyhow!("no memory {id}"))?;
        let txt = text.map(str::trim).filter(|t| !t.is_empty()).unwrap_or(&old.text).to_string();
        let mut m = old.metadata.as_object().cloned().unwrap_or_default();
        if let Some(x) = meta {
            m.extend(x.clone());
        }
        c.execute("UPDATE memories SET text=?,hash=?,metadata=?,updated=? WHERE id=?", params![txt, hash(&txt), Value::Object(m).to_string(), now(), id])?;
        Self::fts_put(&c, id, &txt)?;
        Self::log(&c, id, Some(&old.text), Some(&txt), "UPDATE", actor)?;
        Ok(Self::get_in(&c, id)?.unwrap())
    }

    pub fn delete(&self, id: &str, actor: Option<&str>) -> anyhow::Result<()> {
        let c = self.c.lock().unwrap();
        let old = Self::get_in(&c, id)?.ok_or_else(|| anyhow::anyhow!("no memory {id}"))?;
        c.execute("DELETE FROM memories WHERE id=?", [id])?;
        c.execute("DELETE FROM mem_fts WHERE id=?", [id])?;
        Self::log(&c, id, Some(&old.text), None, "DELETE", actor)
            .map_err(Into::into)
    }

    pub fn delete_all(&self, sc: &Scope, actor: Option<&str>) -> anyhow::Result<usize> {
        let ids: Vec<String> = self.get_all(sc, &Map::new(), 1_000_000)?.into_iter().map(|m| m.id).collect();
        for id in &ids {
            self.delete(id, actor)?;
        }
        Ok(ids.len())
    }

    pub fn history(&self, id: &str) -> anyhow::Result<Vec<Value>> {
        let c = self.c.lock().unwrap();
        let mut st = c.prepare("SELECT id,old_memory,new_memory,event,created_at,is_deleted,actor_id FROM history WHERE memory_id=? ORDER BY id")?;
        let v = st
            .query_map([id], |r| {
                Ok(json!({"id": r.get::<_, i64>(0)?, "memory_id": id, "old_memory": r.get::<_, Option<String>>(1)?, "new_memory": r.get::<_, Option<String>>(2)?,
                          "event": r.get::<_, String>(3)?, "created_at": r.get::<_, i64>(4)?, "is_deleted": r.get::<_, i64>(5)? != 0, "actor_id": r.get::<_, Option<String>>(6)?}))
            })?
            .filter_map(Result::ok)
            .collect();
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        let p = std::env::temp_dir().join(format!("mem0-test-{}.db", new_id()));
        Store::open(&p).unwrap()
    }
    fn user(u: &str) -> Scope {
        Scope { user_id: Some(u.into()), ..Default::default() }
    }

    #[test]
    fn add_dedupe_update_history() {
        let s = store();
        let sc = user("ala");
        let none = Map::new();
        let a = s.add("Likes black coffee in the morning", &sc, &none, None, 0.75, None).unwrap();
        assert!(matches!(a.event, Event::Add));
        // same text again: NONE, nothing new stored
        let b = s.add("likes  black coffee in the MORNING", &sc, &none, None, 0.75, None).unwrap();
        assert!(matches!(b.event, Event::None) && b.mem.id == a.mem.id);
        // near duplicate with a new detail: UPDATE of the same memory
        let c = s.add("Likes black coffee in the morning, no sugar", &sc, &none, None, 0.75, None).unwrap();
        assert!(matches!(c.event, Event::Update { .. }) && c.mem.id == a.mem.id, "dice should merge");
        // other topic: ADD, and the neighbour is not the coffee one
        let d = s.add("Works on a Rust gateway for MCP servers", &sc, &none, None, 0.75, None).unwrap();
        assert!(matches!(d.event, Event::Add) && d.mem.id != a.mem.id);
        assert_eq!(s.get_all(&sc, &none, 10).unwrap().len(), 2);
        let h = s.history(&a.mem.id).unwrap();
        assert_eq!(h.iter().map(|x| x["event"].as_str().unwrap()).collect::<Vec<_>>(), ["ADD", "UPDATE"]);
        // another user sees nothing
        assert!(s.search("coffee", &user("ola"), &none, 5, 0.1).unwrap().is_empty());
        let hit = s.search("what coffee does she like", &sc, &none, 5, 0.1).unwrap();
        assert_eq!(hit[0].id, a.mem.id);
    }

    #[test]
    fn explicit_replace_delete_and_metadata() {
        let s = store();
        let sc = user("u");
        let mut m = Map::new();
        m.insert("kind".into(), json!("pref"));
        let a = s.add("Lives in Gdansk", &sc, &m, None, 0.75, None).unwrap();
        // not alike by words, but the model knows it replaces the old fact
        let b = s.add("Moved to Warsaw last month", &sc, &Map::new(), Some(&a.mem.id), 0.75, None).unwrap();
        assert!(matches!(b.event, Event::Update { .. }) && b.mem.id == a.mem.id);
        assert_eq!(b.mem.metadata["kind"], "pref", "metadata is kept on update");
        assert_eq!(s.search("Warsaw", &sc, &m, 5, 0.1).unwrap().len(), 1);
        assert!(s.search("Warsaw", &sc, &Map::from_iter([("kind".to_string(), json!("other"))]), 5, 0.1).unwrap().is_empty());
        s.delete(&a.mem.id, None).unwrap();
        assert!(s.get(&a.mem.id).unwrap().is_none());
        let h = s.history(&a.mem.id).unwrap();
        assert_eq!(h.last().unwrap()["event"], "DELETE");
        assert_eq!(h.last().unwrap()["is_deleted"], true);
    }
}
