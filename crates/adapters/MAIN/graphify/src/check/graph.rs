//! Rules that read the index: what nothing uses, who imports whom in a circle, what an import points at that is not
//! there, what is long, what no test reaches. They see what the graph sees: a call written through a function
//! pointer or built from a string is not an edge, so each rule also checks the text before it speaks.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::Result;

use super::{Raw, RuleSet, Sev};
use crate::tools::{Shard, rows};

pub struct GDef {
    pub id: &'static str,
    pub sev: Sev,
    pub msg: &'static str,
    pub refs: &'static str,
    pub langs: &'static str,
}

pub const DEFS: &[GDef] = &[
    GDef { id: "unused-private", sev: Sev::Warn, msg: "private function nothing calls or mentions", refs: "rustc dead_code, clang -Wunused-function, ruff F841/vulture", langs: "rust,python,c,cpp,go,js,ts,java,kotlin,cs,swift,php,bash" },
    GDef { id: "import-cycle", sev: Sev::Warn, msg: "files import each other in a circle", refs: "pylint R0401, eslint import/no-cycle", langs: "python,js,ts" },
    GDef { id: "unresolved-import", sev: Sev::Warn, msg: "relative import or `mod x;` points at a file that is not there", refs: "rustc E0583, pyright reportMissingImports, tsc TS2307", langs: "rust,python,js,ts" },
    GDef { id: "unresolved-include", sev: Sev::Info, msg: "#include \"x.h\" names a header nowhere in the project", refs: "clangd pp_file_not_found", langs: "c,cpp" },
    GDef { id: "long-function", sev: Sev::Info, msg: "function is longer than the limit", refs: "clang-tidy readability-function-size, pylint R0915", langs: "all" },
    GDef { id: "untested-public", sev: Sev::Info, msg: "public function no test reaches (calls, 4 hops)", refs: "coverage tools, by graph reachability", langs: "rust,python,c,cpp,go,js,ts,java,kotlin,cs" },
];

pub fn run(sh: &Shard, rs: &RuleSet, id: &str) -> Result<Vec<(String, Raw)>> {
    match id {
        "unused-private" => unused_private(sh),
        "import-cycle" => import_cycle(sh),
        "unresolved-import" => unresolved(sh, false),
        "unresolved-include" => unresolved(sh, true),
        "long-function" => long_function(sh, rs.limits.max_fn_lines),
        "untested-public" => untested_public(sh),
        _ => Ok(Vec::new()),
    }
}

/// source lines of files, read once
struct Src<'a> {
    root: &'a Path,
    cache: HashMap<String, Vec<String>>,
}

impl<'a> Src<'a> {
    fn new(root: &'a Path) -> Self {
        Src { root, cache: HashMap::new() }
    }
    fn lines(&mut self, path: &str) -> &Vec<String> {
        self.cache.entry(path.to_string()).or_insert_with(|| std::fs::read_to_string(self.root.join(path)).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default())
    }
    /// line `n` (1-based), empty when the file is gone
    fn line(&mut self, path: &str, n: i64) -> String {
        self.lines(path).get((n - 1).max(0) as usize).cloned().unwrap_or_default()
    }
}

fn whole_word_count(lines: &[String], name: &str) -> usize {
    let mut n = 0;
    for l in lines {
        let b = l.as_bytes();
        let mut from = 0;
        while let Some(p) = l[from..].find(name) {
            let s = from + p;
            let e = s + name.len();
            let before = s == 0 || !(b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_');
            let after = e >= b.len() || !(b[e].is_ascii_alphanumeric() || b[e] == b'_');
            if before && after {
                n += 1;
            }
            from = e;
        }
    }
    n
}

fn bare(name: &str) -> &str {
    let n = name.trim_end_matches('!');
    n.rsplit([':', '.', '\\']).find(|s| !s.is_empty()).unwrap_or(n)
}

struct Node {
    parent: Option<i64>,
    kind: String,
    name: String,
    sig: String,
}

/// every symbol's parent, kind, name and signature, to walk up from a function to the `mod tests` or `impl Trait for` around it
fn load_nodes(sh: &Shard) -> Result<HashMap<i64, Node>> {
    let mut st = sh.c.prepare("SELECT id,parent,kind,name,coalesce(sig,'') FROM nodes WHERE kind<>'file'")?;
    let mut m = HashMap::new();
    for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))? {
        let (id, parent, kind, name, sig) = r?;
        m.insert(id, Node { parent, kind, name, sig });
    }
    Ok(m)
}

fn ancestors<'a>(nodes: &'a HashMap<i64, Node>, id: i64) -> Vec<&'a Node> {
    let mut v = Vec::new();
    let mut cur = nodes.get(&id).and_then(|n| n.parent);
    while let Some(p) = cur {
        let Some(n) = nodes.get(&p) else { break };
        v.push(n);
        cur = n.parent;
        if v.len() > 32 {
            break;
        }
    }
    v
}

fn in_test_scope(nodes: &HashMap<i64, Node>, id: i64) -> bool {
    ancestors(nodes, id).iter().any(|a| matches!(a.name.as_str(), "tests" | "test" | "Tests" | "Test") && matches!(a.kind.as_str(), "mod" | "class" | "struct" | "impl"))
}

/// is the symbol visible outside its file or module: the signature as the parser wrote it decides
fn is_public(lang: &str, kind: &str, name: &str, sig: &str) -> bool {
    let first = name.chars().next().unwrap_or('_');
    match lang {
        "rust" => sig.starts_with("pub ") || sig.starts_with("pub\t"),
        "python" => !name.starts_with('_'),
        "go" => first.is_uppercase() && kind != "method" || (kind == "method" && first.is_uppercase()),
        "js" | "ts" | "tsx" => sig.trim_start().starts_with("export"),
        "java" | "kotlin" | "csharp" | "swift" | "php" | "scala" => sig.contains("public ") || (lang == "kotlin" && !sig.contains("private ") && !sig.contains("internal ") && !sig.contains("protected ")),
        "c" | "cpp" => !sig.trim_start().starts_with("static ") && !sig.contains(" static "),
        _ => false,
    }
}

/// is it private in a way the compiler or a reader can rely on
fn is_private(lang: &str, kind: &str, name: &str, sig: &str) -> bool {
    let first = name.chars().next().unwrap_or('A');
    match lang {
        "rust" => !(sig.starts_with("pub ") || sig.starts_with("pub\t")),
        "python" => name.starts_with('_') && !(name.starts_with("__") && name.ends_with("__")),
        "go" => kind == "fn" && first.is_lowercase(),
        "c" | "cpp" => sig.trim_start().starts_with("static ") || sig.contains(" static "),
        "js" | "ts" | "tsx" => kind == "fn" && !sig.trim_start().starts_with("export"),
        "java" | "kotlin" | "csharp" | "swift" | "php" | "scala" => sig.contains("private "),
        "bash" => kind == "fn",
        _ => false,
    }
}

/// a line above that registers the function with a framework: `#[tool]`, `@Test`, `@app.route`, `[HttpGet]`
fn annotated(src: &mut Src, path: &str, line: i64, lang: &str) -> bool {
    let mut l = line - 1;
    let mut seen = 0;
    while l >= 1 && seen < 6 {
        let t = src.line(path, l);
        let t = t.trim();
        if t.is_empty() {
            return false;
        }
        let attr = match lang {
            "rust" => t.starts_with("#["),
            "python" | "java" | "kotlin" | "scala" | "swift" => t.starts_with('@'),
            "csharp" => t.starts_with('['),
            "php" => t.starts_with("#["),
            _ => false,
        };
        if attr && !(t.starts_with("#[inline") || t.starts_with("#[allow") || t.starts_with("#[must_use") || t.starts_with("#[cold") || t.starts_with("#[doc") || t.starts_with("#[cfg(test)")) {
            return true;
        }
        if !attr && !(t.starts_with("//") || t.starts_with('#') || t.starts_with("///")) {
            return false;
        }
        l -= 1;
        seen += 1;
    }
    false
}

fn unused_private(sh: &Shard) -> Result<Vec<(String, Raw)>> {
    let nodes = load_nodes(sh)?;
    let cands = rows(
        &sh.c,
        "SELECT n.id,n.kind,n.name,n.qname,f.path,f.lang,n.line,coalesce(n.sig,''),n.parent FROM nodes n JOIN files f ON f.id=n.file_id
         WHERE n.kind IN ('fn','method') AND NOT EXISTS (SELECT 1 FROM edges e WHERE e.dst=n.id) ORDER BY f.path,n.line",
        &[],
    )?;
    let mut src = Src::new(&sh.root);
    let mut pending: Vec<(i64, &Vec<String>)> = Vec::new();
    let mut maybe: Vec<&Vec<String>> = Vec::new();
    for c in &cands {
        let id: i64 = c[0].parse().unwrap_or(0);
        let (kind, name, path, lang, sig) = (c[1].as_str(), c[2].as_str(), c[4].as_str(), c[5].as_str(), c[7].as_str());
        if !is_private(lang, kind, name, sig) || matches!(name, "main" | "init" | "new" | "default" | "drop" | "setUp" | "tearDown" | "setup" | "teardown" | "__init__" | "__new__" | "__del__") {
            continue;
        }
        // `_name` and `#[allow(dead_code)]` are how Rust says "unused on purpose"
        if lang == "rust" && (name.starts_with('_') || (1..=3).any(|k| src.line(path, c[6].parse::<i64>().unwrap_or(0) - k).contains("allow(dead_code)"))) {
            continue;
        }
        if super::is_test_path(path) || name.starts_with("test") || name.starts_with("Test") || in_test_scope(&nodes, id) {
            continue;
        }
        // methods of a trait impl or a trait are called through the trait
        if ancestors(&nodes, id).iter().any(|a| (a.kind == "impl" && a.sig.contains(" for ")) || a.kind == "trait" || a.kind == "interface") {
            continue;
        }
        // Go's lower-case methods satisfy interfaces; a method of any language is reached by name more often than the graph sees
        if kind == "method" && matches!(lang, "go") {
            continue;
        }
        maybe.push(c);
        pending.push((id, c));
    }
    // a name that any reference in the project mentions (a call, a type use, a function passed as a value) is in use, even when the resolver could not tell which one
    let names: HashSet<&str> = maybe.iter().map(|c| c[2].as_str()).collect();
    let mut users: HashMap<String, Vec<i64>> = HashMap::new();
    {
        let mut st = sh.c.prepare("SELECT coalesce(src,0),name FROM refs")?;
        for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (s, n) = r?;
            let b = bare(&n);
            if names.contains(b) {
                users.entry(b.to_string()).or_default().push(s);
            }
        }
    }
    let mut out = Vec::new();
    for (id, c) in pending {
        let (name, path, lang, line) = (c[2].as_str(), c[4].as_str(), c[5].as_str(), c[6].parse::<i64>().unwrap_or(0));
        if users.get(name).is_some_and(|v| v.iter().any(|s| *s != id)) {
            continue;
        }
        if annotated(&mut src, path, line, lang) || (matches!(lang, "js" | "ts" | "tsx") && src.line(path, line).trim_start().starts_with("export")) {
            continue;
        }
        // the name written anywhere else in its own file (a table of handlers, an export list, a comment) also counts as use
        if whole_word_count(src.lines(path), name) > 1 {
            continue;
        }
        // called by a name built at run time: "vm_$cmd" in shell, "handle_" + kind or getattr(x, "on_" + e) elsewhere
        if let Some(cut) = name.rfind('_').filter(|c| *c > 0) {
            let prefix = &name[..=cut];
            let built = [format!("{prefix}$"), format!("{prefix}\""), format!("{prefix}'"), format!("{prefix}{{")];
            if src.lines(path).iter().any(|l| built.iter().any(|b| l.contains(b.as_str()))) {
                continue;
            }
        }
        out.push((path.to_string(), Raw { line: line as u32, text: c[3].clone(), note: String::new(), ..Raw::default() }));
    }
    Ok(out)
}

fn import_cycle(sh: &Shard) -> Result<Vec<(String, Raw)>> {
    let edges = rows(
        &sh.c,
        "SELECT fs.path,fd.path,e.line,fs.lang FROM edges e JOIN nodes s ON s.id=e.src JOIN nodes d ON d.id=e.dst JOIN files fs ON fs.id=s.file_id JOIN files fd ON fd.id=d.file_id
         WHERE e.kind='imports' AND s.kind='file' AND d.kind='file' AND s.file_id<>d.file_id AND fs.lang IN ('python','js','ts','tsx') AND fd.lang=fs.lang
         AND NOT EXISTS (SELECT 1 FROM edges x WHERE x.src=e.src AND x.dst=e.dst AND x.kind='dynamic_import')
         AND fs.path NOT LIKE '%test%' AND fd.path NOT LIKE '%test%'",
        &[],
    )?;
    let mut src = Src::new(&sh.root);
    let all_files: HashSet<String> = rows(&sh.c, "SELECT path FROM files WHERE lang='python'", &[])?.into_iter().map(|r| r[0].clone()).collect();
    let mut id_of: HashMap<String, usize> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut adj: Vec<Vec<(usize, i64)>> = Vec::new();
    let mut intern = |p: &str, names: &mut Vec<String>, adj: &mut Vec<Vec<(usize, i64)>>| -> usize {
        *id_of.entry(p.to_string()).or_insert_with(|| {
            names.push(p.to_string());
            adj.push(Vec::new());
            names.len() - 1
        })
    };
    for e in &edges {
        let line: i64 = e[2].parse().unwrap_or(0);
        let text = src.line(&e[0], line);
        // an import inside a function or an `if` is how a cycle is broken on purpose; a type-only import is erased at run time
        if (e[3] == "python" && text.starts_with([' ', '\t'])) || text.contains("import type") || text.contains("TYPE_CHECKING") {
            continue;
        }
        let a = intern(&e[0], &mut names, &mut adj);
        // `from pkg import mod` is indexed as an import of pkg/__init__.py; the module it names is the real edge
        let mut dsts: Vec<String> = Vec::new();
        if e[3] == "python" && e[1].ends_with("/__init__.py") && let Some((_, tail)) = text.split_once(" import ") {
            let pkg = e[1].trim_end_matches("__init__.py");
            for w in tail.trim_matches(|c: char| c == '(' || c == ')' || c == '\\').split(',') {
                let w = w.split_whitespace().next().unwrap_or("").trim_matches(|c: char| c == '(' || c == ')');
                for cand in [format!("{pkg}{w}.py"), format!("{pkg}{w}/__init__.py")] {
                    if !w.is_empty() && all_files.contains(&cand) {
                        dsts.push(cand);
                        break;
                    }
                }
            }
        }
        if dsts.is_empty() {
            dsts.push(e[1].clone());
        }
        for d in dsts {
            let b = intern(&d, &mut names, &mut adj);
            adj[a].push((b, line));
        }
    }
    let comps = scc(&adj);
    let mut out = Vec::new();
    for comp in comps.into_iter().filter(|c| c.len() >= 2) {
        let set: HashSet<usize> = comp.iter().copied().collect();
        let mut members: Vec<&String> = comp.iter().map(|i| &names[*i]).collect();
        members.sort();
        let anchor = *comp.iter().min_by_key(|i| &names[**i]).unwrap_or(&comp[0]);
        let line = adj[anchor].iter().filter(|(b, _)| set.contains(b)).map(|x| x.1).min().unwrap_or(1);
        let shown: Vec<&str> = members.iter().take(4).map(|s| s.as_str()).collect();
        out.push((names[anchor].clone(), Raw { line: line as u32, text: format!("{}{}", shown.join(" <-> "), if members.len() > 4 { " ..." } else { "" }), note: format!("{} files", members.len()), ..Raw::default() }));
    }
    Ok(out)
}

/// strongly connected components, Tarjan, without recursion
fn scc(adj: &[Vec<(usize, i64)>]) -> Vec<Vec<usize>> {
    let n = adj.len();
    let (mut index, mut low) = (vec![usize::MAX; n], vec![0usize; n]);
    let (mut on, mut stack, mut next, mut out) = (vec![false; n], Vec::new(), 0usize, Vec::new());
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(root, 0)];
        while let Some(&mut (v, ref mut i)) = work.last_mut() {
            if *i == 0 && index[v] == usize::MAX {
                index[v] = next;
                low[v] = next;
                next += 1;
                stack.push(v);
                on[v] = true;
            }
            if *i < adj[v].len() {
                let w = adj[v][*i].0;
                *i += 1;
                if index[w] == usize::MAX {
                    work.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                work.pop();
                if let Some(&(p, _)) = work.last() {
                    low[p] = low[p].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut comp = Vec::new();
                    while let Some(w) = stack.pop() {
                        on[w] = false;
                        comp.push(w);
                        if w == v {
                            break;
                        }
                    }
                    out.push(comp);
                }
            }
        }
    }
    out
}

fn exists(root: &Path, rel: &str) -> bool {
    root.join(rel).exists()
}

/// a relative path without `.` and `..` segments; None when it climbs out of the project
fn join_norm(dir: &str, rel: &str) -> Option<String> {
    let mut segs: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for p in rel.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                segs.pop()?;
            }
            x => segs.push(x),
        }
    }
    Some(segs.join("/"))
}

const JS_EXT: &[&str] = &["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx", "json", "css", "scss", "svelte", "vue", "d.ts"];

fn unresolved(sh: &Shard, includes: bool) -> Result<Vec<(String, Raw)>> {
    let langs = if includes { "('c','cpp')" } else { "('js','ts','tsx','python','rust')" };
    let cands = rows(
        &sh.c,
        &format!(
            "SELECT f.path,f.lang,i.target,i.line FROM imports i JOIN files f ON f.id=i.file_id
             WHERE f.lang IN {langs} AND NOT EXISTS (SELECT 1 FROM edges e JOIN nodes n ON n.id=e.src WHERE n.file_id=i.file_id AND n.kind='file' AND e.kind='imports' AND e.line=i.line)
             ORDER BY f.path,i.line"
        ),
        &[],
    )?;
    let mut src = Src::new(&sh.root);
    let mut out = Vec::new();
    for c in cands {
        let (path, lang, target) = (c[0].as_str(), c[1].as_str(), c[2].as_str());
        let line: i64 = c[3].parse().unwrap_or(0);
        let dir = path.rsplit_once('/').map(|x| x.0).unwrap_or("");
        let missing = match lang {
            "js" | "ts" | "tsx" if target.starts_with("./") || target.starts_with("../") => {
                let Some(base) = join_norm(dir, target) else { continue };
                // `./x.js` in a TypeScript file names x.ts
                let stem = base.rsplit_once('.').filter(|(_, e)| matches!(*e, "js" | "mjs" | "cjs" | "jsx")).map(|x| x.0.to_string());
                let mut tries = vec![base.clone()];
                tries.extend(stem.iter().flat_map(|s| JS_EXT.iter().map(move |e| format!("{s}.{e}"))));
                tries.extend(JS_EXT.iter().map(|e| format!("{base}.{e}")));
                tries.extend(JS_EXT.iter().map(|e| format!("{base}/index.{e}")));
                !tries.iter().any(|t| exists(&sh.root, t))
            }
            "python" if target.starts_with('.') => {
                let dots = target.chars().take_while(|&c| c == '.').count();
                let rest = target[dots..].replace('.', "/");
                if rest.is_empty() {
                    continue;
                }
                let mut d = dir.to_string();
                let mut ok = true;
                for _ in 1..dots {
                    match d.rsplit_once('/') {
                        Some((p, _)) => d = p.to_string(),
                        None if d.is_empty() => ok = false,
                        None => d.clear(),
                    }
                }
                if !ok {
                    continue;
                }
                let base = if d.is_empty() { rest } else { format!("{d}/{rest}") };
                // a package, a module, a stub, a compiled module
                !(exists(&sh.root, &format!("{base}.py")) || exists(&sh.root, &format!("{base}.pyi")) || exists(&sh.root, &base) || std::fs::read_dir(sh.root.join(base.rsplit_once('/').map(|x| x.0).unwrap_or(""))).is_ok_and(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with(&format!("{}.", base.rsplit('/').next().unwrap_or(""))))))
            }
            "rust" if target.starts_with("mod:") => {
                let m = &target[4..];
                let stem = path.rsplit('/').next().unwrap_or("").trim_end_matches(".rs");
                let base = if matches!(stem, "mod" | "lib" | "main") { dir.to_string() } else if dir.is_empty() { stem.to_string() } else { format!("{dir}/{stem}") };
                let join = |d: &str, x: &str| if d.is_empty() { x.to_string() } else { format!("{d}/{x}") };
                let found = [join(&base, &format!("{m}.rs")), join(&base, &format!("{m}/mod.rs")), join(dir, &format!("{m}.rs")), join(dir, &format!("{m}/mod.rs"))].iter().any(|p| exists(&sh.root, p));
                // `#[path = "x.rs"] mod m;` names the file itself
                !found && !(1..=2).any(|k| src.line(path, line - k).contains("#[path"))
            }
            "c" | "cpp" if includes => {
                let text = src.line(path, line);
                if !text.trim_start().trim_start_matches('#').trim_start().starts_with("include") || !text.contains('"') {
                    continue;
                }
                let tail = target.rsplit('/').next().unwrap_or(target);
                let by_suffix = rows(&sh.c, "SELECT 1 FROM files WHERE path=?1 OR path LIKE '%/'||?1 LIMIT 1", &[&target])?;
                let on_disk = join_norm(dir, target).is_some_and(|p| exists(&sh.root, &p)) || exists(&sh.root, target) || exists(&sh.root, &format!("include/{target}"));
                // a generated header (config.h, *.pb.h) is named by a rule, not a file: leave those to the build
                by_suffix.is_empty() && !on_disk && !tail.contains(".pb.") && !matches!(tail, "config.h" | "version.h")
            }
            _ => continue,
        };
        if missing {
            out.push((path.to_string(), Raw { line: line as u32, text: target.trim_start_matches("mod:").to_string(), note: String::new(), ..Raw::default() }));
        }
    }
    Ok(out)
}

fn long_function(sh: &Shard, max: u32) -> Result<Vec<(String, Raw)>> {
    let r = rows(
        &sh.c,
        "SELECT f.path,n.qname,n.line,n.end_line-n.line+1 FROM nodes n JOIN files f ON f.id=n.file_id
         WHERE n.kind IN ('fn','method') AND n.end_line-n.line+1>?1 AND f.lang NOT IN ('make','sql','css','html','yaml','json','toml','xml','md','cmake','graphql','proto','hcl','dockerfile','vue','svelte','astro','ejs')
         ORDER BY 4 DESC",
        &[&(max as i64)],
    )?;
    Ok(r.into_iter().map(|c| (c[0].clone(), Raw { line: c[2].parse().unwrap_or(1), text: c[1].clone(), note: format!("{} lines", c[3]), ..Raw::default() })).collect())
}

fn untested_public(sh: &Shard) -> Result<Vec<(String, Raw)>> {
    let nodes = load_nodes(sh)?;
    // where tests start: nodes in a test file, in a `mod tests`, or named test*
    let all = rows(&sh.c, "SELECT n.id,f.path,f.lang,n.kind,n.name,n.qname,n.line,coalesce(n.sig,'') FROM nodes n JOIN files f ON f.id=n.file_id WHERE n.kind IN ('fn','method','class','struct','impl')", &[])?;
    let mut start: Vec<i64> = Vec::new();
    for r in &all {
        let id: i64 = r[0].parse().unwrap_or(0);
        if super::is_test_path(&r[1]) || ((r[3] == "fn" || r[3] == "method") && (r[4].starts_with("test") || r[4].starts_with("Test"))) || in_test_scope(&nodes, id) {
            start.push(id);
        }
    }
    if start.is_empty() {
        return Ok(Vec::new());
    }
    let mut fwd: HashMap<i64, Vec<i64>> = HashMap::new();
    {
        let mut st = sh.c.prepare("SELECT src,dst FROM edges WHERE kind IN ('calls','references','indirect_call','tests','instantiates','handles')")?;
        for r in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (a, b) = r?;
            fwd.entry(a).or_default().push(b);
        }
    }
    // a test reaches what its callees reach, four hops out; a method also stands for its type being built
    let mut covered: HashSet<i64> = start.iter().copied().collect();
    let mut frontier = start;
    for _ in 0..4 {
        let mut next = Vec::new();
        for v in &frontier {
            for w in fwd.get(v).into_iter().flatten() {
                if covered.insert(*w) {
                    next.push(*w);
                }
            }
        }
        frontier = next;
    }
    let mut out = Vec::new();
    let mut src = Src::new(&sh.root);
    for r in &all {
        let id: i64 = r[0].parse().unwrap_or(0);
        let (path, lang, kind, name, sig) = (r[1].as_str(), r[2].as_str(), r[3].as_str(), r[4].as_str(), r[7].as_str());
        if !matches!(kind, "fn" | "method") || covered.contains(&id) || super::is_test_path(path) || in_test_scope(&nodes, id) {
            continue;
        }
        let public = if matches!(lang, "js" | "ts" | "tsx") { src.line(path, r[6].parse().unwrap_or(1)).trim_start().starts_with("export") } else { is_public(lang, kind, name, sig) };
        if !public || matches!(name, "main" | "new" | "default" | "fmt" | "drop" | "from" | "into" | "clone" | "eq" | "hash") {
            continue;
        }
        if ancestors(&nodes, id).iter().any(|a| a.kind == "impl" && a.sig.contains(" for ")) {
            continue;
        }
        out.push((path.to_string(), Raw { line: r[6].parse().unwrap_or(1), text: r[5].clone(), note: String::new(), ..Raw::default() }));
    }
    Ok(out)
}
