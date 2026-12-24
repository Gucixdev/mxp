//! What the tools do, as plain functions returning text. The MCP wrappers in main.rs and the command line
//! both call these. Output is built for tokens: tab separated, short columns, no decoration, hard caps.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use rusqlite::{Connection, ToSql};

use crate::{index, store};

pub const SCHEMA_HELP: &str = "\
files(id,path,lang,hash,size,lines,community)
nodes(id,file_id,parent,kind,name,qname,line,end_line,sig,community,doc)   kind: file fn method struct enum trait impl class interface type mod const static macro heading table view index trigger signal route event project section
members(sym,kind,name,type,line)   kind: field variant param ret column   (type as written)
typeuse(src,name,role,builtin,line)   every type named in a declaration; role: param ret field type; builtin=1 for String int Vec ... (never graph nodes)
edges(src,dst,kind,conf,line)   conf: local (same file) near (nearest folder wins) unique (one candidate) name (receiver.method(), matched by name only) ambiguous (2-3 candidates)
  kind: calls extends implements references imports (file->file)
  finer kinds, always next to a plain one: inherits (extends a class) mixes_in (Ruby include, PHP trait, Dart with, Scala with) embeds (Go) indirect_call (function passed as a value) imports_from re_exports dynamic_import includes
  rules: requires_env (reads an env var -> the const, YAML key or Dockerfile ENV) handles (route or OpenAPI operationId -> function) emits/listens (-> event symbol) registers (DI registration -> both types) tests (test -> subject) reads_config (config key -> section)
refs(src,file_id,name,kind,line)  unresolved names as written, imports(file_id,target,line,kind), communities(id,name,files,nodes)
views: relations(src,rel,dst,confidence,src_file,dst_file,line,seen_in)  every edge by qualified name, plus contains defines method case_of rationale_for cites derived from the tree; instantiates is calls to a class; seen_in is the commit the index was built at
       fields(owner,owner_kind,kind,name,type,file,line)  typeuses(user,user_kind,type,role,builtin,file,line)  symbols(id,kind,name,qname,file,line,end_line,sig,community,doc)  calls(caller,callee,conf,caller_file,callee_file,line)  file_edges(src,dst,n,imports,calls,types)
Examples:
 SELECT name,file,line FROM symbols WHERE kind='fn' AND end_line-line>80 ORDER BY end_line-line DESC LIMIT 10   -- longest functions
 SELECT callee,count(*) c FROM calls GROUP BY 1 ORDER BY c DESC LIMIT 10   -- most called
 SELECT dst,count(*) c FROM relations WHERE rel='imports' GROUP BY 1 ORDER BY c DESC LIMIT 10   -- most imported files
 SELECT s.name,s.file FROM symbols s WHERE s.kind='fn' AND s.id NOT IN (SELECT dst FROM edges WHERE kind IN ('calls','handles','indirect_call')) LIMIT 20   -- never called
 SELECT src,dst FROM relations WHERE rel='requires_env'   -- who reads which env var
 SELECT src,dst FROM relations WHERE rel='handles'   -- route -> handler
 SELECT type,count(*) c FROM typeuses WHERE builtin=0 GROUP BY 1 ORDER BY c DESC LIMIT 10   -- most used own types
 SELECT owner,name FROM fields WHERE kind='field' AND type LIKE '%String%'   -- structs holding strings
Prefer find/show/links for lookups: they cost fewer tokens than SQL or reading files.";

pub(crate) fn rows(c: &Connection, sql: &str, p: &[&dyn ToSql]) -> Result<Vec<Vec<String>>> {
    let mut st = c.prepare(sql)?;
    let n = st.column_count();
    let mut r = st.query(p)?;
    let mut out = Vec::new();
    while let Some(row) = r.next()? {
        out.push(
            (0..n)
                .map(|i| match row.get_ref_unwrap(i) {
                    rusqlite::types::ValueRef::Null => String::new(),
                    rusqlite::types::ValueRef::Integer(i) => i.to_string(),
                    rusqlite::types::ValueRef::Real(f) => f.to_string(),
                    rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                    rusqlite::types::ValueRef::Blob(_) => String::new(),
                })
                .collect(),
        );
    }
    Ok(out)
}

/// A count that cannot be read (a shard from an older schema lacks a table) is 0: the process is built with panic=abort, so a panic here kills it.
pub(crate) fn one<T: rusqlite::types::FromSql + Default>(c: &Connection, sql: &str) -> T {
    c.query_row(sql, [], |r| r.get(0)).unwrap_or_default()
}

pub struct Shard {
    pub root: PathBuf,
    pub c: Connection,
}

/// A project argument is a folder (indexed on first use, refreshed when older than 5 s) or the name of
/// a project indexed before. With none given and exactly one project known, that one.
pub fn open(project: Option<&str>) -> Result<Shard> {
    open_waiting(project, Duration::from_secs(25))
}

/// `open`, where a project that was never indexed waits `first` for another call that is indexing it.
pub(crate) fn open_waiting(project: Option<&str>, first: Duration) -> Result<Shard> {
    let root: PathBuf = match project.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) if Path::new(p).is_dir() => Path::new(p).canonicalize()?,
        Some(p) => {
            let all = store::projects();
            pick_project(&all, p)?.root.clone()
        }
        None => {
            let all = store::projects();
            match all.len() {
                1 => all[0].root.clone(),
                0 => bail!("nothing indexed yet. Pass `project` = a folder path to index it."),
                _ => bail!("several projects, pass `project` (a number, a name or a path):\n{}", names(&all)),
            }
        }
    };
    let db = store::shard_path(&root);
    let seen = store::indexed_at(&db);
    if !seen.is_some_and(|t| index::now() - t <= 5) && root.is_dir() {
        // another call may be indexing this project right now: a shard that was indexed before is read as it is, a new one is waited for
        let wait = if seen.is_some() { Duration::ZERO } else { first };
        if index::index_wait(&root, false, wait)?.is_none() && seen.is_none() {
            bail!("{} is being indexed by another call and is not ready yet; ask again in a minute", root.display());
        }
    }
    Ok(Shard { root, c: store::open_ro(&db)? })
}

/// One project out of the list: a name (the last folder), a number from `projects`, or the end of a path.
pub(crate) fn pick_project<'a>(all: &'a [store::Project], p: &str) -> Result<&'a store::Project> {
    let named: Vec<&store::Project> = all.iter().filter(|x| x.root.file_name().is_some_and(|n| n.to_string_lossy() == p)).collect();
    match named.len() {
        1 => return Ok(named[0]),
        0 => {}
        n => bail!("{n} projects are called '{p}' (matches {n}), pass the number or the full path:\n{}", names(all)),
    }
    if let Ok(n) = p.parse::<usize>() {
        if (1..=all.len()).contains(&n) {
            return Ok(&all[n - 1]);
        }
        bail!("no project number {n}, the list has {}:\n{}", all.len(), names(all));
    }
    let loose: Vec<&store::Project> = all.iter().filter(|x| x.root.to_string_lossy().ends_with(p)).collect();
    match loose.len() {
        1 => Ok(loose[0]),
        0 => bail!("no project '{p}'. Known:\n{}\nPass a folder path to index a new one.", names(all)),
        n => bail!("'{p}' matches {n} projects, pass the number or the full path:\n{}", names(all)),
    }
}

/// Take a project off the list: its index files move to `removed/`, nothing is deleted, the sources are not touched.
pub fn t_remove(which: &str) -> Result<String> {
    let all = store::projects();
    let p = pick_project(&all, which.trim())?;
    let Some(_lock) = store::lock_shard(&p.root, Duration::ZERO)? else {
        bail!("{} is being indexed right now, try again in a minute", p.root.display());
    };
    let dir = store::data_dir().join("removed");
    std::fs::create_dir_all(&dir)?;
    let base = p.db.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stamp = index::now();
    for suffix in ["", "-wal", "-shm"] {
        let from = PathBuf::from(format!("{}{suffix}", p.db.display()));
        if from.exists() {
            std::fs::rename(&from, dir.join(format!("{stamp}-{base}{suffix}")))?;
        }
    }
    Ok(format!("removed {} from the list. Its index is kept in {} (the sources were not touched); `projects path={}` adds it again.", p.root.display(), dir.display(), p.root.display()))
}

/// Numbered, one per line: the number is what `project` accepts, as printed by `projects` just before.
fn names(all: &[store::Project]) -> String {
    if all.is_empty() {
        return "none".into();
    }
    all.iter()
        .enumerate()
        .map(|(i, p)| format!("{} {} {}", i + 1, p.root.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), p.root.display()))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn t_index(path: &str, force: bool) -> Result<String> {
    let root = Path::new(path).canonicalize().map_err(|e| anyhow!("{path}: {e}"))?;
    let s = index::index(&root, force)?;
    Ok(format!("{}: {}", root.display(), s.line()))
}

/// One row per indexed project: the root first (the widget opens it), the old columns where they were, the new ones after `name`.
/// `symbols` are the nodes that are not files, `secrets` the places the scanner masked, `at` the epoch second of the last index,
/// `bytes` the shard on disk (database, log and shared memory file).
pub fn t_projects() -> Result<String> {
    let mut s = String::from("root\tfiles\tnodes\tedges\tindexed\tn\tname\tsymbols\tsecrets\tat\tbytes\tcommit\n");
    for (i, p) in store::projects().into_iter().enumerate() {
        // A shard that vanished between the listing and the open is skipped; one that cannot be read is listed and marked, so a single
        // bad file never fails the whole list (the widget calls this on every click).
        let c = match store::open_ro(&p.db) {
            Ok(c) if c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).is_ok() => c,
            _ => {
                if p.db.exists() {
                    let name = p.root.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    s += &format!("{}\t0\t0\t0\t0s ago\t{}\t{name} (unreadable)\t0\t0\t0\t0\t\n", p.root.display(), i + 1);
                }
                continue;
            }
        };
        let meta = |k: &str| c.query_row("SELECT v FROM meta WHERE k=?1", [k], |r| r.get::<_, String>(0)).ok();
        let at: i64 = meta("indexed_at").and_then(|v| v.parse().ok()).unwrap_or(0);
        let bytes: u64 = ["", "-wal", "-shm"].iter().filter_map(|x| std::fs::metadata(format!("{}{x}", p.db.display())).ok()).map(|m| m.len()).sum();
        s += &format!(
            "{}\t{}\t{}\t{}\t{}s ago\t{}\t{}\t{}\t{}\t{at}\t{bytes}\t{}\n",
            p.root.display(),
            one::<i64>(&c, "SELECT count(*) FROM files"),
            one::<i64>(&c, "SELECT count(*) FROM nodes"),
            one::<i64>(&c, "SELECT count(*) FROM edges"),
            index::now() - at,
            i + 1,
            p.root.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            one::<i64>(&c, "SELECT count(*) FROM nodes WHERE kind<>'file'"),
            one::<i64>(&c, "SELECT count(*) FROM secrets"),
            meta("commit").unwrap_or_default().chars().take(12).collect::<String>()
        );
    }
    Ok(s)
}

pub fn t_sql(project: Option<&str>, query: &str, limit: Option<usize>, budget: Option<usize>) -> Result<String> {
    let mut sh = open(project)?;
    let t = store::select(&mut sh.c, query, limit.unwrap_or(40).clamp(1, 1000))?;
    Ok(store::render(&t, budget.unwrap_or(1500).clamp(200, 40_000) * 4))
}

pub fn t_overview(project: Option<&str>) -> Result<String> {
    let sh = open(project)?;
    let c = &sh.c;
    let mut s = format!("{}\n", sh.root.display());
    let kinds = rows(c, "SELECT kind,count(*) FROM edges GROUP BY 1 ORDER BY 2 DESC", &[])?;
    s += &format!(
        "{} files, {} symbols, edges: {}\n",
        one::<i64>(c, "SELECT count(*) FROM files"),
        one::<i64>(c, "SELECT count(*) FROM nodes WHERE kind<>'file'"),
        kinds.iter().map(|r| format!("{} {}", r[0], r[1])).collect::<Vec<_>>().join(", ")
    );
    s += &format!(
        "languages: {}\n",
        rows(c, "SELECT lang,count(*),sum(lines) FROM files GROUP BY 1 ORDER BY 3 DESC", &[])?.iter().map(|r| format!("{} {}f/{}l", r[0], r[1], r[2])).collect::<Vec<_>>().join(", ")
    );
    s += &format!(
        "kinds: {}\n",
        rows(c, "SELECT kind,count(*) FROM nodes WHERE kind<>'file' GROUP BY 1 ORDER BY 2 DESC", &[])?.iter().map(|r| format!("{} {}", r[0], r[1])).collect::<Vec<_>>().join(", ")
    );
    let tys = rows(c, "SELECT name,count(*) k FROM typeuse WHERE builtin=1 AND length(name)>1 GROUP BY 1 ORDER BY k DESC LIMIT 8", &[])?;
    if !tys.is_empty() {
        s += &format!("builtin types used: {}\n", tys.iter().map(|r| format!("{} {}", r[0], r[1])).collect::<Vec<_>>().join(", "));
    }
    s += "communities (id name files symbols):\n";
    for r in rows(c, "SELECT id,name,files,nodes FROM communities ORDER BY nodes DESC LIMIT 12", &[])? {
        s += &format!("  {}\t{}\t{}\t{}\n", r[0], r[1], r[2], r[3]);
    }
    s += "most depended on, tests excluded (symbol file in-edges):\n";
    for r in rows(
        c,
        "SELECT n.qname,f.path,count(*) k FROM edges e JOIN nodes n ON n.id=e.dst JOIN files f ON f.id=n.file_id
         WHERE e.kind IN ('calls','extends','implements','references') AND e.conf IN ('local','unique','near') AND n.kind<>'file'
           AND f.path NOT LIKE '%test%' AND f.path NOT LIKE '%/examples/%' GROUP BY e.dst ORDER BY k DESC LIMIT 10",
        &[],
    )? {
        s += &format!("  {}\t{}\t{}\n", r[0], r[1], r[2]);
    }
    Ok(s)
}

/// words of a name: `parseHeader`, `parse_header` and `ParseHeader` all give parse, header
pub(crate) fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            if ch.is_uppercase() && prev_lower && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
            cur.extend(ch.to_lowercase());
        } else {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Ranked symbol search. Two rankings are fused with reciprocal rank (k=60, as in hybrid retrieval): BM25 over the
/// words of the name, path and signature, and graph closeness (hops from `near`, else how many symbols lean on it).
/// An exact name or qualified name always comes first.
pub fn t_find(project: Option<&str>, name: &str, kind: Option<&str>, limit: Option<usize>, near: Option<&str>) -> Result<String> {
    let sh = open(project)?;
    let limit = limit.unwrap_or(15).clamp(1, 200);
    let q = name.trim();
    if q.is_empty() {
        bail!("find needs q: a name or part of one, e.g. find q=parse_header");
    }
    let qw = words(q);
    // candidates: any symbol whose name contains the whole query or one of its words
    let mut like: Vec<String> = qw.iter().map(|w| w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")).collect();
    like.push(q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    like.sort();
    like.dedup();
    let cond = like.iter().map(|_| "n.name LIKE '%'||?||'%' ESCAPE '\\'").collect::<Vec<_>>().join(" OR ");
    let sql = format!(
        "SELECT n.id,n.kind,n.qname,n.name,f.path,n.line,n.sig,(SELECT count(*) FROM edges e WHERE e.dst=n.id) FROM nodes n JOIN files f ON f.id=n.file_id
         WHERE n.kind NOT IN ('file','note','cite') AND ({cond}) AND (? IS NULL OR n.kind=?) LIMIT 3000"
    );
    let mut params: Vec<&dyn ToSql> = like.iter().map(|x| x as &dyn ToSql).collect();
    params.push(&kind);
    params.push(&kind);
    let cand = rows(&sh.c, &sql, &params)?;
    if cand.is_empty() {
        let hint = rows(&sh.c, "SELECT DISTINCT name FROM nodes WHERE kind NOT IN ('file','note','cite') AND length(name)>2 ORDER BY abs(length(name)-?1) LIMIT 3", &[&(q.len() as i64)])?;
        return Ok(format!("(no match for '{q}'; try a shorter part of the name{})\n", if hint.is_empty() { String::new() } else { format!(", e.g. {}", hint.iter().map(|h| h[0].clone()).collect::<Vec<_>>().join(", ")) }));
    }
    // BM25 over a small document per candidate: the name counts three times, path and signature once
    let docs: Vec<Vec<String>> = cand.iter().map(|r| {
        let mut d = Vec::new();
        for _ in 0..3 {
            d.extend(words(&r[3]));
        }
        d.extend(words(&r[4]));
        d.extend(words(&r[6]).into_iter().take(12));
        d
    }).collect();
    let n = docs.len() as f64;
    let avg = docs.iter().map(|d| d.len()).sum::<usize>() as f64 / n;
    let df: Vec<f64> = qw.iter().map(|w| docs.iter().filter(|d| d.contains(w)).count() as f64).collect();
    let bm25: Vec<f64> = docs.iter().map(|d| {
        qw.iter().zip(&df).map(|(w, df)| {
            let tf = d.iter().filter(|x| *x == w).count() as f64;
            let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
            idf * tf * 2.2 / (tf + 1.2 * (0.25 + 0.75 * d.len() as f64 / avg))
        }).sum()
    }).collect();
    // graph side: distance in hops from `near` over every edge kind, both directions, up to 4 hops
    let mut dist: HashMap<i64, usize> = HashMap::new();
    if let Some(anchor) = near.map(str::trim).filter(|a| !a.is_empty()) {
        let start: Vec<i64> = match is_file(&sh.c, anchor)? {
            Some(fid) => rows(&sh.c, "SELECT id FROM nodes WHERE file_id=?", &[&fid])?.iter().filter_map(|r| r[0].parse().ok()).collect(),
            None => pick(&sh.c, anchor)?.iter().map(|h| h.0).collect(),
        };
        if start.is_empty() {
            bail!("near='{anchor}' is not a known file or symbol: pass a path like src/main.rs or a name from find");
        }
        let mut frontier = start.clone();
        for s in &start {
            dist.insert(*s, 0);
        }
        for d in 1..=4 {
            let mut next = Vec::new();
            for id in &frontier {
                for r in rows(&sh.c, "SELECT dst FROM edges WHERE src=?1 UNION SELECT src FROM edges WHERE dst=?1", &[id])? {
                    let o: i64 = r[0].parse().unwrap_or(0);
                    if dist.insert(o, d).is_none() {
                        next.push(o);
                    }
                }
            }
            frontier = next;
        }
    }
    let ids: Vec<i64> = cand.iter().map(|r| r[0].parse().unwrap_or(0)).collect();
    let indeg: Vec<f64> = cand.iter().map(|r| r[7].parse().unwrap_or(0.0)).collect();
    let rank_of = |keys: Vec<f64>| -> Vec<usize> {
        let mut ix: Vec<usize> = (0..keys.len()).collect();
        ix.sort_by(|a, b| keys[*b].partial_cmp(&keys[*a]).unwrap_or(std::cmp::Ordering::Equal));
        // equal keys share a rank: a tie in one ranking must not cancel a clear signal in the other
        let mut r = vec![0; keys.len()];
        let mut rank = 0;
        for (pos, i) in ix.iter().enumerate() {
            if pos > 0 && (keys[ix[pos - 1]] - keys[*i]).abs() > 1e-9 {
                rank = pos;
            }
            r[*i] = rank;
        }
        r
    };
    let graph_key: Vec<f64> = ids.iter().zip(&indeg).map(|(id, d)| match dist.get(id) {
        Some(h) => 1000.0 - *h as f64 * 100.0 + d.min(99.0),
        None if near.is_some() => d.min(99.0) - 500.0,
        None => *d,
    }).collect();
    let (rb, rg) = (rank_of(bm25.clone()), rank_of(graph_key));
    let ql = q.to_lowercase();
    let mut order: Vec<usize> = (0..cand.len()).collect();
    let score = |i: usize| -> f64 {
        let exact = if cand[i][3] == q || cand[i][2] == q { 10.0 } else if cand[i][3].to_lowercase() == ql { 5.0 } else { 0.0 };
        exact + 1.0 / (60.0 + rb[i] as f64) + 1.0 / (60.0 + rg[i] as f64)
    };
    order.sort_by(|a, b| score(*b).partial_cmp(&score(*a)).unwrap_or(std::cmp::Ordering::Equal).then(cand[*a][3].len().cmp(&cand[*b][3].len())));
    let mut s = String::from("id\tkind\tname\tfile:line\tsignature\n");
    for i in order.into_iter().take(limit) {
        let x = &cand[i];
        s += &format!("{}\t{}\t{}\t{}:{}\t{}\n", x[0], x[1], x[2], x[4], x[5], x[6].chars().take(100).collect::<String>());
    }
    if cand.len() > limit {
        s += &format!("({} candidates, showing {limit}; add kind=fn or near=<file> to narrow)\n", cand.len());
    }
    Ok(s)
}

/// the id of the file a user means by `src/main.rs` or `main.rs`, if it is one
pub(crate) fn is_file(c: &Connection, t: &str) -> Result<Option<i64>> {
    if !(t.contains('/') || t.contains('.')) || t.contains("::") {
        return Ok(None);
    }
    Ok(rows(c, "SELECT id FROM files WHERE path=?1 OR path LIKE '%/'||?1 ORDER BY length(path) LIMIT 1", &[&t])?.first().and_then(|r| r[0].parse().ok()))
}

pub fn t_outline(project: Option<&str>, file: &str) -> Result<String> {
    let sh = open(project)?;
    let files = rows(&sh.c, "SELECT id,path FROM files WHERE path=?1 OR path LIKE '%/'||?1 ORDER BY length(path) LIMIT 5", &[&file])?;
    let Some(f) = files.first() else { bail!("no indexed file '{file}'") };
    let syms = rows(&sh.c, "SELECT id,parent,kind,name,line,end_line,sig,coalesce(doc,'') FROM nodes WHERE file_id=?1 AND kind<>'file' ORDER BY line,id", &[&f[0]])?;
    let depth: HashMap<&str, usize> = {
        let mut d: HashMap<&str, usize> = HashMap::new();
        for r in &syms {
            let dp = d.get(r[1].as_str()).map(|x| x + 1).unwrap_or(0);
            d.insert(r[0].as_str(), dp);
        }
        d
    };
    let mut s = format!("{} ({} symbols)\n", f[1], syms.len());
    for r in &syms {
        let sig: String = r[6].chars().take(90).collect();
        let doc: String = r[7].chars().take(60).collect();
        s += &format!("{}{}-{}\t{}\t{}{}\n", "  ".repeat(depth[r[0].as_str()]), r[4], r[5], r[2], if sig.is_empty() { r[3].clone() } else { sig }, if doc.is_empty() { String::new() } else { format!("  // {doc}") });
    }
    if syms.is_empty() {
        s += "(no symbols)\n";
    }
    if files.len() > 1 {
        s += &format!("(other matches: {})\n", files[1..].iter().map(|x| x[1].clone()).collect::<Vec<_>>().join(", "));
    }
    Ok(s)
}

pub(crate) type Hit = (i64, String, String, i64); // id, qname, file, line

pub(crate) fn pick(c: &Connection, sym: &str) -> Result<Vec<Hit>> {
    let r = if let Ok(id) = sym.parse::<i64>() {
        rows(c, "SELECT n.id,n.qname,f.path,n.line FROM nodes n JOIN files f ON f.id=n.file_id WHERE n.id=?", &[&id])?
    } else {
        rows(
            c,
            "SELECT n.id,n.qname,f.path,n.line FROM nodes n JOIN files f ON f.id=n.file_id
             WHERE n.kind NOT IN ('file','heading') AND (n.name=?1 OR n.qname=?1)
             ORDER BY (n.kind IN ('fn','method','struct','class','trait')) DESC, n.id LIMIT 8",
            &[&sym],
        )?
    };
    Ok(r.into_iter().map(|x| (x[0].parse().unwrap_or(0), x[1].clone(), x[2].clone(), x[3].parse().unwrap_or(0))).collect())
}

fn describe(c: &Connection, id: i64) -> Result<Hit> {
    let r = rows(c, "SELECT n.id,n.qname,f.path,n.line FROM nodes n JOIN files f ON f.id=n.file_id WHERE n.id=?", &[&id])?;
    let x = r.first().ok_or_else(|| anyhow!("node {id} gone"))?;
    Ok((id, x[1].clone(), x[2].clone(), x[3].parse().unwrap_or(0)))
}

/// callers or callees, breadth first, depth 1..=4, at most 80 lines
pub fn t_trace(project: Option<&str>, symbol: &str, dir: &str, depth: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let start = pick(&sh.c, symbol)?;
    if start.is_empty() {
        bail!("no symbol '{symbol}'");
    }
    let up = match dir {
        "callers" | "up" => true,
        "callees" | "down" => false,
        _ => bail!("dir is callers or callees"),
    };
    let depth = depth.unwrap_or(2).clamp(1, 4);
    let sql = if up {
        "SELECT src,conf FROM edges WHERE dst=? AND kind IN ('calls','extends','implements')"
    } else {
        "SELECT dst,conf FROM edges WHERE src=? AND kind IN ('calls','extends','implements')"
    };
    let mut seen: HashSet<i64> = start.iter().map(|h| h.0).collect();
    let mut frontier: Vec<i64> = seen.iter().copied().collect();
    let mut s = format!("{} of {}:\n", dir, start.iter().map(|h| format!("{} ({}:{})", h.1, h.2, h.3)).collect::<Vec<_>>().join(" | "));
    let mut n = 0;
    'outer: for d in 1..=depth {
        let mut next = Vec::new();
        for id in &frontier {
            for r in rows(&sh.c, sql, &[id])? {
                let nid: i64 = r[0].parse().unwrap_or(0);
                if !seen.insert(nid) {
                    continue;
                }
                let h = describe(&sh.c, nid)?;
                s += &format!("{}{}\t{}:{}\t{}\n", "  ".repeat(d - 1), h.1, h.2, h.3, r[1]);
                next.push(nid);
                n += 1;
                if n >= 80 {
                    s += "(cut at 80; lower depth or name a more specific symbol)\n";
                    break 'outer;
                }
            }
        }
        frontier = next;
    }
    if n == 0 {
        s += "(none)\n";
    }
    Ok(s)
}

/// source of one symbol (or the lines around it), numbered: the cheap alternative to reading the file
pub fn t_read(project: Option<&str>, symbol: &str, max_lines: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let hits = pick(&sh.c, symbol)?;
    match hits.len() {
        0 => bail!("no symbol '{symbol}'"),
        1 => {}
        _ => {
            let mut s = String::from("several symbols match, pass the id:\n");
            for h in hits {
                s += &format!("{}\t{}\t{}:{}\n", h.0, h.1, h.2, h.3);
            }
            return Ok(s);
        }
    }
    let h = &hits[0];
    if h.2.split('/').any(|p| p == "..") {
        bail!("bad path");
    }
    let end: i64 = one(&sh.c, &format!("SELECT end_line FROM nodes WHERE id={}", h.0));
    let src = std::fs::read_to_string(sh.root.join(&h.2)).map_err(|e| anyhow!("{}: {e}", h.2))?;
    let max = max_lines.unwrap_or(120).clamp(5, 600) as i64;
    let to = end.min(h.3 + max - 1);
    let mut s = format!("{}:{}-{}\n", h.2, h.3, end);
    // a secret in the code is masked here too; the PEM state needs the lines in order, so the whole file goes through
    let src = crate::secrets::redact(&src);
    for (i, l) in src.lines().enumerate() {
        let n = i as i64 + 1;
        if n >= h.3 && n <= to {
            s += &format!("{n}\t{l}\n");
        }
    }
    if to < end {
        s += &format!("({} more lines, raise max_lines)\n", end - to);
    }
    Ok(s)
}

/// where the secrets in the code are: file, line and kind, never the value
pub fn t_secrets(project: Option<&str>, limit: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let limit = limit.unwrap_or(60).clamp(1, 500);
    let total: i64 = one(&sh.c, "SELECT count(*) FROM secrets");
    let mut s = format!("{total} possible secrets (heuristic: values are never shown; mask them in code, move them to the environment)\n");
    let mut st = sh.c.prepare("SELECT f.path, x.line, x.kind FROM secrets x JOIN files f ON f.id=x.file_id ORDER BY f.path, x.line LIMIT ?")?;
    for r in st.query_map([limit as i64], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))? {
        let (p, l, k) = r?;
        s += &format!("{p}:{l}\t{k}\n");
    }
    if total as usize > limit {
        s += &format!("({} more, raise limit)\n", total as usize - limit);
    }
    Ok(s)
}

/// fields, variants, parameters and return type of one symbol, with the types as written
pub fn t_members(project: Option<&str>, symbol: &str) -> Result<String> {
    let sh = open(project)?;
    let hits = pick(&sh.c, symbol)?;
    match hits.len() {
        0 => bail!("no symbol '{symbol}'"),
        1 => {}
        _ => {
            let mut s = String::from("several symbols match, pass the id:\n");
            for h in hits {
                s += &format!("{}\t{}\t{}:{}\n", h.0, h.1, h.2, h.3);
            }
            return Ok(s);
        }
    }
    let h = &hits[0];
    let meta = rows(&sh.c, "SELECT kind,sig,coalesce(doc,'') FROM nodes WHERE id=?", &[&h.0])?;
    let mut s = format!("{} {}  {}:{}\n", meta[0][0], h.1, h.2, h.3);
    if !meta[0][2].is_empty() {
        s += &format!("doc: {}\n", meta[0][2]);
    }
    for r in rows(&sh.c, "SELECT kind,name,coalesce(type,'') FROM members WHERE sym=? ORDER BY line,rowid", &[&h.0])? {
        s += &format!("  {}\t{}\t{}\n", r[0], r[1], r[2]);
    }
    let kids = rows(&sh.c, "SELECT kind,name,coalesce(doc,'') FROM nodes WHERE parent=? AND kind IN ('fn','method') ORDER BY line LIMIT 40", &[&h.0])?;
    if !kids.is_empty() {
        s += "  methods:\n";
        for r in kids {
            s += &format!("    {}\t{}\n", r[1], r[2].chars().take(70).collect::<String>());
        }
    }
    Ok(s)
}

/// shortest chain between two symbols over calls, inheritance and imports (ignoring direction)
pub fn t_path(project: Option<&str>, from: &str, to: &str, max_hops: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let a = pick(&sh.c, from)?;
    let b = pick(&sh.c, to)?;
    if a.is_empty() || b.is_empty() {
        bail!("no symbol '{}'", if a.is_empty() { from } else { to });
    }
    let goal: HashSet<i64> = b.iter().map(|h| h.0).collect();
    let max = max_hops.unwrap_or(6).clamp(1, 10);
    let mut prev: HashMap<i64, (i64, String, bool)> = HashMap::new();
    let mut seen: HashSet<i64> = a.iter().map(|h| h.0).collect();
    let mut q: VecDeque<(i64, usize)> = a.iter().map(|h| (h.0, 0)).collect();
    let mut found = None;
    'bfs: while let Some((id, d)) = q.pop_front() {
        if d >= max {
            continue;
        }
        let nb = rows(&sh.c, "SELECT dst,kind,1 FROM edges WHERE src=?1 UNION ALL SELECT src,kind,0 FROM edges WHERE dst=?1", &[&id])?;
        for r in nb {
            let nid: i64 = r[0].parse().unwrap_or(0);
            if !seen.insert(nid) {
                continue;
            }
            prev.insert(nid, (id, r[1].clone(), r[2] == "1"));
            if goal.contains(&nid) {
                found = Some(nid);
                break 'bfs;
            }
            q.push_back((nid, d + 1));
        }
    }
    let Some(mut cur) = found else { return Ok(format!("no path within {max} hops\n")) };
    let mut chain = vec![cur];
    let mut links = Vec::new();
    while let Some((p, k, fwd)) = prev.get(&cur) {
        links.push((k.clone(), *fwd));
        chain.push(*p);
        cur = *p;
    }
    chain.reverse();
    links.reverse();
    let mut s = String::new();
    for (i, id) in chain.iter().enumerate() {
        let h = describe(&sh.c, *id)?;
        s += &format!("{}\t{}:{}\n", h.1, h.2, h.3);
        if let Some((k, fwd)) = links.get(i) {
            s += &format!("  {}{}{}\n", if *fwd { "" } else { "<-" }, k, if *fwd { " ->" } else { "" });
        }
    }
    Ok(s)
}

fn label(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '"' | '[' | ']' | '(' | ')' | '<' | '>' | '{' | '}' | '|' | '`')).collect()
}

/// Mermaid diagram of the architecture: communities and the weight of the edges between them, or, with
/// `community`, the files of one community and how they use each other. Paste it into any mermaid viewer.
pub fn t_diagram(project: Option<&str>, community: Option<i64>) -> Result<String> {
    let sh = open(project)?;
    let c = &sh.c;
    let mut s = String::from("graph LR\n");
    if let Some(cid) = community {
        let files = rows(c, "SELECT id,path FROM files WHERE community=? ORDER BY lines DESC LIMIT 40", &[&cid])?;
        if files.is_empty() {
            bail!("no community {cid}");
        }
        for f in &files {
            s += &format!("  f{}[\"{}\"]\n", f[0], label(f[1].rsplit('/').next().unwrap_or(&f[1])));
        }
        let ids: HashSet<&str> = files.iter().map(|f| f[0].as_str()).collect();
        let e = rows(
            c,
            "SELECT s.file_id,d.file_id,count(*) FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst
             WHERE s.file_id<>d.file_id AND s.community=?1 AND d.community=?1 GROUP BY 1,2 ORDER BY 3 DESC LIMIT 60",
            &[&cid],
        )?;
        for r in e {
            if ids.contains(r[0].as_str()) && ids.contains(r[1].as_str()) {
                s += &format!("  f{} -->|{}| f{}\n", r[0], r[2], r[1]);
            }
        }
        return Ok(s);
    }
    let comm = rows(c, "SELECT id,name,files,nodes FROM communities ORDER BY nodes DESC LIMIT 25", &[])?;
    let ids: HashSet<&str> = comm.iter().map(|r| r[0].as_str()).collect();
    for r in &comm {
        s += &format!("  c{}[\"{}<br/>{} files\"]\n", r[0], label(&r[1]), r[2]);
    }
    let e = rows(
        c,
        "SELECT s.community,d.community,count(*) FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst
         WHERE s.community<>d.community GROUP BY 1,2 ORDER BY 3 DESC LIMIT 60",
        &[],
    )?;
    for r in e {
        if ids.contains(r[0].as_str()) && ids.contains(r[1].as_str()) {
            s += &format!("  c{} -->|{}| c{}\n", r[0], r[2], r[1]);
        }
    }
    Ok(s)
}
