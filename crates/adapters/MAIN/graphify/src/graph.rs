//! `map view=graph.json`: the symbol graph as JSON for the dashboard. The widget used to page the same rows out of
//! `sql`, 6000 characters at a time; here the rows are read once, ranked by degree and cut to what can be drawn.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};
use rusqlite::{Connection, params_from_iter};
use serde_json::json;

use crate::tools::{open, pick};

pub const MAX_NODES: usize = 1500;
pub const MAX_EDGES: usize = 6000;
/// what a reader wants to see as a node: file, note, cite, impl, mod, heading and section kinds stay out
const DEFAULT_KINDS: &[&str] = &["fn", "method", "struct", "class", "trait", "enum", "module"];

struct Nd {
    id: i64,
    name: String,
    kind: String,
    file: String,
    line: i64,
    end: i64,
    comm: Option<i64>,
}

/// Nodes the focus names: a node id, a file, a folder prefix or a symbol name. None for an unknown focus.
fn seeds(c: &Connection, root: &str, focus: &str, by_id: &HashMap<i64, usize>, nodes: &[Nd]) -> Result<Option<Vec<i64>>> {
    let f = focus.trim().trim_start_matches("./");
    let f = f.strip_prefix(root).map(|r| r.trim_start_matches('/')).unwrap_or(f).trim_end_matches('/');
    if f.is_empty() {
        return Ok(None);
    }
    if let Ok(id) = f.parse::<i64>() {
        if by_id.contains_key(&id) {
            return Ok(Some(vec![id]));
        }
        // a file node id means the file's symbols
        let file: Option<String> = c.query_row("SELECT f.path FROM nodes n JOIN files f ON f.id=n.file_id WHERE n.id=?1 AND n.kind='file'", [id], |r| r.get(0)).ok();
        if let Some(p) = file {
            return Ok(Some(nodes.iter().filter(|n| n.file == p).map(|n| n.id).collect()));
        }
    }
    let dir = format!("{f}/");
    let exact: Vec<i64> = nodes.iter().filter(|n| n.file == f).map(|n| n.id).collect();
    if !exact.is_empty() {
        return Ok(Some(exact));
    }
    let under: Vec<i64> = nodes.iter().filter(|n| n.file.starts_with(&dir)).map(|n| n.id).collect();
    if !under.is_empty() {
        return Ok(Some(under));
    }
    // a file or folder that is indexed but has no drawable symbol is not an unknown focus
    let known: i64 = c.query_row("SELECT count(*) FROM files WHERE path=?1 OR path LIKE ?2", rusqlite::params![f, format!("{dir}%")], |r| r.get(0)).unwrap_or(0);
    if known > 0 {
        return Ok(Some(Vec::new()));
    }
    let hits = pick(c, f)?;
    match hits.len() {
        0 => Ok(None),
        1 if by_id.contains_key(&hits[0].0) => Ok(Some(vec![hits[0].0])),
        1 => bail!("'{f}' is not one of the drawn kinds; pass kinds=... to include it"),
        k => bail!("{k} symbols are called '{f}': pass one id, e.g. focus={}", hits[0].0),
    }
}

/// `focus`: folder prefix, file path, symbol id or name. `depth` 1..=2 hops around it. `n` nodes at most, the most
/// connected first, the focus always. `kinds`: comma separated node kinds.
pub fn t_graph(project: Option<&str>, focus: Option<&str>, depth: Option<usize>, n: Option<usize>, kinds: Option<&str>) -> Result<String> {
    let sh = open(project)?;
    let c = &sh.c;
    let depth = depth.unwrap_or(1).clamp(1, 2);
    let n = n.unwrap_or(400).clamp(1, MAX_NODES);
    let kinds: Vec<String> = match kinds.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => k.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        None => DEFAULT_KINDS.iter().map(|k| k.to_string()).collect(),
    };
    if kinds.iter().any(|k| !k.chars().all(|ch| ch.is_ascii_lowercase() || ch == '_')) {
        bail!("kinds is a comma separated list like fn,method,struct");
    }
    let marks = vec!["?"; kinds.len()].join(",");
    let mut nodes: Vec<Nd> = Vec::new();
    {
        let mut st = c.prepare(&format!("SELECT n.id,n.name,n.kind,f.path,coalesce(n.line,0),coalesce(n.end_line,n.line,0),n.community FROM nodes n JOIN files f ON f.id=n.file_id WHERE n.kind IN ({marks}) ORDER BY n.id"))?;
        let mut r = st.query(params_from_iter(kinds.iter()))?;
        while let Some(x) = r.next()? {
            nodes.push(Nd { id: x.get(0)?, name: x.get(1)?, kind: x.get(2)?, file: x.get(3)?, line: x.get(4)?, end: x.get(5)?, comm: x.get(6)? });
        }
    }
    let by_id: HashMap<i64, usize> = nodes.iter().enumerate().map(|(i, x)| (x.id, i)).collect();
    // file-to-file imports are drawn by the file view; here only links between the nodes above
    let mut edges: Vec<(i64, i64, String, String)> = Vec::new();
    {
        let mut st = c.prepare("SELECT src,dst,kind,conf FROM edges WHERE kind<>'imports' AND src<>dst ORDER BY src,dst,kind")?;
        let mut r = st.query([])?;
        while let Some(x) = r.next()? {
            let (s, t): (i64, i64) = (x.get(0)?, x.get(1)?);
            if by_id.contains_key(&s) && by_id.contains_key(&t) {
                edges.push((s, t, x.get(2)?, x.get(3)?));
            }
        }
    }
    let mut degree: HashMap<i64, usize> = HashMap::new();
    for e in &edges {
        *degree.entry(e.0).or_default() += 1;
        *degree.entry(e.1).or_default() += 1;
    }
    let deg = |id: i64| degree.get(&id).copied().unwrap_or(0);

    let focus = focus.map(str::trim).filter(|f| !f.is_empty());
    let seed: HashSet<i64> = match focus {
        None => HashSet::new(),
        Some(f) => match seeds(c, &sh.root.to_string_lossy(), f, &by_id, &nodes)? {
            Some(s) => s.into_iter().collect(),
            None => bail!("no file, folder or symbol '{f}' in this project"),
        },
    };
    // the focus and what is within `depth` hops of it; without a focus, everything
    let mut keep: HashSet<i64> = if focus.is_none() { nodes.iter().map(|x| x.id).collect() } else { seed.clone() };
    if focus.is_some() {
        let mut adj: HashMap<i64, Vec<i64>> = HashMap::new();
        for e in &edges {
            adj.entry(e.0).or_default().push(e.1);
            adj.entry(e.1).or_default().push(e.0);
        }
        let mut front: Vec<i64> = seed.iter().copied().collect();
        for _ in 0..depth {
            let mut next = Vec::new();
            for id in &front {
                for &o in adj.get(id).into_iter().flatten() {
                    if keep.insert(o) {
                        next.push(o);
                    }
                }
            }
            front = next;
        }
    }
    let total_nodes = keep.len();
    let total_edges = edges.iter().filter(|e| keep.contains(&e.0) && keep.contains(&e.1)).count();

    let mut ranked: Vec<i64> = keep.iter().copied().collect();
    ranked.sort_by_key(|&id| (!seed.contains(&id), std::cmp::Reverse(deg(id)), id));
    ranked.truncate(n);
    let shown: HashSet<i64> = ranked.iter().copied().collect();

    let mut out_edges: Vec<&(i64, i64, String, String)> = edges.iter().filter(|e| shown.contains(&e.0) && shown.contains(&e.1)).collect();
    if out_edges.len() > MAX_EDGES {
        out_edges.sort_by_key(|e| (!(seed.contains(&e.0) || seed.contains(&e.1)), std::cmp::Reverse(deg(e.0) + deg(e.1)), e.0, e.1));
        out_edges.truncate(MAX_EDGES);
        out_edges.sort_by_key(|e| (e.0, e.1));
    }

    let comm_names: HashMap<i64, (String, i64)> = {
        let mut m = HashMap::new();
        let mut st = c.prepare("SELECT id,coalesce(name,''),coalesce(files,0) FROM communities")?;
        let mut r = st.query([])?;
        while let Some(x) = r.next()? {
            m.insert(x.get::<_, i64>(0)?, (x.get::<_, String>(1)?, x.get::<_, i64>(2)?));
        }
        m
    };
    let mut used: Vec<i64> = ranked.iter().filter_map(|id| nodes[by_id[id]].comm).collect::<HashSet<_>>().into_iter().collect();
    used.sort();
    let communities: Vec<_> = used.iter().map(|id| json!({"id": id, "name": comm_names.get(id).map(|x| x.0.as_str()).unwrap_or(""), "files": comm_names.get(id).map(|x| x.1).unwrap_or(0)})).collect();
    let jn: Vec<_> = ranked
        .iter()
        .map(|id| {
            let x = &nodes[by_id[id]];
            json!({"id": x.id, "name": x.name, "kind": x.kind, "file": x.file, "line": x.line, "end_line": x.end, "community": x.comm, "degree": deg(x.id)})
        })
        .collect();
    let je: Vec<_> = out_edges.iter().map(|e| json!({"s": e.0, "t": e.1, "kind": e.2, "conf": e.3})).collect();
    Ok(json!({
        "project": sh.root.to_string_lossy(),
        "focus": focus,
        "total": {"nodes": total_nodes, "edges": total_edges},
        "cut": {"nodes": total_nodes - jn.len(), "edges": total_edges - je.len()},
        "communities": communities,
        "nodes": jn,
        "edges": je,
    })
    .to_string())
}
