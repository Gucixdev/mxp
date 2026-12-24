//! Build or refresh a shard: walk the tree (respecting .gitignore), hash every file, parse only what changed
//! (in parallel), write nodes, then resolve names to edges and cluster files into communities.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rayon::prelude::*;
use rusqlite::{Connection, params};

use crate::extract::{Lang, Parsed, parse};
use crate::secrets;
use crate::store;

const MAX_FILE: u64 = 1 << 20;
pub(crate) const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "__pycache__", ".venv", "venv", "graphify-out", ".cache", "dist", "vendor", "third_party"];

/// `target` and every `target-*` (target-lint, target-dev, ...) are build folders, whatever a repo calls its own;
/// a project's `.gitignore` is applied on top by the walker.
pub(crate) fn skip_dir(name: &str) -> bool {
    SKIP_DIRS.contains(&name) || name.starts_with("target-")
}

#[derive(Default, Debug)]
pub struct Stats {
    pub files: usize,
    pub changed: usize,
    pub removed: usize,
    pub nodes: i64,
    pub edges: i64,
    pub communities: i64,
    pub ms: u128,
}

impl Stats {
    pub fn line(&self) -> String {
        format!(
            "{} files ({} changed, {} removed), {} nodes, {} edges, {} communities, {} ms",
            self.files, self.changed, self.removed, self.nodes, self.edges, self.communities, self.ms
        )
    }
}

static READ_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static HASH_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PARSE_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

enum Job {
    Same,
    /// content identical, only the timestamp moved (touch, checkout): refresh mtime, no re-parse
    Touch(i64),
    New { parsed: Parsed, hash: String, size: u64, lang: Lang, mtime: i64, secrets: Vec<(u32, &'static str)> },
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn list(root: &Path) -> Vec<(String, PathBuf, Lang, i64, u64)> {
    let mut v = Vec::new();
    let w = ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|e| e.depth() == 0 || !e.file_type().is_some_and(|t| t.is_dir()) || !skip_dir(&e.file_name().to_string_lossy()))
        .build();
    for e in w.flatten() {
        if !e.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let p = e.path();
        let rel = p.strip_prefix(root).unwrap_or(p).to_string_lossy().into_owned();
        if crate::secrets::sensitive_file(&rel) {
            continue;
        }
        let name = rel.rsplit('/').next().unwrap_or(&rel);
        let Ok(m) = e.metadata() else { continue };
        if m.len() > MAX_FILE {
            continue;
        }
        let lang = match Lang::from_path(&rel) {
            Some(l) => l,
            // `bin/tool` with no extension: the first line decides
            None if !name.contains('.') && m.len() > 4 => match shebang(p) {
                Some(l) => l,
                None => continue,
            },
            None => continue,
        };
        let mt = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos() as i64).unwrap_or(0);
        v.push((rel, p.to_path_buf(), lang, mt, m.len()));
    }
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// How many source files and how many bytes of them an index of `root` would read; nothing is opened but extensionless files (shebang).
pub fn measure(root: &Path) -> (usize, u64) {
    let v = list(root);
    (v.len(), v.iter().map(|x| x.4).sum())
}

fn shebang(p: &Path) -> Option<Lang> {
    use std::io::Read;
    let mut buf = [0u8; 128];
    let n = std::fs::File::open(p).ok()?.read(&mut buf).ok()?;
    Lang::from_shebang(&buf[..n])
}

/// Index and wait for another process that is indexing the same project (up to ten minutes), then refresh on top of its work.
pub fn index(root: &Path, force: bool) -> Result<Stats> {
    match index_wait(root, force, Duration::from_secs(600))? {
        Some(s) => Ok(s),
        None => anyhow::bail!("{} is still being indexed by another process; try again in a minute", root.display()),
    }
}

/// Like `index`, but gives up with None when the shard's write lock stays taken for `wait`.
pub fn index_wait(root: &Path, force: bool, wait: Duration) -> Result<Option<Stats>> {
    let Some(_lock) = store::lock_shard(root, wait)? else { return Ok(None) };
    index_locked(root, force).map(Some)
}

fn index_locked(root: &Path, force: bool) -> Result<Stats> {
    let t0 = Instant::now();
    let trace = std::env::var_os("MXP_GRAPH_TRACE").is_some();
    let lap = |what: &str| if trace { eprintln!("{:>7} ms  {what}", t0.elapsed().as_millis()) };
    let mut db = store::open_rw(root)?;
    lap("open");
    let files = list(root);
    lap("walk");
    // (id, hash, mtime ns, size): a file whose mtime and size match is not even opened
    let old: HashMap<String, (i64, String, i64, i64)> = {
        let mut st = db.prepare("SELECT path,id,hash,coalesce(mtime,0),size FROM files")?;
        st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)))).map(|q| q.flatten().collect())?
    };
    let jobs: Vec<(String, Job)> = files
        .par_iter()
        .filter_map(|(rel, abs, lang, mtime, fsize)| {
            if !force && old.get(rel).is_some_and(|o| o.2 == *mtime && o.3 == *fsize as i64 && o.2 != 0) {
                return Some((rel.clone(), Job::Same));
            }
            let tr = Instant::now();
            let bytes = std::fs::read(abs).ok()?;
            READ_US.fetch_add(tr.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
            if bytes[..bytes.len().min(8192)].contains(&0) {
                return None;
            }
            let th = Instant::now();
            let hash = blake3::hash(&bytes).to_hex().to_string();
            HASH_US.fetch_add(th.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
            if !force && old.get(rel).is_some_and(|o| o.1 == hash) {
                return Some((rel.clone(), Job::Touch(*mtime)));
            }
            let t = Instant::now();
            let parsed = parse(*lang, &bytes, rel);
            PARSE_US.fetch_add(t.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
            if trace && t.elapsed().as_millis() > 150 {
                eprintln!("  slow {} ms  {} ({} bytes)", t.elapsed().as_millis(), rel, bytes.len());
            }
            let secrets = secrets::findings(&String::from_utf8_lossy(&bytes));
            Some((rel.clone(), Job::New { parsed, hash, size: bytes.len() as u64, lang: *lang, mtime: *mtime, secrets }))
        })
        .collect();

    lap(&format!("hash+parse (summed over threads: read {} ms, hash {} ms, parse {} ms)", READ_US.load(std::sync::atomic::Ordering::Relaxed) / 1000, HASH_US.load(std::sync::atomic::Ordering::Relaxed) / 1000, PARSE_US.load(std::sync::atomic::Ordering::Relaxed) / 1000));
    let seen: std::collections::HashSet<&str> = jobs.iter().map(|(r, _)| r.as_str()).collect();
    let mut st = Stats { files: jobs.len(), ..Default::default() };
    let tx = db.transaction()?;
    for (path, (id, ..)) in &old {
        if !seen.contains(path.as_str()) {
            tx.execute("DELETE FROM files WHERE id=?", [id])?;
            st.removed += 1;
        }
    }
    for (rel, job) in &jobs {
        let (parsed, hash, size, lang, mtime, found) = match job {
            Job::New { parsed, hash, size, lang, mtime, secrets } => (parsed, hash, size, lang, mtime, secrets),
            Job::Touch(mt) => {
                tx.execute("UPDATE files SET mtime=? WHERE path=?", params![mt, rel])?;
                continue;
            }
            Job::Same => continue,
        };
        st.changed += 1;
        if let Some((id, ..)) = old.get(rel) {
            tx.execute("DELETE FROM files WHERE id=?", [id])?;
        }
        tx.execute(
            "INSERT INTO files(path,lang,hash,size,lines,mtime) VALUES(?,?,?,?,?,?)",
            params![rel, lang.name(), hash, *size as i64, parsed.lines, mtime],
        )?;
        let fid = tx.last_insert_rowid();
        for (line, kind) in found {
            tx.execute("INSERT INTO secrets(file_id,line,kind) VALUES(?,?,?)", params![fid, line, kind])?;
        }
        let base = rel.rsplit('/').next().unwrap_or(rel);
        tx.execute(
            "INSERT INTO nodes(file_id,parent,kind,name,qname,line,end_line,sig,doc) VALUES(?,NULL,'file',?,?,1,?,?,NULL)",
            params![fid, base, rel, parsed.lines, rel],
        )?;
        let file_node = tx.last_insert_rowid();
        let mut ids: Vec<i64> = Vec::with_capacity(parsed.syms.len());
        let mut qn: Vec<String> = Vec::with_capacity(parsed.syms.len());
        {
            let mut ins = tx.prepare_cached(
                "INSERT INTO nodes(file_id,parent,kind,name,qname,line,end_line,sig,doc) VALUES(?,?,?,?,?,?,?,?,?)",
            )?;
            for s in &parsed.syms {
                let (pid, q) = match s.parent {
                    Some(p) => (ids[p], format!("{}::{}", qn[p], s.name)),
                    None => (file_node, s.name.clone()),
                };
                ins.execute(params![fid, pid, s.kind, s.name, q, s.line, s.end, secrets::redact(&s.sig), if s.doc.is_empty() { None } else { Some(secrets::redact(&s.doc)) }])?;
                ids.push(tx.last_insert_rowid());
                qn.push(q);
            }
        }
        {
            let mut ins_ref = tx.prepare_cached("INSERT INTO refs(src,file_id,name,kind,line,method) VALUES(?,?,?,?,?,?)")?;
            for r in &parsed.refs {
                ins_ref.execute(params![r.src.map(|i| ids[i]).unwrap_or(file_node), fid, r.name, r.kind, r.line, r.method])?;
            }
            let mut mem = tx.prepare_cached("INSERT INTO members(sym,kind,name,type,line) VALUES(?,?,?,?,?)")?;
            for m in &parsed.members {
                mem.execute(params![ids[m.owner], m.kind, m.name, secrets::redact(&m.ty), m.line])?;
            }
            let mut tu = tx.prepare_cached("INSERT INTO typeuse(src,name,role,builtin,line) VALUES(?,?,?,?,?)")?;
            for t in &parsed.types {
                let src = t.src.map(|i| ids[i]).unwrap_or(file_node);
                tu.execute(params![src, t.name, t.role, t.builtin, t.line])?;
                if !t.builtin {
                    // user types become `references` edges; std and primitive types never do
                    ins_ref.execute(params![src, fid, t.name, "references", t.line, false])?;
                }
            }
            let mut imp = tx.prepare_cached("INSERT INTO imports(file_id,target,line,kind) VALUES(?,?,?,?)")?;
            for (i, (t, l)) in parsed.imports.iter().enumerate() {
                imp.execute(params![fid, t, l, parsed.kinds.get(i).copied().unwrap_or("")])?;
            }
        }
    }
    lap("write nodes");
    // names resolve across files, so edges are rebuilt from scratch whenever anything changed
    if st.changed > 0 || st.removed > 0 || force {
        resolve(&tx, root)?;
        lap("resolve");
        cluster(&tx)?;
        lap("cluster");
    }
    tx.execute("INSERT OR REPLACE INTO meta(k,v) VALUES('root',?)", [root.to_string_lossy()])?;
    tx.execute("INSERT OR REPLACE INTO meta(k,v) VALUES('indexed_at',?)", [now().to_string()])?;
    // provenance: the commit this index was built against, shown as `seen_in` on every relation
    match head_commit(root) {
        Some(h) => tx.execute("INSERT OR REPLACE INTO meta(k,v) VALUES('commit',?)", [h])?,
        None => tx.execute("DELETE FROM meta WHERE k='commit'", [])?,
    };
    tx.commit()?;
    st.nodes = db.query_row("SELECT count(*) FROM nodes", [], |r| r.get(0))?;
    st.edges = db.query_row("SELECT count(*) FROM edges", [], |r| r.get(0))?;
    st.communities = db.query_row("SELECT count(*) FROM communities", [], |r| r.get(0))?;
    st.ms = t0.elapsed().as_millis();
    Ok(st)
}

/// short hash of HEAD, only when the project is a git work tree (a `.git` entry at its root: no process is started otherwise)
fn head_commit(root: &Path) -> Option<String> {
    if !root.join(".git").exists() {
        return None;
    }
    let o = std::process::Command::new("git").arg("-C").arg(root).args(["rev-parse", "--short=12", "HEAD"]).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|h| !h.is_empty())
}

const CALLABLE: &[&str] = &["fn", "method", "macro", "class", "struct"];
/// a mixin may be a Ruby module, a Dart mixin, a PHP trait or a Scala trait
const MIXABLE: &[&str] = &["class", "struct", "trait", "interface", "type", "mod"];
/// kinds from rules.rs: what they may point at
const RULE_TARGETS: &[(&str, &[&str])] = &[
    ("requires_env", &["const", "section", "env"]),
    ("handles", &["fn", "method"]),
    ("emits", &["event"]),
    ("listens", &["event"]),
    ("registers", &["class", "struct", "trait", "interface", "type"]),
    ("tests", &["fn", "method", "class", "struct", "trait", "interface", "enum"]),
    ("reads_config", &["section", "const"]),
];
/// these name things in other languages (an env var, a config key, an HTTP handler, an event): no family check
const CROSS_FAMILY: &[&str] = &["requires_env", "handles", "emits", "listens", "reads_config"];
const TYPES: &[&str] = &["class", "struct", "trait", "interface", "type", "enum", "table", "view"];

/// Which package a file belongs to (nearest folder with a Cargo.toml, package.json or go.mod that names one), and
/// whether code in one package may name code in another: only if the manifest lists it as a dependency.
struct Pkgs {
    dirs: Vec<(String, usize)>,
    names: Vec<String>,
    deps: Vec<HashSet<String>>,
}

impl Pkgs {
    fn new(root: &Path) -> Self {
        let p = crate::arch::packages(root);
        let mut dirs: Vec<(String, usize)> = p.iter().enumerate().map(|(i, x)| (x.0.clone(), i)).collect();
        dirs.sort_by_key(|d| std::cmp::Reverse(d.0.len()));
        Pkgs { dirs, names: p.iter().map(|x| x.1.clone()).collect(), deps: p.into_iter().map(|x| x.2).collect() }
    }
    fn of(&self, path: &str) -> Option<usize> {
        self.dirs.iter().find(|(d, _)| d.is_empty() || path.starts_with(&format!("{d}/"))).map(|x| x.1)
    }
    fn allows(&self, from: Option<usize>, to: Option<usize>) -> bool {
        match (from, to) {
            (Some(a), Some(b)) if a != b => self.deps[a].contains(&self.names[b]) || self.deps[a].iter().any(|d| d.starts_with(&format!("{}/", self.names[b]))),
            _ => true,
        }
    }
}

fn resolve(c: &Connection, root: &Path) -> Result<()> {
    c.execute("DELETE FROM edges", [])?;
    let pk = Pkgs::new(root);
    let mut pkg_of: HashMap<i64, Option<usize>> = HashMap::new();
    {
        let mut st = c.prepare("SELECT id,path FROM files")?;
        for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.flatten() {
            pkg_of.insert(r.0, pk.of(&r.1));
        }
    }
    // a call only resolves inside its own language: C's free() is not a Rust method named free
    let fam = |l: &str| match l {
        "js" | "ts" | "tsx" => "js".to_string(),
        "c" | "cpp" => "c".to_string(),
        _ => l.to_string(),
    };
    let mut family: HashMap<i64, String> = HashMap::new();
    {
        let mut st = c.prepare("SELECT id,lang FROM files")?;
        for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.flatten() {
            family.insert(r.0, fam(&r.1));
        }
    }
    let mut by_name: HashMap<String, Vec<(i64, i64, String)>> = HashMap::new();
    {
        let mut st = c.prepare("SELECT id,file_id,kind,name FROM nodes WHERE kind NOT IN ('file','heading')")?;
        for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?.flatten() {
            by_name.entry(r.3).or_default().push((r.0, r.1, r.2));
        }
    }
    let node_kind: HashMap<i64, String> = by_name.values().flatten().map(|c| (c.0, c.2.clone())).collect();
    let mut ins = c.prepare("INSERT OR IGNORE INTO edges(src,dst,kind,conf,line) VALUES(?,?,?,?,?)")?;
    // includes and imports first: C has no other way to say which file a call can reach
    imports(c, &mut ins, &pk, &pkg_of)?;
    let mut fpath: HashMap<i64, String> = HashMap::new();
    let mut imported: HashSet<(i64, i64)> = HashSet::new();
    let mut imp_stems: HashMap<i64, HashSet<String>> = HashMap::new();
    {
        let mut st = c.prepare("SELECT id,path FROM files")?;
        for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.flatten() {
            fpath.insert(r.0, r.1);
        }
        let mut st = c.prepare("SELECT s.file_id,d.file_id FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst WHERE e.kind='imports'")?;
        for (a, b) in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?.flatten() {
            imported.insert((a, b));
            if let Some(p) = fpath.get(&b) {
                imp_stems.entry(a).or_default().insert(p.rsplit_once('.').map(|x| x.0).unwrap_or(p).to_string());
            }
        }
    }
    let shared = |a: i64, b: i64| -> usize {
        let (Some(x), Some(y)) = (fpath.get(&a), fpath.get(&b)) else { return 0 };
        let (xd, yd) = (x.rsplit_once('/').map(|d| d.0).unwrap_or(""), y.rsplit_once('/').map(|d| d.0).unwrap_or(""));
        xd.split('/').zip(yd.split('/')).take_while(|(p, q)| p == q && !p.is_empty()).count()
    };
    let n_pk = pk.names.len();
    let pk_ok: Vec<Vec<bool>> = (0..n_pk).map(|a| (0..n_pk).map(|b| pk.allows(Some(a), Some(b))).collect()).collect();
    let pk_allows = |a: Option<usize>, b: Option<usize>| match (a, b) {
        (Some(a), Some(b)) => pk_ok[a][b],
        _ => true,
    };
    let mut st = c.prepare("SELECT src,file_id,name,kind,line,method FROM refs")?;
    let rows: Vec<(i64, i64, String, String, i64, bool)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.flatten().collect();
    for (src, fid, name, kind, line, method) in rows {
        let (full, is_macro) = match name.strip_suffix('!') {
            Some(b) => (b, true),
            None => (name.as_str(), false),
        };
        // `arch::t_flow`, `a.b.c`, `Foo::new`: the last segment names the symbol, the one before may name its file
        let mut parts = full.rsplit(|c| c == ':' || c == '.').filter(|s| !s.is_empty());
        let bare = parts.next().unwrap_or(full);
        let qual = parts.next();
        // event names (`user:created`) and config keys (`server.timeout`) are whole names, not paths
        let whole = CROSS_FAMILY.contains(&kind.as_str()) && by_name.contains_key(full);
        let Some(cands) = by_name.get(if whole { full } else { bare }) else { continue };
        let cross = CROSS_FAMILY.contains(&kind.as_str());
        let ok: &[&str] = if is_macro { &["macro"] } else if let Some(k) = RULE_TARGETS.iter().find(|r| r.0 == kind) { k.1 } else if kind == "calls" || kind == "indirect_call" { CALLABLE } else if kind == "mixes_in" { MIXABLE } else { TYPES };
        let mine = family.get(&fid);
        let mut cands: Vec<&(i64, i64, String)> = cands.iter().filter(|c| ok.contains(&c.2.as_str()) && c.0 != src && (cross || family.get(&c.1) == mine) && pk_allows(pkg_of.get(&fid).copied().flatten(), pkg_of.get(&c.1).copied().flatten())).collect();
        // C and C++ have no package boundary: a call reaches a file that is included, shares a header's name, or lives
        // in the same folder tree. Independent programs in one repo often define the same helper names.
        if mine.is_some_and(|f| f == "c") {
            let my_stems = imp_stems.get(&fid);
            cands.retain(|c| {
                c.1 == fid || shared(fid, c.1) > 0 || imported.contains(&(fid, c.1)) || fpath.get(&c.1).is_some_and(|p| my_stems.is_some_and(|s| s.contains(p.rsplit_once('.').map(|x| x.0).unwrap_or(p))))
            });
        }
        if let Some(q) = qual.filter(|_| cands.len() > 1) {
            let by_file: Vec<&(i64, i64, String)> = cands
                .iter()
                .copied()
                .filter(|c| fpath.get(&c.1).is_some_and(|p| p.rsplit_once('.').map(|x| x.0).unwrap_or(p).rsplit('/').next() == Some(q)))
                .collect();
            if !by_file.is_empty() {
                cands = by_file;
            }
        }
        let local: Vec<_> = cands.iter().filter(|c| c.1 == fid).collect();
        let near: Vec<&&(i64, i64, String)> = if local.is_empty() && !method && cands.len() > 1 {
            let best = cands.iter().map(|c| shared(fid, c.1)).max().unwrap_or(0);
            cands.iter().filter(|c| shared(fid, c.1) == best).filter(|_| best > 0).collect()
        } else {
            Vec::new()
        };
        let (pick, conf): (Vec<i64>, &str) = if !local.is_empty() {
            (local.iter().take(3).map(|c| c.0).collect(), "local")
        } else if !near.is_empty() && near.len() < cands.len() && near.len() <= 3 {
            (near.iter().map(|c| c.0).collect(), "near")
        } else if cands.len() == 1 {
            (vec![cands[0].0], if method { "name" } else { "unique" })
        } else if (2..=3).contains(&cands.len()) {
            (cands.iter().map(|c| c.0).collect(), "ambiguous")
        } else {
            continue;
        };
        for d in pick {
            ins.execute(params![src, d, kind, conf, line])?;
            // a class that extends a class (not a trait or interface) also gets the original's `inherits`
            if kind == "extends" && node_kind.get(&d).is_some_and(|k| matches!(k.as_str(), "class" | "struct")) {
                ins.execute(params![src, d, "inherits", conf, line])?;
            }
        }
    }
    drop(st);
    Ok(())
}

/// every path suffix at a segment boundary, without extension: a/b/c.rs -> c, b/c, a/b/c
fn suffixes(path: &str, out: &mut HashMap<String, Vec<i64>>, id: i64) {
    let stem = path.rsplit_once('.').map(|x| x.0).unwrap_or(path);
    let mut keys = vec![stem.to_string()];
    let last = stem.rsplit('/').next().unwrap_or(stem);
    if matches!(last, "mod" | "index" | "__init__" | "lib" | "main")
        && let Some((d, _)) = stem.rsplit_once('/') {
            keys.push(d.to_string());
        }
    for k in keys {
        let segs: Vec<&str> = k.split('/').collect();
        for i in 0..segs.len() {
            let e = out.entry(segs[i..].join("/")).or_default();
            if !e.contains(&id) {
                e.push(id);
            }
        }
    }
}

fn imports(c: &Connection, ins: &mut rusqlite::Statement, pk: &Pkgs, pkg_of: &HashMap<i64, Option<usize>>) -> Result<()> {
    let mut file_node: HashMap<i64, (i64, String, String)> = HashMap::new();
    let mut node_file: HashMap<i64, i64> = HashMap::new();
    let mut node_path: HashMap<i64, String> = HashMap::new();
    let mut node_lang: HashMap<i64, String> = HashMap::new();
    let mut by_path: HashMap<String, i64> = HashMap::new();
    let mut idx: HashMap<String, Vec<i64>> = HashMap::new();
    {
        let mut st = c.prepare("SELECT n.id,f.id,f.path,f.lang FROM nodes n JOIN files f ON f.id=n.file_id WHERE n.kind='file'")?;
        for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?.flatten() {
            suffixes(&r.2, &mut idx, r.0);
            node_file.insert(r.0, r.1);
            node_path.insert(r.0, r.2.clone());
            node_lang.insert(r.0, match r.3.as_str() { "js" | "ts" | "tsx" => "js".to_string(), "c" | "cpp" => "c".to_string(), l => l.to_string() });
            by_path.insert(r.2.clone(), r.0);
            file_node.insert(r.1, (r.0, r.2, r.3));
        }
    }
    let mut st = c.prepare("SELECT file_id,target,line,kind FROM imports")?;
    let rows: Vec<(i64, String, i64, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.flatten().collect();
    // the plain `imports` edge plus, when the statement has a finer kind, a second edge of that kind
    let put = |ins: &mut rusqlite::Statement, me: i64, h: i64, conf: &str, line: i64, kind: &str| -> Result<()> {
        ins.execute(params![me, h, "imports", conf, line])?;
        if !kind.is_empty() {
            ins.execute(params![me, h, kind, conf, line])?;
        }
        Ok(())
    };
    for (fid, target, line, ikind) in rows {
        let Some((me, path, lang)) = file_node.get(&fid) else { continue };
        // Rust `mod x;` names the file next to this one
        if let Some(m) = target.strip_prefix("mod:") {
            let dir = path.rsplit_once('/').map(|x| x.0).unwrap_or("");
            let stem = path.rsplit('/').next().unwrap_or("").trim_end_matches(".rs");
            let base = if matches!(stem, "mod" | "lib" | "main") || dir.is_empty() && false { dir.to_string() } else if dir.is_empty() { stem.to_string() } else { format!("{dir}/{stem}") };
            let join = |d: &str, x: &str| if d.is_empty() { x.to_string() } else { format!("{d}/{x}") };
            let hit = [join(&base, &format!("{m}.rs")), join(&base, &format!("{m}/mod.rs")), join(dir, &format!("{m}.rs")), join(dir, &format!("{m}/mod.rs"))].iter().find_map(|p| by_path.get(p).copied());
            if let Some(h) = hit.filter(|h| h != me) {
                put(ins, *me, h, "unique", line, &ikind)?;
            }
            continue;
        }
        let mut t = target.split("::{").next().unwrap_or(&target).trim().to_string();
        let mut t2 = t.trim_end_matches("::*").trim_end_matches("::").to_string();
        std::mem::swap(&mut t, &mut t2);
        let norm: String = match lang.as_str() {
            "rust" => t.replace("::", "/"),
            "python" => {
                let dots = t.chars().take_while(|&c| c == '.').count();
                let rest = t[dots..].replace('.', "/");
                if dots > 0 {
                    let mut dir: Vec<&str> = path.split('/').collect();
                    dir.pop();
                    for _ in 1..dots {
                        dir.pop();
                    }
                    let d = dir.join("/");
                    if d.is_empty() { rest } else { format!("{d}/{rest}") }
                } else {
                    rest
                }
            }
            _ if t.starts_with("./") || t.starts_with("../") => {
                let mut segs: Vec<&str> = path.split('/').collect();
                segs.pop();
                for p in t.split('/') {
                    match p {
                        "." | "" => {}
                        ".." => {
                            segs.pop();
                        }
                        x => segs.push(x),
                    }
                }
                segs.join("/")
            }
            // Java, Kotlin, C#, Lua and Ruby name packages with dots, PHP with backslashes
            "java" | "kotlin" | "csharp" | "lua" => t.replace('.', "/"),
            "php" => t.replace('\\', "/"),
            _ => t.clone(),
        };
        let mut segs: Vec<&str> = norm.split('/').filter(|s| !s.is_empty() && !matches!(*s, "crate" | "self" | "super")).collect();
        if segs.first().is_some_and(|s| matches!(*s, "std" | "core" | "alloc")) {
            continue;
        }
        if let Some(l) = segs.last_mut() {
            *l = l.rsplit_once('.').filter(|(_, e)| matches!(*e, "js" | "ts" | "tsx" | "h" | "c" | "mjs" | "py" | "rs" | "rb" | "php" | "lua" | "sh" | "kt" | "cs" | "java" | "gd" | "hpp" | "cpp" | "cc" | "hh")).map(|x| x.0).unwrap_or(l);
        }
        // a Rust `use a::b::Item` names an item, not a file: if the whole path misses, drop the tail
        while !segs.is_empty() {
            if let Some(hit) = idx.get(&segs.join("/")) {
                let mine_fam = match lang.as_str() { "js" | "ts" | "tsx" => "js", "c" | "cpp" => "c", l => l };
                let mut hit: Vec<i64> = hit
                    .iter()
                    .copied()
                    .filter(|h| h != me && node_lang.get(h).is_some_and(|l| l == mine_fam) && pk.allows(pkg_of.get(&fid).copied().flatten(), node_file.get(h).and_then(|f| pkg_of.get(f)).copied().flatten()))
                    .collect();
                if hit.len() > 1 {
                    // the same module name in several programs: the one in my own package, then the closest folder
                    let my_pkg = pkg_of.get(&fid).copied().flatten();
                    let same: Vec<i64> = hit.iter().copied().filter(|h| my_pkg.is_some() && node_file.get(h).and_then(|f| pkg_of.get(f)).copied().flatten() == my_pkg).collect();
                    if !same.is_empty() {
                        hit = same;
                    }
                }
                if hit.len() > 1 {
                    let near = |h: &i64| {
                        let p = node_path.get(h).map(|s| s.as_str()).unwrap_or("");
                        path.split('/').zip(p.split('/')).take_while(|(a, b)| a == b).count()
                    };
                    let best = hit.iter().map(near).max().unwrap_or(0);
                    hit.retain(|h| near(h) == best);
                }
                if hit.len() <= 3 {
                    let conf = if hit.len() == 1 { "unique" } else { "ambiguous" };
                    for h in hit {
                        put(ins, *me, h, conf, line, &ikind)?;
                    }
                }
                break;
            }
            if segs.len() == 1 {
                break;
            }
            segs.pop();
        }
    }
    Ok(())
}

/// Label propagation on the file graph (edges between files weigh by count), deterministic. Files left alone
/// (no cross-file edge) share a community per folder, so the list stays short.
fn cluster(c: &Connection) -> Result<()> {
    let mut ids: Vec<(i64, String)> = Vec::new();
    {
        let mut st = c.prepare("SELECT id,path FROM files ORDER BY id")?;
        for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.flatten() {
            ids.push(r);
        }
    }
    let n = ids.len();
    let pos: HashMap<i64, usize> = ids.iter().enumerate().map(|(i, x)| (x.0, i)).collect();
    let mut adj: Vec<HashMap<usize, u32>> = vec![HashMap::new(); n];
    {
        let mut st = c.prepare(
            "SELECT s.file_id,d.file_id,count(*) FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst
             WHERE s.file_id<>d.file_id GROUP BY 1,2",
        )?;
        for (a, b, w) in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, u32>(2)?)))?.flatten() {
            if let (Some(&a), Some(&b)) = (pos.get(&a), pos.get(&b)) {
                *adj[a].entry(b).or_default() += w;
                *adj[b].entry(a).or_default() += w;
            }
        }
    }
    let mut label: Vec<usize> = (0..n).collect();
    for _ in 0..30 {
        let mut moved = false;
        for i in 0..n {
            if adj[i].is_empty() {
                continue;
            }
            let mut score: HashMap<usize, u32> = HashMap::new();
            for (&j, &w) in &adj[i] {
                *score.entry(label[j]).or_default() += w;
            }
            let best = score.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|x| *x.0).unwrap();
            if best != label[i] && score[&best] > *score.get(&label[i]).unwrap_or(&0) {
                label[i] = best;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let dir_of = |p: &str| p.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_else(|| ".".into());
    let mut size: HashMap<usize, usize> = HashMap::new();
    for i in 0..n {
        if !adj[i].is_empty() {
            *size.entry(label[i]).or_default() += 1;
        }
    }
    // key: ("g", label) for a real group, ("d", dir) for loners
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for i in 0..n {
        let key = if adj[i].is_empty() || size[&label[i]] < 2 { format!("d:{}", dir_of(&ids[i].1)) } else { format!("g:{}", label[i]) };
        groups.entry(key).or_default().push(i);
    }
    let mut order: Vec<(String, Vec<usize>)> = groups.into_iter().collect();
    order.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    c.execute("DELETE FROM communities", [])?;
    for (cid, (key, members)) in order.iter().enumerate() {
        let cid = cid as i64 + 1;
        let name = if let Some(d) = key.strip_prefix("d:") {
            d.to_string()
        } else {
            let mut dirs: HashMap<String, usize> = HashMap::new();
            for &m in members {
                *dirs.entry(dir_of(&ids[m].1)).or_default() += 1;
            }
            let top = dirs.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|x| x.0.clone()).unwrap_or_default();
            let hub = members.iter().max_by_key(|&&m| (adj[m].values().sum::<u32>(), std::cmp::Reverse(m))).unwrap();
            let stem = ids[*hub].1.rsplit('/').next().unwrap_or("");
            format!("{top} ({stem})")
        };
        for &m in members {
            c.execute("UPDATE files SET community=? WHERE id=?", params![cid, ids[m].0])?;
        }
        c.execute("INSERT INTO communities(id,name,files,nodes) VALUES(?,?,?,0)", params![cid, name, members.len() as i64])?;
    }
    c.execute("UPDATE nodes SET community=(SELECT community FROM files WHERE files.id=nodes.file_id)", [])?;
    c.execute("UPDATE communities SET nodes=(SELECT count(*) FROM nodes WHERE nodes.community=communities.id)", [])?;
    Ok(())
}
