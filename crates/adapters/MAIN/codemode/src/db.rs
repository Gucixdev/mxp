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

pub(crate) fn fnv(b: &[u8]) -> i64 {
    let mut h = 0xcbf29ce484222325u64;
    for x in b {
        h ^= *x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h as i64
}

/// Words that run the command after them (`xargs rg`, `timeout 5 fd`): both are recorded.
const WRAPPERS: &[&str] = &["xargs", "env", "timeout", "nice", "nohup", "command", "exec", "sudo", "stdbuf", "ionice", "time"];
/// Flags of a wrapper that take a value in the next word (`nice -n 5`, `xargs -I {}`).
const FLAG_VALUE: &[&str] = &["-n", "-I", "-P", "-d", "-L", "-s", "-E", "-u", "-g", "-k", "-C"];
const KW: &[&str] = &["if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "{", "}", "!", "select", "(", ")"];

/// Words of a segment, split on blanks outside quotes (the quote characters stay in the word).
fn split_words(seg: &str) -> Vec<String> {
    let (mut out, mut cur, mut q) = (Vec::new(), String::new(), None::<char>);
    for c in seg.chars() {
        match (q, c) {
            (None, '\'' | '"') => {
                q = Some(c);
                cur.push(c);
            }
            (Some(x), _) if x == c => {
                q = None;
                cur.push(c);
            }
            (None, c) if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn is_assign(w: &str) -> bool {
    w.contains('=') && !w.starts_with('=') && w.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
}

/// The command words of one segment (between `|`, `;`, `&&`, `$(` ...): the command and the wrappers in front of it.
fn segment_words(seg: &str, out: &mut Vec<String>) {
    let mut wrapped = false;
    let (mut skip, mut timeout_left) = (false, false);
    let toks = split_words(seg);
    for (i, tok) in toks.iter().enumerate() {
        if is_assign(tok) {
            continue;
        }
        let w = tok.trim_start_matches(['(', '{', '!']).trim_end_matches([')', '}']).trim_matches(['"', '\'']);
        if std::mem::take(&mut skip) || w.is_empty() || KW.contains(&w) {
            continue;
        }
        if wrapped {
            if w.starts_with('-') {
                skip = FLAG_VALUE.contains(&w);
                continue;
            }
            if timeout_left && w.starts_with(|c: char| c.is_ascii_digit()) {
                timeout_left = false;
                continue;
            }
        }
        let base = w.rsplit('/').next().unwrap_or(w);
        let ok = !w.ends_with('/') && !base.starts_with('-') && !base.chars().all(|c| c.is_ascii_digit()) && !base.is_empty() && base.chars().all(|c| c.is_alphanumeric() || "._-+:@".contains(c));
        if !ok {
            return;
        }
        out.push(base.to_string());
        if base == "mx" {
            // `mx server.tool '{json}'`: the tool called is a word of its own, `mx:server.tool`
            if let Some(t) = toks.get(i + 1).map(|t| t.trim_matches(['"', '\''])) {
                if t.contains('.') && !t.starts_with('.') && !t.ends_with('.') && t.chars().all(|c| c.is_alphanumeric() || "._-".contains(c)) {
                    out.push(format!("mx:{t}"));
                }
            }
        }
        if !WRAPPERS.contains(&base) {
            return;
        }
        wrapped = true;
        timeout_left = base == "timeout";
    }
}

/// The delimiter of a heredoc that starts at `chars[i..]` (which begins with `<<`, not `<<<`): the word and whether `<<-` strips tabs.
fn heredoc_start(chars: &[char], i: usize) -> Option<(String, bool, usize)> {
    let mut j = i + 2;
    let dash = chars.get(j) == Some(&'-');
    if dash {
        j += 1;
    }
    while chars.get(j).is_some_and(|c| *c == ' ' || *c == '\t') {
        j += 1;
    }
    let q = chars.get(j).copied().filter(|c| *c == '\'' || *c == '"');
    if q.is_some() {
        j += 1;
    }
    let start = j;
    while chars.get(j).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
        j += 1;
    }
    if j == start {
        return None;
    }
    let word: String = chars[start..j].iter().collect();
    if q.is_some() && chars.get(j) == q.as_ref() {
        j += 1;
    }
    Some((word, dash, j))
}

/// First word of each command in a bash script, plus the command a wrapper runs (`xargs rg` gives xargs and rg): after `|`, `;`, `&&`,
/// `||`, `$(`, `<(`, backticks and newlines; skips VAR=x prefixes, comments, heredoc bodies, the lines inside a quoted string that spans
/// lines, and shell keywords. A continued line (`\` at the end) is one command. Approximate: it does not run a real parser.
pub fn command_words(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seg = String::new();
    let (mut sq, mut dq) = (false, false);
    let mut heredoc: Option<(String, bool)> = None;
    for line in code.lines() {
        if let Some((d, tabs)) = &heredoc {
            let l = if *tabs { line.trim_start_matches('\t') } else { line };
            if l == d {
                heredoc = None;
            }
            continue;
        }
        if !sq && !dq && seg.trim().is_empty() && line.trim_start().starts_with('#') {
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        let mut next_heredoc = None;
        let mut continued = false;
        while i < chars.len() {
            let ch = chars[i];
            i += 1;
            let (n0, n1) = (chars.get(i).copied(), chars.get(i + 1).copied());
            match ch {
                '\\' if !sq && i == chars.len() => continued = true,
                '\\' if !sq && i < chars.len() => {
                    seg.push(ch);
                    seg.push(chars[i]);
                    i += 1;
                }
                '\'' if !dq => {
                    sq = !sq;
                    seg.push(ch);
                }
                '"' if !sq => {
                    dq = !dq;
                    seg.push(ch);
                }
                '#' if !sq && !dq && (seg.is_empty() || seg.ends_with(' ')) => break,
                '<' if !sq && !dq && n0 == Some('<') && n1 == Some('<') => {
                    seg.push_str("<<<"); // a here-string
                    i += 2;
                }
                '<' if !sq && !dq && n0 == Some('<') => match heredoc_start(&chars, i - 1) {
                    Some((w, dash, end)) => {
                        next_heredoc = Some((w, dash));
                        i = end;
                    }
                    None => seg.push(ch),
                },
                '<' | '>' if !sq && !dq && n0 == Some('(') => {
                    i += 1;
                    segment_words(&seg, &mut out);
                    seg.clear();
                }
                '&' if !sq && !dq && (seg.ends_with('>') || n0 == Some('>')) => seg.push(ch), // 2>&1, &>
                '|' | ';' | '`' | '&' if !sq && !dq => {
                    segment_words(&seg, &mut out);
                    seg.clear();
                }
                '$' if !sq && n0 == Some('(') => {
                    i += 1;
                    segment_words(&seg, &mut out);
                    seg.clear();
                }
                _ => seg.push(ch),
            }
        }
        if sq || dq || continued {
            seg.push(' ');
        } else {
            segment_words(&seg, &mut out);
            seg.clear();
        }
        heredoc = next_heredoc;
    }
    segment_words(&seg, &mut out);
    out.truncate(40);
    out
}

/// What a TypeScript run calls: `tools.SERVER.TOOL`, `adapters.NAME` (with `.fn` when one is called) and the program of `new Deno.Command("rg", ...)`.
pub fn ts_words(code: &str) -> Vec<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r#"\btools\.([A-Za-z_]\w*)\.([A-Za-z_]\w*)|\badapters\.([A-Za-z_]\w*)(?:\.([A-Za-z_]\w*))?|\bnew\s+Deno\.Command\(\s*[`'"]([^`'"\s]+)[`'"]"#).unwrap());
    let mut out = Vec::new();
    for c in re.captures_iter(code) {
        if let (Some(a), Some(b)) = (c.get(1), c.get(2)) {
            out.push(format!("tools.{}.{}", a.as_str(), b.as_str()));
        } else if let Some(a) = c.get(3) {
            out.push(match c.get(4) {
                Some(f) => format!("adapters.{}.{}", a.as_str(), f.as_str()),
                None => format!("adapters.{}", a.as_str()),
            });
        } else if let Some(p) = c.get(5) {
            out.push(p.as_str().rsplit('/').next().unwrap_or("").to_string());
        }
    }
    out.retain(|w| !w.is_empty());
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
        // a run's normalized-command key (see hint.rs): old rows have none
        if c.prepare("SELECT norm FROM runs LIMIT 0").is_err() {
            c.execute_batch("ALTER TABLE runs ADD COLUMN norm INTEGER")?;
        }
        c.execute_batch("CREATE INDEX IF NOT EXISTS runs_norm ON runs(norm, ts)")?;
        if c.prepare("SELECT norm FROM snippets LIMIT 0").is_err() {
            c.execute_batch("ALTER TABLE snippets ADD COLUMN norm INTEGER")?;
        }
        let db = Self { c: Mutex::new(c) };
        db.backfill_norm();
        Ok(db)
    }

    /// Snippets saved before the hint existed have no `norm`: set it from their code (a few rows, once).
    fn backfill_norm(&self) {
        let c = self.c.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT name,lang,code FROM snippets WHERE norm IS NULL") else { return };
        let rows: Vec<(String, String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|r| r.flatten().collect()).unwrap_or_default();
        drop(st);
        for (n, l, code) in rows {
            let _ = c.execute("UPDATE snippets SET norm=?2 WHERE name=?1", params![n, crate::hint::key(&l, &code)]);
        }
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
        let norm = crate::hint::key(lang, code);
        let mut c = self.c.lock().unwrap();
        let tx = c.transaction().map_err(|e| e.to_string())?;
        let twin: Option<String> = tx.query_row("SELECT name FROM snippets WHERE hash=?1 AND name<>?2 AND deleted=0 LIMIT 1", params![h, name], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
        let cur: Option<(i64, i64, i64)> = tx.query_row("SELECT hash,version,deleted FROM snippets WHERE name=?1", [name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(|e| e.to_string())?;
        let t = now();
        let msg = match cur {
            None => {
                tx.execute("INSERT INTO snippets(name,lang,code,about,tags,hash,version,created,updated,norm) VALUES(?1,?2,?3,?4,?5,?6,1,?7,?7,?8)", params![name, lang, code, about, tags, h, t, norm]).map_err(|e| e.to_string())?;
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
                tx.execute("UPDATE snippets SET lang=?2,code=?3,about=CASE WHEN ?4<>'' THEN ?4 ELSE about END,tags=CASE WHEN ?5<>'' THEN ?5 ELSE tags END,hash=?6,version=?7,updated=?8,deleted=0,streak=0,norm=?9 WHERE name=?1", params![name, lang, code, about, tags, h, v + 1, t, norm]).map_err(|e| e.to_string())?;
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
        // the key of the normalized command, only for runs of loose code: a run of a snippet is not a repeat to be saved
        let norm = snippet.is_none().then(|| crate::hint::key(lang, code));
        let _ = tx.execute("INSERT INTO runs(ts,lang,snippet,ms,exit,ok,bytes,first,norm) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![t, lang, snippet, ms as i64, exit, ok as i64, bytes as i64, first, norm]);
        let id = tx.last_insert_rowid();
        let words = if lang == "bash" { command_words(code) } else { ts_words(code) };
        for w in words {
            let _ = tx.execute("INSERT INTO cmds(run,ts,word) VALUES(?1,?2,?3)", params![id, t, w]);
        }
        if let Some(n) = snippet {
            let _ = tx.execute("UPDATE snippets SET runs=runs+1, fails=fails+?2, streak=CASE WHEN ?2=1 THEN streak+1 ELSE 0 END, last_run=?3 WHERE name=?1", params![n, (!ok) as i64, t]);
        }
        let _ = tx.commit();
    }

    /// For the hint of `run`: a saved snippet of this language that is the same normalized command (`norm`) or whose code the run starts
    /// with (equal or longer, at least 10 characters; the same command first, then the longest), how many runs of loose code with the same key `norm` since `since`, and whether a snippet is already called `name`.
    /// One statement; the count uses the index on `runs(norm, ts)`.
    pub fn seen(&self, lang: &str, code: &str, norm: i64, name: &str, since: i64) -> (Option<String>, i64, bool) {
        let c = self.c.lock().unwrap();
        c.query_row(
            "SELECT (SELECT name FROM snippets WHERE deleted=0 AND lang=?1 AND (norm=?3 OR (length(code)>=10 AND instr(?2,code)=1)) ORDER BY (norm=?3) DESC, length(code) DESC LIMIT 1),\
                    (SELECT COUNT(*) FROM runs WHERE norm=?3 AND ts>=?4 AND snippet IS NULL),\
                    EXISTS(SELECT 1 FROM snippets WHERE name=?5)",
            params![lang, code, norm, since, name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)),
        )
        .unwrap_or((None, 0, false))
    }

    /// Every bash run in the table, oldest first. Only the first 60 characters of the code were ever stored (`first`).
    pub fn old_bash_runs(&self) -> Vec<crate::history::OldRun> {
        let c = self.c.lock().unwrap();
        let Ok(mut st) = c.prepare("SELECT ts,snippet,ms,exit,first FROM runs WHERE lang='bash' ORDER BY id") else { return Vec::new() };
        let rows = st.query_map([], |r| Ok(crate::history::OldRun { ts: r.get(0)?, snippet: r.get(1)?, ms: r.get(2)?, exit: r.get(3)?, first: r.get(4)? }));
        rows.map(|r| r.flatten().collect()).unwrap_or_default()
    }

    /// `top` limits the `commands` view to the N most used (default: all).
    pub fn stats(&self, view: &str, days: i64, of: Option<&str>, top: Option<i64>) -> Result<String, String> {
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
            "commands" => {
                // one row per command word and language, from `cmds`: runs that used it (once per run), failed runs, runs of a saved snippet, last use.
                // `of` = bash | ts | all (default). ts words are what the script calls: tools.SERVER.TOOL, adapters.NAME.fn, the program of Deno.Command.
                let lang = match of {
                    None | Some("all") => "all",
                    Some(l @ ("bash" | "ts")) => l,
                    Some(o) => return Err(format!("of: bash, ts or all for the commands view, not {o:?}")),
                };
                let (rows_n, runs): (i64, i64) = c.query_row("SELECT COUNT(DISTINCT c.word||' '||r.lang), COUNT(DISTINCT c.run) FROM cmds c JOIN runs r ON r.id=c.run WHERE c.ts>=?1 AND (?2='all' OR r.lang=?2)", params![since, lang], |r| Ok((r.get(0)?, r.get(1)?))).map_err(e)?;
                let n = top.map(|t| t.clamp(1, 100_000)).unwrap_or(-1);
                let mut st = c.prepare("SELECT d.word,r.lang,COUNT(*),SUM(1-r.ok),SUM(r.snippet IS NOT NULL),strftime('%Y-%m-%d %H:%M',MAX(r.ts),'unixepoch','localtime') FROM (SELECT DISTINCT word,run FROM cmds WHERE ts>=?1) d JOIN runs r ON r.id=d.run WHERE (?2='all' OR r.lang=?2) GROUP BY d.word,r.lang ORDER BY 3 DESC,1,2 LIMIT ?3").map_err(e)?;
                let rows: Vec<String> = st.query_map(params![since, lang, n], |r| Ok(format!("{:<28} {:<4} {:>5} {:>5} {:>5}  {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?, r.get::<_, String>(5)?))).map_err(e)?.flatten().collect();
                let cut = if n >= 0 && n < rows_n { format!("; top {n} of {rows_n}") } else { String::new() };
                Ok(format!("commands in {} runs, last {days} days: {rows_n} commands in {runs} runs{cut}; columns: language, runs, failed, via snippet, last use\n{}", if lang == "all" { "bash and ts" } else { lang }, rows.join("\n")))
            }
            "summary" => {
                let n: i64 = c.query_row("SELECT COUNT(*) FROM snippets WHERE deleted=0", [], |r| r.get(0)).map_err(e)?;
                let by: (i64, i64) = c.query_row("SELECT COALESCE(SUM(lang='bash'),0),COALESCE(SUM(lang='ts'),0) FROM snippets WHERE deleted=0", [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(e)?;
                let mut st = c.prepare("SELECT name||' '||runs FROM snippets WHERE deleted=0 AND runs>0 ORDER BY runs DESC, name LIMIT 5").map_err(e)?;
                let used = st.query_map([], |r| r.get::<_, String>(0)).map_err(e)?.flatten().collect::<Vec<_>>().join(", ");
                let (all, bash, fails): (i64, i64, i64) = c.query_row("SELECT COUNT(*),COALESCE(SUM(lang='bash'),0),COALESCE(SUM(1-ok),0) FROM runs WHERE ts>=?1", [since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(e)?;
                let words: i64 = c.query_row("SELECT COUNT(DISTINCT word) FROM cmds WHERE ts>=?1", [since], |r| r.get(0)).map_err(e)?;
                Ok(format!(
                    "snippets: {n} saved (bash {}, ts {}){}\nruns, last {days} days: {all} (bash {bash}, ts {}), {fails} failed\ncommands: {words} different in bash and ts runs; view=commands lists them all",
                    by.0,
                    by.1,
                    if used.is_empty() { String::new() } else { format!(", most used: {used}") },
                    all - bash
                ))
            }
            "recent" | "fails" => {
                let cond = if view == "fails" { "AND ok=0" } else { "" };
                let mut st = c.prepare(&format!("SELECT strftime('%m-%d %H:%M',ts,'unixepoch','localtime'),lang,ms,exit,COALESCE(snippet,first) FROM runs WHERE ts>=?1 {cond} ORDER BY ts DESC, id DESC LIMIT 15")).map_err(e)?;
                let v: Vec<String> = st.query_map([since], |r| Ok(format!("{}  {:<4} {:>7} ms  exit {:<4} {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, Option<i64>>(3)?.map(|x| x.to_string()).unwrap_or("-".into()), r.get::<_, String>(4)?))).map_err(e)?.flatten().collect();
                Ok(if v.is_empty() { "no runs".into() } else { v.join("\n") })
            }
            x => Err(format!("view: heatmap | top | commands | summary | recent | fails, not {x:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(command_words("ls -la | grep foo && echo $(date)\n# comment\nFOO=1 git status; if true; then cargo build; fi"), ["ls", "grep", "echo", "date", "git", "true", "cargo"]);
        assert_eq!(command_words("/usr/bin/env python3 x.py"), ["env", "python3"], "a wrapper and what it runs");
        assert_eq!(command_words("echo 'a | b'"), ["echo"]);
        assert_eq!(command_words("git status >/dev/null 2>&1; make &> log & echo done"), ["git", "make", "echo"]);
    }

    #[test]
    fn words_skip_heredoc_bodies_and_multiline_quotes() {
        assert_eq!(command_words("python3 - <<'E'\nimport os\nlet x = 1\nE\nrg foo"), ["python3", "rg"]);
        assert_eq!(command_words("cat <<-EOF > f\n\tpub fn x() {}\n\tEOF\nfd x"), ["cat", "fd"]);
        assert_eq!(command_words("git commit -m \"fix\nrg inside the message\nmore\"\nfd x"), ["git", "fd"]);
        assert_eq!(command_words("echo 'a\n# not a comment\nsd x y'\njq ."), ["echo", "jq"]);
        assert_eq!(command_words("cat <<< 'a b'\nrg x"), ["cat", "rg"], "a here-string is not a heredoc");
    }

    #[test]
    fn words_see_through_wrappers_and_substitutions() {
        assert_eq!(command_words("git ls-files | xargs rg -n foo"), ["git", "xargs", "rg"]);
        assert_eq!(command_words("timeout 5 fd x; nice -n 5 sd a b; env A=1 B=\"x y\" jq ."), ["timeout", "fd", "nice", "sd", "env", "jq"]);
        assert_eq!(command_words("diff <(rg a f) <(rg b f)"), ["diff", "rg", "rg"]);
        assert_eq!(command_words("~/.claude/skills/x/publish-check -H ."), ["publish-check"]);
        assert_eq!(command_words("\"$HOME/bin/ast-grep\" run -p x; $cmd y"), ["ast-grep"]);
        assert_eq!(command_words("FOO=\"a b\" rg x"), ["rg"]);
        assert_eq!(command_words("rg -n \\\n  --glob '!x' foo \\\n  src\nfd y"), ["rg", "fd"], "a continued line is one command, its flags are not commands");
    }

    #[test]
    fn the_commands_view_lists_every_word_with_runs_fails_and_snippet_share() {
        let d = Db::open(Path::new(":memory:")).unwrap();
        d.save_snippet("rgq", "bash", "rg -n \"$1\"", "", "").unwrap();
        d.record_run("bash", "rg foo src | head -3", None, 3, Some(0), true, 0);
        d.record_run("bash", "rg bar; rg baz", None, 3, Some(1), false, 0);
        d.record_run("bash", "rg -n \"$1\"", Some("rgq"), 3, Some(0), true, 0);
        d.record_run("ts", "console.log(1)", None, 1, Some(0), true, 1);
        for i in 0..20 {
            d.record_run("bash", &format!("tool{i:02} x"), None, 1, Some(0), true, 0);
        }
        let all = d.stats("commands", 30, None, None).unwrap();
        let rows: Vec<&str> = all.lines().skip(1).collect();
        assert_eq!(rows.len(), 22, "rg, head and 20 others, no cut at 15: {all}");
        let rg: Vec<&str> = rows[0].split_whitespace().collect();
        assert_eq!(&rg[..5], ["rg", "bash", "3", "1", "1"], "runs (rg twice in one run counts once), fails, runs by snippet: {all}");
        assert!(all.lines().next().unwrap().contains("22 commands in 23 runs"), "{all}");
        let few = d.stats("commands", 30, None, Some(3)).unwrap();
        assert_eq!(few.lines().count(), 4, "{few}");
        assert!(few.lines().next().unwrap().contains("top 3 of 22"), "{few}");
        let top = d.stats("top", 30, None, None).unwrap();
        let cmds = top.split("commands in bash runs (uses):\n").nth(1).unwrap().split("slowest runs:").next().unwrap();
        assert_eq!(cmds.lines().count(), 15, "the old top view keeps its cut: {top}");
        assert!(d.stats("commands", 30, Some("perl"), None).is_err());
    }

    #[test]
    fn ts_runs_list_what_the_script_called_beside_the_bash_words() {
        let d = Db::open(Path::new(":memory:")).unwrap();
        d.record_run("ts", "const r = await tools.mem0.search({q: 'x'}); await adapters.slack.post(1); await adapters.list(); new Deno.Command(\"/usr/bin/rg\", {args: []}).output()", None, 4, Some(0), true, 0);
        d.record_run("ts", "await tools.mem0.search({}); await tools.own.job({})", None, 4, Some(1), false, 0);
        d.record_run("bash", "rg -n x | mx forge.repo '{\"action\":\"log\"}'", None, 4, Some(0), true, 0);
        let ts = d.stats("commands", 30, Some("ts"), None).unwrap();
        let row = |s: &str, w: &str, l: &str| s.lines().skip(1).find(|r| r.split_whitespace().take(2).collect::<Vec<_>>() == [w, l]).map(|r| r.split_whitespace().skip(2).take(3).collect::<Vec<_>>().join(" "));
        assert_eq!(row(&ts, "tools.mem0.search", "ts").as_deref(), Some("2 1 0"), "{ts}");
        assert_eq!(row(&ts, "adapters.slack.post", "ts").as_deref(), Some("1 0 0"), "{ts}");
        assert!(row(&ts, "adapters.list", "ts").is_some() && row(&ts, "tools.own.job", "ts").is_some() && row(&ts, "rg", "ts").is_some(), "{ts}");
        assert!(row(&ts, "rg", "bash").is_none(), "ts only: {ts}");
        let all = d.stats("commands", 30, None, None).unwrap();
        assert!(row(&all, "rg", "bash").is_some() && row(&all, "rg", "ts").is_some() && row(&all, "mx:forge.repo", "bash").is_some() && row(&all, "mx", "bash").is_some(), "the same word in two languages is two rows: {all}");
        assert_eq!(ts_words("tools.a.b(); tools.a.b(); x.tools.c"), ["tools.a.b", "tools.a.b"]);
    }

    #[test]
    fn the_summary_view_names_the_snippets_and_the_most_used() {
        let d = Db::open(Path::new(":memory:")).unwrap();
        assert!(d.stats("summary", 30, None, None).unwrap().starts_with("snippets: 0 saved (bash 0, ts 0)"));
        for n in ["a", "b", "c", "d", "e", "f"] {
            d.save_snippet(n, "bash", &format!("echo {n}"), "", "").unwrap();
        }
        d.save_snippet("g", "ts", "console.log('g')", "", "").unwrap();
        for (n, k) in [("c", 4), ("a", 2), ("f", 3), ("g", 1), ("b", 5), ("d", 1)] {
            for _ in 0..k {
                d.record_run("bash", &format!("echo {n}"), Some(n), 1, Some(0), true, 0);
            }
        }
        let s = d.stats("summary", 30, None, None).unwrap();
        assert!(s.lines().next().unwrap().starts_with("snippets: 7 saved (bash 6, ts 1), most used: b 5, c 4, f 3, a 2, d 1"), "5 names, ties by name: {s}");
        assert!(s.lines().count() <= 3, "{s}");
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
        let h = d.stats("heatmap", 30, Some("cmd:ls"), None).unwrap();
        assert!(h.contains("3 uses"), "{h}");
        assert!(d.stats("top", 30, None, None).unwrap().contains("ls"));
        d.record_run("ts", "console.log(1)", None, 1, Some(0), true, 1);
        let old = d.old_bash_runs();
        assert_eq!((old.len(), old[0].snippet.as_deref(), old[0].exit), (3, Some("ls-big"), Some(1)), "bash runs only");
        assert!(d.delete_snippet("ls-big").is_ok() && d.get_snippet("ls-big").is_none());
    }

    #[test]
    fn snippets_saved_before_the_hint_get_their_key() {
        let d = Db::open(Path::new(":memory:")).unwrap();
        d.save_snippet("old", "bash", "rg -n \"x\" /a 1", "", "").unwrap();
        d.c.lock().unwrap().execute("UPDATE snippets SET norm=NULL", []).unwrap();
        assert_eq!(d.seen("bash", "rg -n \"y\" /b 2", crate::hint::key("bash", "rg -n \"y\" /b 2"), "n", 0).0, None);
        d.backfill_norm();
        assert_eq!(d.seen("bash", "rg -n \"y\" /b 2", crate::hint::key("bash", "rg -n \"y\" /b 2"), "n", 0).0.as_deref(), Some("old"));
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
