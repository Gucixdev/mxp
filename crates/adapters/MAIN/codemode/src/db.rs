//! SQLite store: snippets (with versions), runs, and the commands seen in bash runs.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, OptionalExtension, params};

pub struct Db {
    c: Mutex<Connection>,
}

pub struct Snip {
    pub name: String,
    pub lang: String,
    pub code: String,
    pub about: String,
    pub tags: String,
    pub version: i64,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS snippets(
  name TEXT PRIMARY KEY, lang TEXT NOT NULL, code TEXT NOT NULL, about TEXT NOT NULL DEFAULT '', tags TEXT NOT NULL DEFAULT '',
  hash INTEGER NOT NULL, version INTEGER NOT NULL DEFAULT 1, created INTEGER NOT NULL, updated INTEGER NOT NULL,
  deleted INTEGER NOT NULL DEFAULT 0, runs INTEGER NOT NULL DEFAULT 0, fails INTEGER NOT NULL DEFAULT 0,
  streak INTEGER NOT NULL DEFAULT 0, last_run INTEGER);
CREATE TABLE IF NOT EXISTS snippet_versions(
  name TEXT NOT NULL, version INTEGER NOT NULL, lang TEXT NOT NULL, code TEXT NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY(name, version));
CREATE TABLE IF NOT EXISTS runs(
  id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, lang TEXT NOT NULL, snippet TEXT, ms INTEGER NOT NULL, exit INTEGER, ok INTEGER NOT NULL,
  bytes INTEGER NOT NULL, first TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS cmds(run INTEGER NOT NULL, ts INTEGER NOT NULL, word TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS runs_ts ON runs(ts);
CREATE INDEX IF NOT EXISTS cmds_word ON cmds(word, ts);";

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn fnv(b: &[u8]) -> i64 {
    let mut h = 0xcbf29ce484222325u64;
    for x in b {
        h ^= *x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h as i64
}

/// First word of each command in a bash script: after `|`, `;`, `&&`, `||`, `$(`, backticks and newlines;
/// skips VAR=x prefixes, comments and shell keywords. Approximate: it does not run a real parser.
pub fn command_words(code: &str) -> Vec<String> {
    const KW: &[&str] = &["if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "{", "}", "!", "time", "select", "(", ")"];
    let mut out = Vec::new();
    let mut seg = String::new();
    let flush = |seg: &mut String, out: &mut Vec<String>| {
        for w in seg.split_whitespace() {
            if w.contains('=') && !w.starts_with('=') && w.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') {
                continue;
            }
            let w = w.trim_start_matches(['(', '{', '!']).trim_end_matches([')', '}']).trim_matches(['"', '\'']);
            if w.is_empty() || KW.contains(&w) {
                continue;
            }
            if w.chars().all(|c| c.is_alphanumeric() || "._-/+:@".contains(c)) {
                out.push(w.rsplit('/').next().unwrap_or(w).to_string());
            }
            break;
        }
        seg.clear();
    };
    for line in code.lines() {
        let line = line.trim_start();
        if line.starts_with('#') {
            continue;
        }
        let mut chars = line.chars().peekable();
        let (mut sq, mut dq) = (false, false);
        while let Some(ch) = chars.next() {
            match ch {
                '\'' if !dq => sq = !sq,
                '"' if !sq => dq = !dq,
                '#' if !sq && !dq && seg.ends_with(' ') => break,
                '&' if !sq && !dq && (seg.ends_with('>') || chars.peek() == Some(&'>')) => seg.push(ch), // 2>&1, &>
                '|' | ';' | '`' | '&' if !sq && !dq => flush(&mut seg, &mut out),
                '$' if !sq && chars.peek() == Some(&'(') => {
                    chars.next();
                    flush(&mut seg, &mut out);
                }
                _ => seg.push(ch),
            }
        }
        flush(&mut seg, &mut out);
    }
    out.truncate(40);
    out
}

fn blocks(n: i64, max: i64) -> char {
    const B: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    if n <= 0 || max <= 0 { ' ' } else { B[((n * 8 + max - 1) / max).clamp(1, 8) as usize] }
}

/// Automatic score of a snippet, 0 to 100, from how it is used. None while it has never run.
/// Parts: use (runs, saturating, 35), reliability (share of runs that worked, smoothed so one run is not proof, 0 while the last 3 failed, 30),
/// spread (distinct days it ran on, up to 7, 15), recency (halves about every 3 weeks, 20).
/// Evidence: the sum is scaled by 0.4 + 0.6 * min(days, 3) / 3, so a burst of runs on one day (the author testing it)
/// reaches at most 60% of the sum; three separate days count in full. Use saturates at about 15 runs, not 5.
pub fn code_score(runs: i64, fails: i64, streak: i64, last_run: Option<i64>, days: i64, now: i64) -> Option<(f64, [f64; 4])> {
    if runs <= 0 {
        return None;
    }
    let use_ = 1.0 - (-(runs as f64) / 15.0).exp();
    let rel = if streak >= 3 { 0.0 } else { ((runs - fails).max(0) + 1) as f64 / (runs + 2) as f64 };
    let spread = days.clamp(0, 7) as f64 / 7.0;
    let age = last_run.map(|t| ((now - t).max(0) as f64) / 86400.0).unwrap_or(365.0);
    let rec = (-age / 30.0).exp();
    let evidence = 0.4 + 0.6 * days.clamp(1, 3) as f64 / 3.0;
    Some((100.0 * evidence * (0.35 * use_ + 0.30 * rel + 0.15 * spread + 0.20 * rec), [use_, rel, spread, rec]))
}

/// A score from the code alone (nobody rated the snippet) is capped here: exit codes show it runs, not that it is good.
const AUTO_ONLY_CAP: f64 = 60.0;

/// One number to sort by: the user's rating weighs most, then the code's own score, then the model's.
/// Only the parts that exist count (a snippet with no ratings and no runs has none).
pub fn combined(user: Option<i64>, model: Option<i64>, code: Option<f64>) -> Option<f64> {
    let parts = [(user.map(|x| x as f64 * 20.0), 0.5), (code, 0.3), (model.map(|x| x as f64 * 20.0), 0.2)];
    let (sum, w) = parts.iter().filter_map(|(v, w)| v.map(|v| (v * w, *w))).fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
    let v = sum / w;
    (w > 0.0).then(|| if user.is_none() && model.is_none() { v.min(AUTO_ONLY_CAP) } else { v })
}

impl Db {
    pub fn open(p: &Path) -> anyhow::Result<Self> {
        let c = Connection::open(p)?;
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=2000;")?;
        c.execute_batch(SCHEMA)?;
        for col in ["user_score", "model_score"] {
            if c.prepare(&format!("SELECT {col} FROM snippets LIMIT 0")).is_err() {
                c.execute_batch(&format!("ALTER TABLE snippets ADD COLUMN {col} INTEGER"))?;
            }
        }
        Ok(Self { c: Mutex::new(c) })
    }

    pub fn get_snippet(&self, name: &str) -> Option<Snip> {
        let c = self.c.lock().unwrap();
        c.query_row("SELECT name,lang,code,about,tags,version FROM snippets WHERE name=?1 AND deleted=0", [name], |r| {
            Ok(Snip { name: r.get(0)?, lang: r.get(1)?, code: r.get(2)?, about: r.get(3)?, tags: r.get(4)?, version: r.get(5)? })
        })
        .optional()
        .ok()
        .flatten()
    }

    pub fn save_snippet(&self, name: &str, lang: &str, code: &str, about: &str, tags: &str) -> Result<String, String> {
        if name.is_empty() || name.len() > 64 || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-.".contains(c)) {
            return Err("name: 1-64 chars of a-z 0-9 _ - .".into());
        }
        if lang != "bash" && lang != "ts" {
            return Err("lang must be bash or ts".into());
        }
        let h = fnv(code.as_bytes());
        let mut c = self.c.lock().unwrap();
        let tx = c.transaction().map_err(|e| e.to_string())?;
        let twin: Option<String> = tx.query_row("SELECT name FROM snippets WHERE hash=?1 AND name<>?2 AND deleted=0 LIMIT 1", params![h, name], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
        let cur: Option<(i64, i64, i64)> = tx.query_row("SELECT hash,version,deleted FROM snippets WHERE name=?1", [name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(|e| e.to_string())?;
        let t = now();
        let msg = match cur {
            None => {
                tx.execute("INSERT INTO snippets(name,lang,code,about,tags,hash,version,created,updated) VALUES(?1,?2,?3,?4,?5,?6,1,?7,?7)", params![name, lang, code, about, tags, h, t]).map_err(|e| e.to_string())?;
                tx.execute("INSERT INTO snippet_versions VALUES(?1,1,?2,?3,?4)", params![name, lang, code, t]).map_err(|e| e.to_string())?;
                format!("{name} v1")
            }
            Some((oh, v, del)) if oh == h && del == 0 => {
                if !about.is_empty() || !tags.is_empty() {
                    tx.execute("UPDATE snippets SET about=CASE WHEN ?2<>'' THEN ?2 ELSE about END, tags=CASE WHEN ?3<>'' THEN ?3 ELSE tags END, updated=?4 WHERE name=?1", params![name, about, tags, t]).map_err(|e| e.to_string())?;
                }
                format!("{name} v{v} unchanged")
            }
            Some((_, v, _)) => {
                tx.execute("UPDATE snippets SET lang=?2,code=?3,about=CASE WHEN ?4<>'' THEN ?4 ELSE about END,tags=CASE WHEN ?5<>'' THEN ?5 ELSE tags END,hash=?6,version=?7,updated=?8,deleted=0,streak=0 WHERE name=?1", params![name, lang, code, about, tags, h, v + 1, t]).map_err(|e| e.to_string())?;
                tx.execute("INSERT INTO snippet_versions VALUES(?1,?2,?3,?4,?5)", params![name, v + 1, lang, code, t]).map_err(|e| e.to_string())?;
                format!("{name} v{} (v{v} kept in history)", v + 1)
            }
        };
        tx.commit().map_err(|e| e.to_string())?;
        Ok(match twin {
            Some(o) => format!("{msg}; same code as {o:?}"),
            None => msg,
        })
    }

    /// Rate a snippet 1 to 5. `by` is "user" (what the person said) or "model" (what the model judged after using it).
    pub fn rate(&self, name: &str, by: &str, score: i64) -> Result<String, String> {
        let col = match by {
            "user" => "user_score",
            "model" => "model_score",
            x => return Err(format!("by: user or model, not {x:?} (the code score is computed)")),
        };
        if !(1..=5).contains(&score) {
            return Err("score: 1 to 5".into());
        }
        let c = self.c.lock().unwrap();
        match c.execute(&format!("UPDATE snippets SET {col}=?2 WHERE name=?1 AND deleted=0"), params![name, score]) {
            Ok(0) => Err(format!("no snippet {name:?}")),
            Ok(_) => Ok(format!("{name}: {by} score {score}")),
            Err(e) => Err(e.to_string()),
        }
    }

    /// The three scores of one snippet with the numbers behind the code score.
    pub fn score(&self, name: &str) -> Result<String, String> {
        let c = self.c.lock().unwrap();
        let r: Option<(i64, i64, i64, Option<i64>, i64, Option<i64>, Option<i64>)> = c
            .query_row("SELECT runs,fails,streak,last_run,(SELECT COUNT(DISTINCT date(ts,'unixepoch')) FROM runs WHERE snippet=snippets.name),user_score,model_score FROM snippets WHERE name=?1 AND deleted=0", [name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((runs, fails, streak, last, days, user, model)) = r else { return Err(format!("no snippet {name:?}")) };
        let code = code_score(runs, fails, streak, last, days, now());
        let show = |v: Option<i64>| v.map(|x| format!("{x}/5")).unwrap_or_else(|| "not rated".into());
        let mut s = format!("{name}\nuser  {}\nmodel {}\n", show(user), show(model));
        match &code {
            Some((v, p)) => s += &format!("code  {v:.0}/100: use {:.0}% ({runs} runs), reliability {:.0}% ({fails} failed{}), spread {:.0}% ({days} days), recency {:.0}%\n", p[0] * 100.0, p[1] * 100.0, if streak >= 3 { ", last 3 failed" } else { "" }, p[2] * 100.0, p[3] * 100.0),
            None => s += "code  none yet (never run)\n",
        }
        match combined(user, model, code.map(|c| c.0)) {
            Some(v) => s += &format!("combined {v:.0}/100 (user 50%, code 30%, model 20%, only what exists; capped at 60 while nobody rated it)"),
            None => s += "combined none",
        }
        Ok(s)
    }

    pub fn list_snippets(&self, query: Option<&str>) -> String {
        let c = self.c.lock().unwrap();
        let words: Vec<String> = query.unwrap_or("").split_whitespace().map(|w| format!("%{}%", w.to_lowercase())).collect();
        let mut sql = String::from("SELECT name,lang,about,tags,version,runs,fails,streak,last_run,(SELECT COUNT(DISTINCT date(ts,'unixepoch')) FROM runs WHERE snippet=snippets.name),user_score,model_score FROM snippets WHERE deleted=0");
        for i in 0..words.len() {
            sql += &format!(" AND lower(name||' '||about||' '||tags||' '||code) LIKE ?{}", i + 1);
        }
        sql += " ORDER BY name";
        let Ok(mut st) = c.prepare(&sql) else { return "query failed".into() };
        let rows = st.query_map(rusqlite::params_from_iter(words.iter()), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, i64>(5)?, r.get::<_, i64>(6)?, r.get::<_, i64>(7)?, r.get::<_, Option<i64>>(8)?, r.get::<_, i64>(9)?, r.get::<_, Option<i64>>(10)?, r.get::<_, Option<i64>>(11)?))
        });
        let t = now();
        let mut all = Vec::new();
        if let Ok(rows) = rows {
            for (name, lang, about, tags, v, runs, fails, streak, last, days, user, model) in rows.flatten() {
                let code = code_score(runs, fails, streak, last, days, t).map(|c| c.0);
                all.push((combined(user, model, code), name, lang, about, tags, v, runs, fails, streak, user, model, code));
            }
        }
        all.sort_by(|a, b| b.0.unwrap_or(-1.0).total_cmp(&a.0.unwrap_or(-1.0)).then(a.1.cmp(&b.1)));
        let mut out = String::new();
        let mut n = 0;
        for (comb, name, lang, about, tags, v, runs, fails, streak, user, model, code) in all.into_iter().take(50) {
            n += 1;
            let sc = match comb {
                Some(c) => format!(" score {c:.0} (u {} m {} c {})", user.map(|x| x.to_string()).unwrap_or("-".into()), model.map(|x| x.to_string()).unwrap_or("-".into()), code.map(|x| format!("{x:.0}")).unwrap_or("-".into())),
                None => String::new(),
            };
            out += &format!("{name} [{lang} v{v}] {about}{} runs {runs} fails {fails}{sc}{}\n", if tags.is_empty() { String::new() } else { format!(" #{}", tags.replace(',', " #")) }, if streak >= 3 { "  WARNING: failed the last runs" } else { "" });
        }
        if n == 0 { "no snippets".into() } else { out }
    }

    pub fn history(&self, name: &str, version: Option<i64>) -> Result<String, String> {
        let c = self.c.lock().unwrap();
        if let Some(v) = version {
            return c.query_row("SELECT lang,code FROM snippet_versions WHERE name=?1 AND version=?2", params![name, v], |r| Ok(format!("{name} v{v} ({})\n---\n{}", r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|_| format!("no version {v} of {name:?}"));
        }
        let mut st = c.prepare("SELECT version, strftime('%Y-%m-%d %H:%M', ts,'unixepoch','localtime'), length(code) FROM snippet_versions WHERE name=?1 ORDER BY version DESC").map_err(|e| e.to_string())?;
        let rows: Vec<String> = st.query_map([name], |r| Ok(format!("v{}  {}  {} bytes", r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))).map_err(|e| e.to_string())?.flatten().collect();
        if rows.is_empty() { Err(format!("no snippet {name:?}")) } else { Ok(rows.join("\n")) }
    }

    /// Soft delete: the row and its versions stay, `save` with the same name brings it back.
    pub fn delete_snippet(&self, name: &str) -> Result<String, String> {
        let c = self.c.lock().unwrap();
        match c.execute("UPDATE snippets SET deleted=1 WHERE name=?1 AND deleted=0", [name]) {
            Ok(0) => Err(format!("no snippet {name:?}")),
            Ok(_) => Ok(format!("{name} hidden (versions kept; save the same name to bring it back)")),
            Err(e) => Err(e.to_string()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_run(&self, lang: &str, code: &str, snippet: Option<&str>, ms: u64, exit: Option<i32>, ok: bool, bytes: usize) {
        let mut c = self.c.lock().unwrap();
        let Ok(tx) = c.transaction() else { return };
        let t = now();
        // masked first: the table is read by `stats` and by the import of old runs, and a pasted token must not be in it
        let first: String = crate::history::mask(code).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect();
        let _ = tx.execute("INSERT INTO runs(ts,lang,snippet,ms,exit,ok,bytes,first) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)", params![t, lang, snippet, ms as i64, exit, ok as i64, bytes as i64, first]);
        let id = tx.last_insert_rowid();
        if lang == "bash" {
            for w in command_words(code) {
                let _ = tx.execute("INSERT INTO cmds(run,ts,word) VALUES(?1,?2,?3)", params![id, t, w]);
            }
        }
        if let Some(n) = snippet {
            let _ = tx.execute("UPDATE snippets SET runs=runs+1, fails=fails+?2, streak=CASE WHEN ?2=1 THEN streak+1 ELSE 0 END, last_run=?3 WHERE name=?1", params![n, (!ok) as i64, t]);
        }
        let _ = tx.commit();
    }

    /// Every bash run in the table, oldest first. Only the first 60 characters of the code were ever stored (`first`).
    pub fn old_bash_runs(&self) -> Vec<crate::history::OldRun> {
        let c = self.c.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT ts,snippet,ms,exit,first FROM runs WHERE lang='bash' ORDER BY id") else { return Vec::new() };
        let rows = st.query_map([], |r| Ok(crate::history::OldRun { ts: r.get(0)?, snippet: r.get(1)?, ms: r.get(2)?, exit: r.get(3)?, first: r.get(4)? }));
        rows.map(|r| r.flatten().collect()).unwrap_or_default()
    }

    pub fn stats(&self, view: &str, days: i64, of: Option<&str>) -> Result<String, String> {
        let c = self.c.lock().unwrap();
        let since = now() - days * 86400;
        let e = |x: rusqlite::Error| x.to_string();
        match view {
            "heatmap" => {
                let (from, filt, label) = match of {
                    Some(o) if o.starts_with("cmd:") => ("cmds", "word=?2", format!("command {}", &o[4..])),
                    Some(o) if o.starts_with("snippet:") => ("runs", "snippet=?2", format!("snippet {}", &o[8..])),
                    Some(o) if o == "bash" || o == "ts" => ("runs", "lang=?2", format!("{o} runs")),
                    Some(o) => return Err(format!("of: cmd:NAME, snippet:NAME, bash or ts, not {o:?}")),
                    None => ("runs", "?2=?2", "all runs".into()),
                };
                let arg = of.and_then(|o| o.split_once(':').map(|x| x.1.to_string()).or(Some(o.to_string()))).unwrap_or_default();
                let sql = format!("SELECT CAST(strftime('%w',ts,'unixepoch','localtime') AS INTEGER), CAST(strftime('%H',ts,'unixepoch','localtime') AS INTEGER), COUNT(*) FROM {from} WHERE ts>=?1 AND {filt} GROUP BY 1,2");
                let mut st = c.prepare(&sql).map_err(e)?;
                let mut g = [[0i64; 24]; 7];
                let rows = st.query_map(params![since, arg], |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as usize, r.get::<_, i64>(2)?))).map_err(e)?;
                let (mut max, mut total) = (0, 0);
                for (d, h, n) in rows.flatten() {
                    if d < 7 && h < 24 {
                        g[(d + 6) % 7][h] = n; // Monday first
                        max = max.max(n);
                        total += n;
                    }
                }
                let mut s = format!("{label}, last {days} days (local time), {total} uses, darkest cell = {max}\n     0   3   6   9   12  15  18  21\n");
                for (i, d) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].iter().enumerate() {
                    s += &format!("{d}  ");
                    for h in 0..24 {
                        s.push(blocks(g[i][h], max));
                        s.push(' ');
                    }
                    s += &format!(" {}\n", g[i].iter().sum::<i64>());
                }
                Ok(s)
            }
            "top" => {
                let mut s = String::new();
                let q = |sql: &str, f: &dyn Fn(&rusqlite::Row) -> rusqlite::Result<String>| -> Result<Vec<String>, String> {
                    let mut st = c.prepare(sql).map_err(e)?;
                    let v: Vec<String> = st.query_map([since], |r| f(r)).map_err(e)?.flatten().collect();
                    Ok(v)
                };
                s += "snippets (runs, fails, avg ms):\n";
                for l in q("SELECT snippet,COUNT(*),SUM(1-ok),CAST(AVG(ms) AS INTEGER) FROM runs WHERE ts>=?1 AND snippet IS NOT NULL GROUP BY snippet ORDER BY 2 DESC LIMIT 10", &|r| Ok(format!("  {:<24} {:>4} {:>4} {:>6}", r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)))? {
                    s += &l;
                    s.push('\n');
                }
                s += "commands in bash runs (uses):\n";
                for l in q("SELECT word,COUNT(*) FROM cmds WHERE ts>=?1 GROUP BY word ORDER BY 2 DESC, 1 LIMIT 15", &|r| Ok(format!("  {:<24} {:>4}", r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
                    s += &l;
                    s.push('\n');
                }
                s += "slowest runs:\n";
                for l in q("SELECT strftime('%m-%d %H:%M',ts,'unixepoch','localtime'),lang,ms,COALESCE(snippet,first) FROM runs WHERE ts>=?1 ORDER BY ms DESC LIMIT 5", &|r| Ok(format!("  {}  {:<4} {:>7} ms  {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)))? {
                    s += &l;
                    s.push('\n');
                }
                Ok(s)
            }
            "recent" | "fails" => {
                let cond = if view == "fails" { "AND ok=0" } else { "" };
                let mut st = c.prepare(&format!("SELECT strftime('%m-%d %H:%M',ts,'unixepoch','localtime'),lang,ms,exit,COALESCE(snippet,first) FROM runs WHERE ts>=?1 {cond} ORDER BY ts DESC, id DESC LIMIT 15")).map_err(e)?;
                let v: Vec<String> = st.query_map([since], |r| Ok(format!("{}  {:<4} {:>7} ms  exit {:<4} {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, Option<i64>>(3)?.map(|x| x.to_string()).unwrap_or("-".into()), r.get::<_, String>(4)?))).map_err(e)?.flatten().collect();
                Ok(if v.is_empty() { "no runs".into() } else { v.join("\n") })
            }
            x => Err(format!("view: heatmap | top | recent | fails, not {x:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(command_words("ls -la | grep foo && echo $(date)\n# comment\nFOO=1 git status; if true; then cargo build; fi"), ["ls", "grep", "echo", "date", "git", "true", "cargo"]);
        assert_eq!(command_words("/usr/bin/env python3 x.py"), ["env"]);
        assert_eq!(command_words("echo 'a | b'"), ["echo"]);
        assert_eq!(command_words("git status >/dev/null 2>&1; make &> log & echo done"), ["git", "make", "echo"]);
    }

    #[test]
    fn the_first_line_kept_of_a_run_never_holds_a_secret() {
        let d = Db::open(Path::new(":memory:")).unwrap();
        let t = ["glpat-", "x7Q2", "k9Zp", "A1b2C3d4"].concat();
        d.record_run("bash", &format!("export SLACK_TOKEN={t}; echo ok"), None, 1, Some(0), true, 0);
        let first = d.old_bash_runs().remove(0).first;
        assert!(!first.contains(&t) && first.contains("SLACK_TOKEN=***"), "{first}");
    }

    #[test]
    fn snippets_and_stats() {
        let d = Db::open(Path::new(":memory:")).unwrap();
        assert!(d.save_snippet("Bad Name", "bash", "x", "", "").is_err());
        assert_eq!(d.save_snippet("ls-big", "bash", "ls -S | head", "biggest files", "fs").unwrap(), "ls-big v1");
        assert!(d.save_snippet("ls-big", "bash", "ls -S | head", "", "").unwrap().contains("unchanged"));
        assert!(d.save_snippet("ls-big", "bash", "ls -S | head -3", "", "").unwrap().contains("v2"));
        assert!(d.save_snippet("copy", "bash", "ls -S | head -3", "", "").unwrap().contains("same code as"));
        assert!(d.history("ls-big", Some(1)).unwrap().contains("head\n") || d.history("ls-big", Some(1)).unwrap().ends_with("head"));
        for _ in 0..3 {
            d.record_run("bash", "ls -S | head -3", Some("ls-big"), 5, Some(1), false, 0);
        }
        assert!(d.list_snippets(None).contains("WARNING"));
        assert!(d.list_snippets(Some("biggest")).contains("ls-big"));
        let h = d.stats("heatmap", 30, Some("cmd:ls")).unwrap();
        assert!(h.contains("3 uses"), "{h}");
        assert!(d.stats("top", 30, None).unwrap().contains("ls"));
        d.record_run("ts", "console.log(1)", None, 1, Some(0), true, 1);
        let old = d.old_bash_runs();
        assert_eq!((old.len(), old[0].snippet.as_deref(), old[0].exit), (3, Some("ls-big"), Some(1)), "bash runs only");
        assert!(d.delete_snippet("ls-big").is_ok() && d.get_snippet("ls-big").is_none());
    }

    #[test]
    fn scores() {
        let t = 1_000_000_000;
        assert!(code_score(0, 0, 0, None, 0, t).is_none());
        let used = code_score(20, 0, 0, Some(t - 86400), 7, t).unwrap().0;
        let rare = code_score(1, 0, 0, Some(t - 86400 * 90), 1, t).unwrap().0;
        let broken = code_score(20, 12, 3, Some(t - 86400), 7, t).unwrap().0;
        assert!(used > 85.0 && rare < 35.0 && broken < used - 25.0, "{used} {rare} {broken}");
        let burst = code_score(16, 0, 0, Some(t - 3600), 1, t).unwrap().0;
        assert!(burst < 50.0 && burst < used - 35.0, "16 clean runs on one day must not look proven: {burst}");
        assert_eq!(combined(None, None, Some(88.0)), Some(60.0), "code alone is capped");
        assert_eq!(combined(None, Some(5), Some(88.0)), Some((100.0 * 0.2 + 88.0 * 0.3) / 0.5), "a rating lifts the cap");
        assert_eq!(combined(None, None, None), None);
        assert_eq!(combined(Some(5), None, None), Some(100.0));
        let c = combined(Some(5), Some(1), Some(50.0)).unwrap();
        assert!((c - (100.0 * 0.5 + 50.0 * 0.3 + 20.0 * 0.2)).abs() < 1e-9);
        let d = Db::open(Path::new(":memory:")).unwrap();
        d.save_snippet("a", "bash", "echo a", "first", "").unwrap();
        d.save_snippet("b", "bash", "echo b", "second", "").unwrap();
        assert!(d.rate("a", "code", 3).is_err() && d.rate("a", "user", 9).is_err() && d.rate("zz", "user", 3).is_err());
        d.rate("b", "user", 5).unwrap();
        d.rate("a", "model", 2).unwrap();
        d.record_run("bash", "echo a", Some("a"), 3, Some(0), true, 2);
        let l = d.list_snippets(None);
        assert!(l.lines().next().unwrap().starts_with("b "), "{l}");
        assert!(d.score("b").unwrap().contains("user  5/5") && d.score("a").unwrap().contains("code  "), "{}", d.score("a").unwrap());
    }
}
