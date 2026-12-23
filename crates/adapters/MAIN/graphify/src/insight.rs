//! What the original graphify reports besides the graph itself, plus file-to-file flow: which files a file
//! needs and who needs it (`deps`), the chain between two files (`filepath`), the god nodes, the surprising
//! links, the questions the graph can answer (`questions`) and all of it on one page (`report`).
//! Everything is computed from the shard; nothing parses source again.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use anyhow::{Result, bail};
use rusqlite::Connection;

use crate::arch::{self, G, is_test};
use crate::tools::{open, rows};

/// A file by exact path, or by a path ending (`src/main.rs`, `main.rs`) when that is unambiguous.
fn file(g: &G, q: &str) -> Result<usize> {
    let q = q.trim().trim_start_matches("./");
    if let Some(i) = g.files.iter().position(|f| f.path == q) {
        return Ok(i);
    }
    let hits: Vec<usize> = g.files.iter().enumerate().filter(|(_, f)| f.path.ends_with(&format!("/{q}")) || f.path.ends_with(q)).map(|x| x.0).collect();
    match hits.len() {
        0 => bail!("no file '{q}' (markdown is left out of the file graph)"),
        1 => Ok(hits[0]),
        n => bail!("'{q}' matches {n} files, pass more of the path: {}", hits.iter().take(6).map(|&i| g.files[i].path.as_str()).collect::<Vec<_>>().join(", ")),
    }
}

fn adj(g: &G) -> (Vec<Vec<(usize, i64)>>, Vec<Vec<(usize, i64)>>) {
    let (mut out, mut inn) = (vec![Vec::new(); g.files.len()], vec![Vec::new(); g.files.len()]);
    for &(a, b, w) in &g.edges {
        out[a].push((b, w));
        inn[b].push((a, w));
    }
    (out, inn)
}

/// Kinds of the links between two files, as `imports 2, calls 5`.
fn kinds(c: &Connection, a: &str, b: &str) -> String {
    rows(c, "SELECT imports,calls,types FROM file_edges WHERE src=? AND dst=?", &[&a, &b])
        .ok()
        .and_then(|r| r.into_iter().next())
        .map(|r| [("imports", &r[0]), ("calls", &r[1]), ("types", &r[2])].iter().filter(|(_, n)| n.as_str() != "0" && !n.is_empty()).map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", "))
        .unwrap_or_default()
}

pub fn t_deps(project: Option<&str>, name: &str, depth: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let g = arch::load(&sh.c)?;
    let me = file(&g, name)?;
    let depth = depth.unwrap_or(2).clamp(1, 6);
    let (out, inn) = adj(&g);
    let mut s = format!("{}  ({}, {} lines){}\n", g.files[me].path, g.files[me].lang, g.files[me].lines, if is_test(&g.files[me].path) { "  [test]" } else { "" });
    for (title, graph) in [("needs", &out), ("needed by", &inn)] {
        let mut dist: HashMap<usize, usize> = HashMap::from([(me, 0)]);
        let mut q = VecDeque::from([me]);
        let mut order = Vec::new();
        while let Some(n) = q.pop_front() {
            let d = dist[&n];
            if d >= depth {
                continue;
            }
            for &(m, _) in &graph[n] {
                if !dist.contains_key(&m) {
                    dist.insert(m, d + 1);
                    order.push(m);
                    q.push_back(m);
                }
            }
        }
        if order.is_empty() {
            s += &format!("{title}: nothing\n");
            continue;
        }
        let direct = order.iter().filter(|m| dist[m] == 1).count();
        s += &format!("{title}: {direct} directly, {} within {depth} hops\n", order.len());
        let mut direct_l: Vec<&(usize, i64)> = graph[me].iter().collect();
        direct_l.sort_by_key(|x| (std::cmp::Reverse(x.1), g.files[x.0].path.clone()));
        for &&(m, w) in direct_l.iter().take(25) {
            let (a, b) = if title == "needs" { (&g.files[me].path, &g.files[m].path) } else { (&g.files[m].path, &g.files[me].path) };
            s += &format!("  {}\t{}{}\t{}\n", g.files[m].path, w, if is_test(&g.files[m].path) { " [test]" } else { "" }, kinds(&sh.c, a, b));
        }
        if direct_l.len() > 25 {
            s += &format!("  +{} more directly\n", direct_l.len() - 25);
        }
        let deeper: Vec<&usize> = order.iter().filter(|m| dist[m] > 1).collect();
        if !deeper.is_empty() {
            let mut by: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
            for &&m in &deeper {
                by.entry(dist[&m]).or_default().push(g.files[m].path.as_str());
            }
            for (d, v) in by {
                s += &format!("  hop {d}: {}{}\n", v.iter().take(8).copied().collect::<Vec<_>>().join(", "), if v.len() > 8 { format!(" +{}", v.len() - 8) } else { String::new() });
            }
        }
    }
    let (comp, n) = arch::scc(&out.iter().map(|v| v.iter().map(|x| x.0).collect()).collect::<Vec<_>>());
    let mine = comp[me];
    let size = comp.iter().filter(|&&c| c == mine).count();
    if n > 0 && size > 1 {
        s += &format!("cycle: in a dependency cycle with {} other files\n", size - 1);
    }
    Ok(s)
}

pub fn t_filepath(project: Option<&str>, from: &str, to: &str) -> Result<String> {
    let sh = open(project)?;
    let g = arch::load(&sh.c)?;
    let (a, b) = (file(&g, from)?, file(&g, to)?);
    let (out, inn) = adj(&g);
    // forward first (a needs ... needs b), then the other way, then ignoring direction
    for (label, step) in [("a needs b", 0), ("b needs a", 1), ("linked, direction ignored", 2)] {
        let (s, t) = if step == 1 { (b, a) } else { (a, b) };
        let mut prev: HashMap<usize, usize> = HashMap::new();
        let mut q = VecDeque::from([s]);
        let mut seen = HashSet::from([s]);
        while let Some(n) = q.pop_front() {
            if n == t {
                break;
            }
            let nb: Vec<usize> = if step == 2 { out[n].iter().chain(inn[n].iter()).map(|x| x.0).collect() } else { out[n].iter().map(|x| x.0).collect() };
            for m in nb {
                if seen.insert(m) {
                    prev.insert(m, n);
                    q.push_back(m);
                }
            }
        }
        if s == t || prev.contains_key(&t) {
            let mut chain = vec![t];
            while let Some(&p) = prev.get(chain.last().unwrap()) {
                chain.push(p);
            }
            chain.reverse();
            return Ok(format!("{label}, {} hops\n{}\n", chain.len() - 1, chain.iter().map(|&i| g.files[i].path.as_str()).collect::<Vec<_>>().join("\n -> ")));
        }
    }
    Ok("no chain: the two files are not connected by imports, calls or type links\n".into())
}

/// Symbols that most code leans on: callers, users and subtypes counted by distinct files, resolved links only.
pub fn t_god(project: Option<&str>, limit: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let c = &sh.c;
    let n = limit.unwrap_or(10).clamp(1, 50);
    let mut s = String::from("god nodes (most depended on; refs / files / community)\n");
    for r in rows(
        c,
        "SELECT d.qname,d.kind,df.path||':'||d.line,count(*) c,count(DISTINCT s.file_id) fs,coalesce(cm.name,'') FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst JOIN files df ON df.id=d.file_id
         LEFT JOIN communities cm ON cm.id=d.community WHERE e.kind IN ('calls','references','extends','implements') AND e.conf<>'ambiguous' AND d.kind NOT IN ('file','heading')
         GROUP BY d.id ORDER BY fs DESC, c DESC LIMIT ?",
        &[&(n as i64)],
    )? {
        s += &format!("{}\t{}\t{}\t{} / {}\t{}\n", r[0], r[1], r[2], r[3], r[4], r[5]);
    }
    s += "hub files (fan-in / fan-out)\n";
    for r in rows(
        c,
        "SELECT f.path, (SELECT count(*) FROM file_edges WHERE dst=f.path), (SELECT count(*) FROM file_edges WHERE src=f.path) FROM files f WHERE f.lang<>'md'
         ORDER BY 2+3 DESC LIMIT ?",
        &[&(n as i64)],
    )? {
        s += &format!("{}\t{} / {}\n", r[0], r[1], r[2]);
    }
    Ok(s)
}

struct Link {
    src: i64,
    dst: i64,
    kind: String,
    conf: String,
}

/// Links that cross what the code is otherwise split by: community, language, and edges that hang on a hub from the edge of the graph.
pub fn t_surprising(project: Option<&str>, limit: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let c = &sh.c;
    let n = limit.unwrap_or(10).clamp(1, 50);
    let info: HashMap<i64, (i64, String, String, String)> = rows(c, "SELECT n.id,coalesce(n.community,-1),f.lang,f.path||':'||n.line,n.qname FROM nodes n JOIN files f ON f.id=n.file_id WHERE n.kind<>'file'", &[])?
        .into_iter()
        .filter_map(|r| Some((r[0].parse().ok()?, (r[1].parse().ok()?, r[2].clone(), r[3].clone(), r[4].clone()))))
        .collect();
    let links: Vec<Link> = rows(c, "SELECT src,dst,kind,conf FROM edges WHERE kind<>'imports'", &[])?
        .into_iter()
        .filter_map(|r| Some(Link { src: r[0].parse().ok()?, dst: r[1].parse().ok()?, kind: r[2].clone(), conf: r[3].clone() }))
        .collect();
    let mut deg: HashMap<i64, usize> = HashMap::new();
    let mut pair: HashMap<(i64, i64), usize> = HashMap::new();
    for l in &links {
        *deg.entry(l.src).or_default() += 1;
        *deg.entry(l.dst).or_default() += 1;
        if let (Some(a), Some(b)) = (info.get(&l.src), info.get(&l.dst)) {
            *pair.entry((a.0.min(b.0), a.0.max(b.0))).or_default() += 1;
        }
    }
    let mut ds: Vec<usize> = deg.values().copied().collect();
    ds.sort_unstable();
    let hub = ds.get(ds.len() * 9 / 10).copied().unwrap_or(5).max(5);
    let mut scored: Vec<(i32, String)> = Vec::new();
    for l in &links {
        let (Some(a), Some(b)) = (info.get(&l.src), info.get(&l.dst)) else { continue };
        let mut score = 0;
        let mut why = Vec::new();
        if a.0 != b.0 && a.0 >= 0 && b.0 >= 0 {
            score += 2;
            why.push("crosses communities");
            if pair.get(&(a.0.min(b.0), a.0.max(b.0))).copied().unwrap_or(0) <= 2 {
                score += 2;
                why.push("the only link between them");
            }
        }
        if a.1 != b.1 {
            score += 3;
            why.push("crosses languages");
        }
        if l.conf == "name" || l.conf == "ambiguous" {
            score += 1;
            why.push(if l.conf == "name" { "INFERRED" } else { "AMBIGUOUS" });
        }
        if deg.get(&l.src).copied().unwrap_or(0) <= 2 && deg.get(&l.dst).copied().unwrap_or(0) >= hub {
            score += 1;
            why.push("edge of the graph into a hub");
        }
        if score >= 3 {
            scored.push((score, format!("{}\t{} -{}-> {}\t{} -> {}\t{}", score, a.3, l.kind, b.3, a.2, b.2, why.join(", "))));
        }
    }
    scored.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(&y.1)));
    if scored.is_empty() {
        return Ok("no surprising links: every relation stays inside its community and language\n".into());
    }
    let mut s = String::from("surprising links (score, from -relation-> to, where, why)\n");
    for (_, l) in scored.iter().take(n) {
        s += l;
        s.push('\n');
    }
    Ok(s)
}

/// Questions the graph can answer, found from the graph itself.
pub fn t_questions(project: Option<&str>, limit: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let c = &sh.c;
    let n = limit.unwrap_or(3).clamp(1, 10) as i64;
    let mut s = String::new();
    for r in rows(c, "SELECT d.qname,count(*),count(DISTINCT s.file_id) FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst WHERE e.kind IN ('calls','references','extends','implements') AND e.conf<>'ambiguous' AND d.kind NOT IN ('file','heading') GROUP BY d.id ORDER BY 3 DESC LIMIT ?", &[&n])? {
        s += &format!("- What breaks if `{}` changes? Used {} times in {} files -> impact {}\n", r[0], r[1], r[2], r[0]);
    }
    for r in rows(
        c,
        "SELECT d.qname,count(DISTINCT s.community) k,group_concat(DISTINCT cs.name) FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst LEFT JOIN communities cs ON cs.id=s.community
         WHERE e.kind IN ('calls','references') AND e.conf<>'ambiguous' AND d.kind NOT IN ('file','heading') GROUP BY d.id HAVING k>=3 ORDER BY k DESC LIMIT ?",
        &[&n],
    )? {
        s += &format!("- Why does `{}` serve {} communities ({})? A bridge like this is a candidate for a boundary.\n", r[0], r[1], r[2].chars().take(80).collect::<String>());
    }
    for r in rows(
        c,
        "SELECT s.qname,sf.path||':'||e.line,(SELECT count(*) FROM edges x WHERE x.src=e.src AND x.kind=e.kind AND x.line=e.line) FROM edges e JOIN nodes s ON s.id=e.src JOIN files sf ON sf.id=s.file_id WHERE e.conf='ambiguous' AND e.kind='calls' GROUP BY e.src,e.line LIMIT ?",
        &[&n],
    )? {
        s += &format!("- Which target does the call in `{}` at {} mean? {} candidates by name -> trace {}\n", r[0], r[1], r[2], r[0]);
    }
    let g = arch::load(c)?;
    let (out, inn) = adj(&g);
    let (comp, k) = arch::scc(&out.iter().map(|v| v.iter().map(|x| x.0).collect()).collect::<Vec<_>>());
    let mut sizes: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, &cc) in comp.iter().enumerate() {
        sizes.entry(cc).or_default().push(i);
    }
    let mut cyc: Vec<&Vec<usize>> = sizes.values().filter(|v| v.len() > 1).collect();
    cyc.sort_by_key(|v| std::cmp::Reverse(v.len()));
    let _ = k;
    for v in cyc.iter().take(n as usize) {
        s += &format!("- Can the cycle of {} files ({}, ...) be broken? -> deps {}\n", v.len(), g.files[v[0]].path, g.files[v[0]].path);
    }
    let lone: Vec<&str> = g.files.iter().enumerate().filter(|(i, f)| out[*i].is_empty() && inn[*i].is_empty() && !is_test(&f.path) && f.lines > 20).map(|(_, f)| f.path.as_str()).take(n as usize).collect();
    for p in lone {
        s += &format!("- Is `{p}` dead or loaded by name (plugin, config, script)? Nothing in the project links to it.\n");
    }
    if s.is_empty() {
        s = "the graph is too small or too clean to suggest questions\n".into();
    }
    Ok(s)
}

/// One page, like GRAPH_REPORT.md of the original: shape, god nodes, surprises, questions.
pub fn t_report(project: Option<&str>) -> Result<String> {
    let mut s = crate::tools::t_overview(project)?;
    s += "\n## ";
    s += &t_god(project, Some(8))?;
    s += "\n## ";
    s += &t_surprising(project, Some(6))?;
    s += "\n## questions\n";
    s += &t_questions(project, Some(2))?;
    Ok(s)
}
