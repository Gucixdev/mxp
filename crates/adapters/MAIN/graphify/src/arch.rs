//! Architecture views over the graph: modules and their layers, dependency cycles, entry points, external
//! dependencies from manifests, a file flow diagram (mermaid or JSON) and change impact. All of it is computed
//! from the file-to-file edges of the shard; nothing here parses source again.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::Path;

use anyhow::{Result, bail};
use rusqlite::Connection;
use serde_json::json;

use crate::index::skip_dir;
use crate::tools::{one, open, pick, rows};

pub(crate) struct F {
    pub id: i64,
    pub path: String,
    pub lang: String,
    pub lines: i64,
}

/// Files (markdown left out) and the weighted edges between different files. Only imports and calls or
/// references that resolved to one candidate count, so a name clash does not draw a flow.
pub(crate) struct G {
    pub files: Vec<F>,
    pub edges: Vec<(usize, usize, i64)>,
}

pub fn is_test(p: &str) -> bool {
    let l = p.to_lowercase();
    l.contains("test") || l.contains("/examples/") || l.starts_with("examples/") || l.contains("bench") || l.contains("fixture")
}

pub(crate) fn load(c: &Connection) -> Result<G> {
    let files: Vec<(String, F)> = rows(c, "SELECT id,path,lang,lines FROM files WHERE lang<>'md' ORDER BY path", &[])?
        .into_iter()
        .map(|r| (r[0].clone(), F { id: r[0].parse().unwrap_or(0), path: r[1].clone(), lang: r[2].clone(), lines: r[3].parse().unwrap_or(0) }))
        .collect();
    let idx: HashMap<i64, usize> = files.iter().enumerate().map(|(i, (_, f))| (f.id, i)).collect();
    let mut edges = Vec::new();
    for r in rows(
        c,
        "SELECT s.file_id,d.file_id,count(*) FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst
         WHERE s.file_id<>d.file_id AND (e.kind='imports' OR e.conf IN ('local','unique','near')) GROUP BY 1,2",
        &[],
    )? {
        if let (Some(&a), Some(&b)) = (r[0].parse().ok().and_then(|x| idx.get(&x)), r[1].parse().ok().and_then(|x| idx.get(&x))) {
            edges.push((a, b, r[2].parse().unwrap_or(1)));
        }
    }
    Ok(G { files: files.into_iter().map(|x| x.1).collect(), edges })
}

/// A module per folder, deep enough that no module swallows most of the project: start at the first level and
/// split any folder that holds more than a fifth of the files (or 60) into its sub-folders, down to 5 levels.
fn assign(files: &[F]) -> Vec<String> {
    let limit = (files.len() / 5).max(25).min(60);
    let mut depth: HashMap<String, usize> = HashMap::new();
    let mut names: Vec<String> = files.iter().map(|f| module_of(&f.path, 1)).collect();
    for round in 2..=5 {
        let mut count: HashMap<&str, usize> = HashMap::new();
        for n in &names {
            *count.entry(n.as_str()).or_default() += 1;
        }
        // a project that still has fewer than 6 modules is split further, however small
        let cut = if count.len() < 6 { (files.len() / 10).max(6).min(limit) } else { limit };
        let big: HashSet<String> = count.into_iter().filter(|(_, c)| *c > cut).map(|(n, _)| n.to_string()).collect();
        if big.is_empty() {
            break;
        }
        for (i, f) in files.iter().enumerate() {
            if big.contains(&names[i]) {
                let deeper = module_of(&f.path, round);
                if deeper != names[i] {
                    depth.insert(deeper.clone(), round);
                    names[i] = deeper;
                }
            }
        }
    }
    names
}

fn module_of(path: &str, k: usize) -> String {
    let segs: Vec<&str> = path.split('/').collect();
    let dirs = &segs[..segs.len() - 1];
    if dirs.is_empty() { ".".into() } else { dirs[..dirs.len().min(k)].join("/") }
}

/// Packages with a name other code can depend on: (folder, normalized name, normalized dependency names).
pub fn packages(root: &Path) -> Vec<(String, String, HashSet<String>)> {
    let norm = |s: &str| s.to_lowercase().replace('-', "_");
    find_manifests(root)
        .into_iter()
        .filter(|m| matches!(m.kind, "cargo" | "npm" | "go") && !m.name.is_empty())
        .map(|m| (m.path.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default(), norm(&m.name), m.deps.iter().map(|d| norm(d)).collect()))
        .collect()
}

/// Strongly connected components, iterative Tarjan. Components come out sinks first.
pub(crate) fn scc(adj: &[Vec<usize>]) -> (Vec<usize>, usize) {
    let n = adj.len();
    let (mut index, mut low) = (vec![usize::MAX; n], vec![0usize; n]);
    let (mut on, mut comp) = (vec![false; n], vec![usize::MAX; n]);
    let (mut st, mut next, mut nc) = (Vec::new(), 0usize, 0usize);
    for r in 0..n {
        if index[r] != usize::MAX {
            continue;
        }
        let mut call: Vec<(usize, usize)> = vec![(r, 0)];
        index[r] = next;
        low[r] = next;
        next += 1;
        st.push(r);
        on[r] = true;
        while let Some(&(v, i)) = call.last() {
            if i < adj[v].len() {
                call.last_mut().unwrap().1 += 1;
                let w = adj[v][i];
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    st.push(w);
                    on[w] = true;
                    call.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                if low[v] == index[v] {
                    loop {
                        let w = st.pop().unwrap();
                        on[w] = false;
                        comp[w] = nc;
                        if w == v {
                            break;
                        }
                    }
                    nc += 1;
                }
                call.pop();
                if let Some(&(p, _)) = call.last() {
                    low[p] = low[p].min(low[v]);
                }
            }
        }
    }
    (comp, nc)
}

/// Layer of every node: 0 = uses nothing outside its own cycle (foundation), higher = sits on top of lower ones.
fn layers(adj: &[Vec<usize>]) -> (Vec<usize>, Vec<usize>, usize) {
    let (comp, nc) = scc(adj);
    let mut cadj: Vec<HashSet<usize>> = vec![HashSet::new(); nc];
    for (v, ws) in adj.iter().enumerate() {
        for &w in ws {
            if comp[v] != comp[w] {
                cadj[comp[v]].insert(comp[w]);
            }
        }
    }
    let mut lvl = vec![0usize; nc];
    for c in 0..nc {
        lvl[c] = cadj[c].iter().map(|&d| lvl[d] + 1).max().unwrap_or(0);
    }
    (comp.iter().map(|&c| lvl[c]).collect(), comp, nc)
}

struct Mods {
    names: Vec<String>,
    of_file: Vec<usize>,
    edges: HashMap<(usize, usize), i64>,
    layer: Vec<usize>,
    comp: Vec<usize>,
    files: Vec<i64>,
    lines: Vec<i64>,
}

fn modules(g: &G) -> Mods {
    let assigned = assign(&g.files);
    let mut ix: BTreeMap<String, usize> = BTreeMap::new();
    for n in &assigned {
        let l = ix.len();
        ix.entry(n.clone()).or_insert(l);
    }
    let mut names = vec![String::new(); ix.len()];
    for (n, &i) in &ix {
        names[i] = n.clone();
    }
    let of_file: Vec<usize> = assigned.iter().map(|n| ix[n]).collect();
    let mut edges: HashMap<(usize, usize), i64> = HashMap::new();
    for &(a, b, w) in &g.edges {
        if of_file[a] != of_file[b] {
            *edges.entry((of_file[a], of_file[b])).or_default() += w;
        }
    }
    let mut adj = vec![Vec::new(); names.len()];
    for &(a, b) in edges.keys() {
        adj[a].push(b);
    }
    let (layer, comp, _) = layers(&adj);
    let (mut files, mut lines) = (vec![0; names.len()], vec![0; names.len()]);
    for (i, f) in g.files.iter().enumerate() {
        files[of_file[i]] += 1;
        lines[of_file[i]] += f.lines;
    }
    Mods { names, of_file, edges, layer, comp, files, lines }
}

// ---- manifests: what the project depends on from outside ------------------------------------------------------

pub(crate) struct Manifest {
    pub path: String,
    pub kind: &'static str,
    pub name: String,
    pub deps: Vec<String>,
    pub local: Vec<String>,
    pub bins: Vec<String>,
}

pub(crate) fn find_manifests(root: &Path) -> Vec<Manifest> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if depth < 4 && !skip_dir(&name) && !name.starts_with('.') {
                    stack.push((p, depth + 1));
                }
                continue;
            }
            let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().into_owned();
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            if text.len() > 400_000 {
                continue;
            }
            let m = match name.as_str() {
                "Cargo.toml" => Some(cargo(&text, &rel)),
                "package.json" => package_json(&text, &rel),
                "go.mod" => Some(go_mod(&text, &rel)),
                "pyproject.toml" => Some(pyproject(&text, &rel)),
                "requirements.txt" => Some(Manifest { path: rel.clone(), kind: "pip", name: String::new(), deps: text.lines().map(|l| l.split(['=', '<', '>', '~', '[', ';', ' ', '#']).next().unwrap_or("").trim().to_string()).filter(|l| !l.is_empty() && !l.starts_with('-')).collect(), local: vec![], bins: vec![] }),
                _ => None,
            };
            out.extend(m);
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn cargo(text: &str, rel: &str) -> Manifest {
    let (mut section, mut name) = (String::new(), String::new());
    let (mut deps, mut local, mut bins) = (Vec::new(), Vec::new(), Vec::new());
    for l in text.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            section = l.trim_matches(['[', ']']).to_string();
            if let Some(d) = section.strip_prefix("dependencies.").or_else(|| section.strip_prefix("workspace.dependencies.")) {
                deps.push(d.to_string());
            }
            continue;
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        let (k, v) = (k.trim().trim_matches('"'), v.trim());
        match section.as_str() {
            "package" if k == "name" => name = v.trim_matches('"').to_string(),
            "bin" | "[bin" if k == "name" => bins.push(v.trim_matches('"').to_string()),
            s if s.ends_with("dependencies") && !s.starts_with("workspace.metadata") => {
                let k = k.split('.').next().unwrap_or(k).to_string();
                if v.contains("path") {
                    local.push(k.clone());
                }
                deps.push(k);
            }
            _ => {}
        }
    }
    Manifest { path: rel.into(), kind: "cargo", name, deps, local, bins }
}

fn package_json(text: &str, rel: &str) -> Option<Manifest> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let keys = |k: &str| v.get(k).and_then(|x| x.as_object()).map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    let mut bins = keys("scripts").into_iter().filter(|s| matches!(s.as_str(), "start" | "dev" | "build" | "serve")).map(|s| format!("npm run {s}")).collect::<Vec<_>>();
    if let Some(m) = v.get("main").and_then(|m| m.as_str()) {
        bins.push(format!("main {m}"));
    }
    Some(Manifest { path: rel.into(), kind: "npm", name: v.get("name").and_then(|n| n.as_str()).unwrap_or("").into(), deps: keys("dependencies"), local: vec![], bins })
}

fn go_mod(text: &str, rel: &str) -> Manifest {
    let mut name = String::new();
    let (mut deps, mut inb) = (Vec::new(), false);
    for l in text.lines() {
        let l = l.trim();
        if let Some(m) = l.strip_prefix("module ") {
            name = m.trim().into();
        } else if l.starts_with("require (") {
            inb = true;
        } else if l == ")" {
            inb = false;
        } else if let Some(r) = l.strip_prefix("require ") {
            deps.push(r.split_whitespace().next().unwrap_or("").into());
        } else if inb && !l.is_empty() && !l.starts_with("//") {
            deps.push(l.split_whitespace().next().unwrap_or("").into());
        }
    }
    Manifest { path: rel.into(), kind: "go", name, deps, local: vec![], bins: vec![] }
}

fn pyproject(text: &str, rel: &str) -> Manifest {
    let (mut name, mut deps, mut inarr) = (String::new(), Vec::new(), false);
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with("name") && name.is_empty() {
            name = t.split('=').nth(1).unwrap_or("").trim().trim_matches('"').into();
        }
        if t.starts_with("dependencies") && t.contains('[') {
            inarr = true;
        }
        if inarr {
            for q in t.split('"').skip(1).step_by(2) {
                deps.push(q.split(['=', '<', '>', '~', '[', ';', ' ', '!']).next().unwrap_or("").trim().to_string());
            }
            if t.contains(']') {
                inarr = false;
            }
        }
    }
    Manifest { path: rel.into(), kind: "python", name, deps: deps.into_iter().filter(|d| !d.is_empty()).collect(), local: vec![], bins: vec![] }
}

// ---- tools --------------------------------------------------------------------------------------------------

fn short(p: &str) -> String {
    let s: Vec<&str> = p.split('/').collect();
    if s.len() > 3 { s[s.len() - 3..].join("/") } else { p.to_string() }
}

/// Entry files: a `main` function, conventional names, and files nothing else uses that use others.
fn entries(c: &Connection, g: &G) -> Result<Vec<(usize, String)>> {
    let mut by_path: HashMap<&str, usize> = HashMap::new();
    for (i, f) in g.files.iter().enumerate() {
        by_path.insert(f.path.as_str(), i);
    }
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |i: usize, why: &str, out: &mut Vec<(usize, String)>| {
        if seen.insert(i) {
            out.push((i, why.to_string()));
        }
    };
    for r in rows(c, "SELECT f.path FROM nodes n JOIN files f ON f.id=n.file_id WHERE n.kind IN ('fn','method') AND n.name='main' ORDER BY f.path", &[])? {
        if !is_test(&r[0]) {
            if let Some(&i) = by_path.get(r[0].as_str()) {
                add(i, "fn main", &mut out);
            }
        }
    }
    for (i, f) in g.files.iter().enumerate() {
        let base = f.path.rsplit('/').next().unwrap_or("");
        let stem = base.split('.').next().unwrap_or("");
        let shallow = f.path.matches('/').count() <= 3;
        if !is_test(&f.path) && shallow && (matches!(stem, "main" | "index" | "app" | "server" | "cli" | "__main__" | "manage" | "lib" | "mod" | "init" | "autoload") || base == "main.rs") && matches!(base, "main.rs" | "lib.rs" | "main.py" | "__main__.py" | "app.py" | "manage.py" | "cli.py" | "server.py" | "index.js" | "index.ts" | "main.js" | "main.ts" | "app.js" | "app.ts" | "server.js" | "server.ts" | "cli.js" | "main.go" | "main.c" | "main.cpp" | "Main.java" | "Program.cs" | "main.gd" | "autoload.php" | "index.php") {
            add(i, "by name", &mut out);
        }
    }
    let (mut indeg, mut outdeg) = (vec![0usize; g.files.len()], vec![0usize; g.files.len()]);
    for &(a, b, _) in &g.edges {
        outdeg[a] += 1;
        indeg[b] += 1;
    }
    let mut roots: Vec<usize> = (0..g.files.len()).filter(|&i| indeg[i] == 0 && outdeg[i] > 1 && !is_test(&g.files[i].path)).collect();
    roots.sort_by_key(|&i| std::cmp::Reverse(outdeg[i]));
    for i in roots.into_iter().take(5) {
        add(i, "nothing uses it", &mut out);
    }
    Ok(out)
}

pub fn t_architecture(project: Option<&str>) -> Result<String> {
    let sh = open(project)?;
    let c = &sh.c;
    let g = load(c)?;
    if g.files.is_empty() {
        bail!("no source files indexed");
    }
    let m = modules(&g);
    let mut s = format!("{}\n", sh.root.display());
    let total_lines: i64 = g.files.iter().map(|f| f.lines).sum();
    let mut langs: BTreeMap<&str, i64> = BTreeMap::new();
    for f in &g.files {
        *langs.entry(f.lang.as_str()).or_default() += f.lines;
    }
    let mut lv: Vec<_> = langs.into_iter().collect();
    lv.sort_by_key(|x| std::cmp::Reverse(x.1));
    s += &format!("{} files, {} lines, {} modules; {}\n", g.files.len(), total_lines, m.names.len(), lv.iter().map(|(l, n)| format!("{l} {}%", n * 100 / total_lines.max(1))).collect::<Vec<_>>().join(", "));

    // manifests
    let mans = find_manifests(&sh.root);
    if !mans.is_empty() {
        s += "\nbuilt with (manifests):\n";
        let mut ext: HashMap<&str, usize> = HashMap::new();
        for mf in &mans {
            let ext_deps: Vec<&String> = mf.deps.iter().filter(|d| !mf.local.contains(d)).collect();
            for d in &ext_deps {
                *ext.entry(d.as_str()).or_default() += 1;
            }
            s += &format!("  {} [{}] {}: {} external deps{}{}\n", mf.path, mf.kind, mf.name, ext_deps.len(), if mf.local.is_empty() { String::new() } else { format!(", {} local ({})", mf.local.len(), mf.local.join(", ")) }, if mf.bins.is_empty() { String::new() } else { format!("; runs: {}", mf.bins.join(", ")) });
        }
        let mut e: Vec<_> = ext.into_iter().collect();
        e.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        if !e.is_empty() {
            s += &format!("  shared by most manifests / all: {}\n", e.iter().take(14).map(|x| x.0).collect::<Vec<_>>().join(", "));
        }
    }

    // entry points and the flow out of them
    let ent = entries(c, &g)?;
    if !ent.is_empty() {
        s += "\nentry points:\n";
        for (i, why) in ent.iter().take(8) {
            s += &format!("  {}\t{}\n", g.files[*i].path, why);
        }
    }

    // layers
    let mut by_layer: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, &l) in m.layer.iter().enumerate() {
        by_layer.entry(l).or_default().push(i);
    }
    s += "\nlayers (top = entry and glue, bottom = depends on nothing else here):\n";
    for (l, mods) in by_layer.iter().rev() {
        let mut ms = mods.clone();
        ms.sort_by_key(|&i| std::cmp::Reverse(m.lines[i]));
        s += &format!("  L{l}: {}\n", ms.iter().take(10).map(|&i| format!("{} ({}f)", m.names[i], m.files[i])).collect::<Vec<_>>().join(", "));
    }
    // module cycles
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, &cm) in m.comp.iter().enumerate() {
        groups.entry(cm).or_default().push(i);
    }
    let mut cyc: Vec<Vec<usize>> = groups.into_values().filter(|v| v.len() > 1).collect();
    cyc.sort_by_key(|v| std::cmp::Reverse(v.len()));
    if cyc.is_empty() {
        s += "module cycles: none\n";
    } else {
        for v in cyc.iter().take(3) {
            s += &format!("module cycle ({}): {}\n", v.len(), v.iter().take(8).map(|&i| m.names[i].as_str()).collect::<Vec<_>>().join(" <-> "));
        }
    }
    // file cycles
    let mut adj = vec![Vec::new(); g.files.len()];
    for &(a, b, _) in &g.edges {
        adj[a].push(b);
    }
    let (fc, nfc) = scc(&adj);
    let mut fg: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, &x) in fc.iter().enumerate() {
        fg.entry(x).or_default().push(i);
    }
    let mut fcyc: Vec<Vec<usize>> = fg.into_values().filter(|v| v.len() > 1).collect();
    fcyc.sort_by_key(|v| std::cmp::Reverse(v.len()));
    let _ = nfc;
    if fcyc.is_empty() {
        s += "file cycles: none\n";
    } else {
        s += &format!("file cycles: {} group(s), largest {} files: {}\n", fcyc.len(), fcyc[0].len(), fcyc[0].iter().take(5).map(|&i| short(&g.files[i].path)).collect::<Vec<_>>().join(", "));
    }

    // heaviest module links
    let mut ml: Vec<_> = m.edges.iter().collect();
    ml.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    s += "\nstrongest links between modules (from uses to, weight):\n";
    for ((a, b), w) in ml.into_iter().take(8) {
        s += &format!("  {} -> {}\t{w}\n", m.names[*a], m.names[*b]);
    }

    // hubs
    let (mut fin, mut fout) = (vec![0usize; g.files.len()], vec![0usize; g.files.len()]);
    for &(a, b, _) in &g.edges {
        fout[a] += 1;
        fin[b] += 1;
    }
    let mut hi: Vec<usize> = (0..g.files.len()).filter(|&i| !is_test(&g.files[i].path)).collect();
    hi.sort_by_key(|&i| std::cmp::Reverse(fin[i]));
    s += "\nused by most files:\n";
    for &i in hi.iter().take(6).filter(|&&i| fin[i] > 0) {
        s += &format!("  {}\t{} files use it, {} lines\n", g.files[i].path, fin[i], g.files[i].lines);
    }
    hi.sort_by_key(|&i| std::cmp::Reverse(fout[i]));
    s += "uses most files (coordinators or god files):\n";
    for &i in hi.iter().take(5).filter(|&&i| fout[i] > 0) {
        s += &format!("  {}\tuses {} files, {} lines\n", g.files[i].path, fout[i], g.files[i].lines);
    }

    // flow out of the first entry
    if let Some((e, _)) = ent.first() {
        let mut out_adj: Vec<Vec<(usize, i64)>> = vec![Vec::new(); g.files.len()];
        for &(a, b, w) in &g.edges {
            out_adj[a].push((b, w));
        }
        for v in &mut out_adj {
            v.sort_by_key(|x| std::cmp::Reverse(x.1));
        }
        s += &format!("\nflow out of {} (who it uses, strongest first, 3 levels):\n", g.files[*e].path);
        let mut seen = HashSet::from([*e]);
        let mut q = VecDeque::from([(*e, 0usize)]);
        let mut lines = 0;
        while let Some((f, d)) = q.pop_front() {
            if d >= 3 || lines >= 22 {
                break;
            }
            let kids: Vec<usize> = out_adj[f].iter().map(|x| x.0).filter(|x| seen.insert(*x)).take(6).collect();
            if kids.is_empty() {
                continue;
            }
            s += &format!("  {}{} -> {}\n", "  ".repeat(d), short(&g.files[f].path), kids.iter().map(|&k| short(&g.files[k].path)).collect::<Vec<_>>().join(", "));
            lines += 1;
            for kd in kids {
                q.push_back((kd, d + 1));
            }
        }
    }

    // unreferenced code
    let dead = rows(
        c,
        "SELECT f.path,n.qname,n.end_line-n.line FROM nodes n JOIN files f ON f.id=n.file_id
         WHERE n.kind IN ('fn','method') AND n.name NOT IN ('main','new','default','fmt','drop','from','into','clone','eq','hash','cmp','init','__init__','setup')
           AND n.name NOT LIKE 'test%' AND f.path NOT LIKE '%test%' AND f.path NOT LIKE '%example%' AND f.path NOT LIKE '%bench%'
           AND NOT EXISTS (SELECT 1 FROM edges e WHERE e.dst=n.id AND e.kind IN ('calls','references'))
           AND NOT EXISTS (SELECT 1 FROM refs r WHERE r.name=n.name AND r.src<>n.id)",
        &[],
    )?;
    let total_fns: i64 = one(c, "SELECT count(*) FROM nodes WHERE kind IN ('fn','method')");
    s += &format!("\nfunctions nothing in the project names: {} of {} (public API, callbacks and dynamic calls look like this too)\n", dead.len(), total_fns);
    let mut d2 = dead;
    d2.sort_by_key(|r| std::cmp::Reverse(r[2].parse::<i64>().unwrap_or(0)));
    for r in d2.iter().take(5) {
        s += &format!("  {}\t{}\t{} lines\n", r[1], r[0], r[2]);
    }
    Ok(s)
}

fn label(s: &str) -> String {
    s.replace('"', "'").replace(['[', ']', '(', ')', '<', '>', '{', '}'], "")
}

/// How files and folders feed each other, like gitdiagram. `focus` = a path prefix (file level inside it, outside
/// folders collapsed); without it a small project is shown per file and a big one per folder (per file again when no
/// two folders use each other). `format` = "mermaid"
/// (default) or "json" (nodes with layer, edges with weight; for the dashboard).
pub fn t_flow(project: Option<&str>, focus: Option<&str>, format: Option<&str>) -> Result<String> {
    let sh = open(project)?;
    let g = load(&sh.c)?;
    if g.files.is_empty() {
        bail!("no source files indexed");
    }
    let m = modules(&g);
    let ent: HashSet<usize> = entries(&sh.c, &g)?.into_iter().map(|x| x.0).collect();
    let json_out = format == Some("json");
    let focus = focus.map(|f| f.trim_matches('/')).filter(|f| !f.is_empty());
    // node = file (inside focus, or everything when small) or module (outside)
    #[derive(Hash, PartialEq, Eq, Clone)]
    enum N {
        File(usize),
        Mod(usize),
    }
    // folders that never use each other leave the module level without one edge, and so without one node: draw files then
    let file_level = focus.is_some() || g.files.len() <= 45 || m.edges.is_empty();
    let node_of = |i: usize| -> Option<N> {
        match focus {
            Some(f) if g.files[i].path.starts_with(f) => Some(N::File(i)),
            Some(_) => Some(N::Mod(m.of_file[i])),
            None if file_level => Some(N::File(i)),
            None => Some(N::Mod(m.of_file[i])),
        }
    };
    let mut w: HashMap<(N, N), i64> = HashMap::new();
    for &(a, b, n) in &g.edges {
        if let (Some(x), Some(y)) = (node_of(a), node_of(b)) {
            // with a focus only what touches the focus is drawn, the rest of the project stays out
            if x != y && (focus.is_none() || matches!(x, N::File(_)) || matches!(y, N::File(_))) {
                *w.entry((x, y)).or_default() += n;
            }
        }
    }
    if focus.is_some() && !w.keys().any(|(a, b)| matches!(a, N::File(_)) || matches!(b, N::File(_))) && !g.files.iter().any(|f| f.path.starts_with(focus.unwrap())) {
        bail!("no file under '{}'", focus.unwrap());
    }
    let mut edges: Vec<(&(N, N), &i64)> = w.iter().collect();
    edges.sort_by(|a, b| b.1.cmp(a.1));
    edges.truncate(if file_level { 90 } else { 70 });
    let mut nodes: Vec<N> = Vec::new();
    let mut seen = HashSet::new();
    for ((a, b), _) in &edges {
        for n in [a, b] {
            if seen.insert(n.clone()) {
                nodes.push(n.clone());
            }
        }
    }
    if focus.is_some() {
        for (i, f) in g.files.iter().enumerate() {
            if f.path.starts_with(focus.unwrap()) && seen.insert(N::File(i)) {
                nodes.push(N::File(i));
            }
        }
    }
    let id = |n: &N| match n {
        N::File(i) => format!("f{i}"),
        N::Mod(i) => format!("m{i}"),
    };
    let lbl = |n: &N| match n {
        N::File(i) => g.files[*i].path.rsplit('/').next().unwrap_or("").to_string(),
        N::Mod(i) => format!("{}/ ({} files)", m.names[*i], m.files[*i]),
    };
    let layer_of = |n: &N| match n {
        N::File(i) => m.layer[m.of_file[*i]],
        N::Mod(i) => m.layer[*i],
    };
    let group_of = |n: &N| match n {
        N::File(i) => m.names[m.of_file[*i]].clone(),
        N::Mod(i) => m.names[*i].clone(),
    };
    if json_out {
        let jn: Vec<_> = nodes.iter().map(|n| json!({"id": id(n), "label": lbl(n), "group": group_of(n), "layer": layer_of(n), "entry": matches!(n, N::File(i) if ent.contains(i)), "kind": if matches!(n, N::File(_)) {"file"} else {"module"}, "lines": match n { N::File(i) => g.files[*i].lines, N::Mod(i) => m.lines[*i] }})).collect();
        let je: Vec<_> = edges.iter().map(|((a, b), n)| json!([id(a), id(b), n])).collect();
        return Ok(json!({"nodes": jn, "edges": je}).to_string());
    }
    let mut s = String::from("flowchart LR\n");
    if file_level {
        let mut groups: BTreeMap<String, Vec<&N>> = BTreeMap::new();
        for n in &nodes {
            groups.entry(group_of(n)).or_default().push(n);
        }
        for (gname, ns) in groups {
            let inside = ns.iter().any(|n| matches!(n, N::File(_)));
            if inside {
                s += &format!("  subgraph \"{}\"\n", label(&gname));
            }
            for n in ns {
                s += &format!("    {}[\"{}\"]{}\n", id(n), label(&lbl(n)), if matches!(n, N::File(i) if ent.contains(i)) { ":::entry" } else { "" });
            }
            if inside {
                s += "  end\n";
            }
        }
    } else {
        for n in &nodes {
            s += &format!("  {}[\"{}\"]\n", id(n), label(&lbl(n)));
        }
    }
    for ((a, b), n) in &edges {
        s += &format!("  {} -->|{n}| {}\n", id(a), id(b));
    }
    s += "  classDef entry stroke-width:3px\n";
    Ok(s)
}

/// What a change can reach: everything that calls, references, extends or implements the symbol, transitively.
pub fn t_impact(project: Option<&str>, symbol: &str, depth: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let c = &sh.c;
    let hits = pick(c, symbol)?;
    let h = match hits.len() {
        0 => bail!("no symbol '{symbol}'"),
        1 => &hits[0],
        _ => {
            let mut s = String::from("several symbols match, pass the id:\n");
            for h in hits {
                s += &format!("{}\t{}\t{}:{}\n", h.0, h.1, h.2, h.3);
            }
            return Ok(s);
        }
    };
    let depth = depth.unwrap_or(3).clamp(1, 8);
    let mut rev: HashMap<i64, Vec<i64>> = HashMap::new();
    for r in rows(c, "SELECT src,dst FROM edges WHERE kind IN ('calls','references','extends','implements') AND conf<>'ambiguous'", &[])? {
        if let (Ok(a), Ok(b)) = (r[0].parse::<i64>(), r[1].parse::<i64>()) {
            rev.entry(b).or_default().push(a);
        }
    }
    let mut dist: HashMap<i64, usize> = HashMap::from([(h.0, 0)]);
    let mut q = VecDeque::from([h.0]);
    while let Some(n) = q.pop_front() {
        let d = dist[&n];
        if d >= depth {
            continue;
        }
        for &p in rev.get(&n).into_iter().flatten() {
            if !dist.contains_key(&p) {
                dist.insert(p, d + 1);
                q.push_back(p);
            }
        }
    }
    let ids: Vec<String> = dist.keys().filter(|&&i| i != h.0).map(|i| i.to_string()).collect();
    if ids.is_empty() {
        return Ok(format!("{}\t{}:{}\nnothing in the project calls or uses it (dynamic calls and callers outside the project are not seen)\n", h.1, h.2, h.3));
    }
    let mut by_file: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    for chunk in ids.chunks(400) {
        for r in rows(c, &format!("SELECT n.id,n.qname,f.path FROM nodes n JOIN files f ON f.id=n.file_id WHERE n.id IN ({})", chunk.join(",")), &[])? {
            let d = r[0].parse::<i64>().ok().and_then(|i| dist.get(&i).copied()).unwrap_or(0);
            by_file.entry(r[2].clone()).or_default().push((d, r[1].clone()));
        }
    }
    let tests: Vec<&String> = by_file.keys().filter(|p| is_test(p)).collect();
    let mut s = format!("{}\t{}:{}\nchange reaches {} symbols in {} files within {depth} hops{}\n", h.1, h.2, h.3, ids.len(), by_file.len(), if tests.is_empty() { String::new() } else { format!(", {} of them test files", tests.len()) });
    let mut files: Vec<_> = by_file.into_iter().collect();
    files.sort_by_key(|(p, v)| (is_test(p), v.iter().map(|x| x.0).min().unwrap_or(9), p.clone()));
    let mut lines = 0;
    for (p, mut v) in files {
        if lines >= 40 {
            s += "(more files cut, raise nothing: narrow with `trace` or SQL)\n";
            break;
        }
        v.sort();
        s += &format!("  {}\t{}{}\n", p, v.iter().take(4).map(|x| format!("{} ({})", x.1, x.0)).collect::<Vec<_>>().join(", "), if v.len() > 4 { format!(" +{}", v.len() - 4) } else { String::new() });
        lines += 1;
    }
    Ok(s)
}
