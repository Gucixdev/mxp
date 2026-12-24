//! Static checks from the syntax tree and the graph alone: `map view=check`.
//!
//! Three kinds of rule share one result type:
//!   syntax   a tree-sitter query (or a short walk) over one file, parsed again from disk when the check runs
//!   graph    a question over the index: unused private symbols, import cycles, unresolved imports, size
//!   user     a query written in `.graphify/rules.toml`, run exactly like a built-in syntax rule
//!
//! Nothing here starts a program, opens a socket or writes to the index. A finding is a file, a line, a rule id
//! and a stable id (`#1f2e3d4c`) that survives edits elsewhere in the file.

pub mod flow;
mod graph;
mod syntax;
mod user;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::{Result, bail};
use rayon::prelude::*;
use tree_sitter::{Node, Parser, Query, QueryCursor, StreamingIterator};

use crate::extract::Lang;
use crate::tools::{Shard, open, rows};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Sev {
    Info,
    Warn,
    Error,
}

impl Sev {
    pub fn name(self) -> &'static str {
        match self {
            Sev::Info => "info",
            Sev::Warn => "warn",
            Sev::Error => "error",
        }
    }
    pub fn parse(s: &str) -> Option<Sev> {
        match s.trim().to_ascii_lowercase().as_str() {
            "info" | "note" | "hint" => Some(Sev::Info),
            "warn" | "warning" => Some(Sev::Warn),
            "error" | "err" => Some(Sev::Error),
            _ => None,
        }
    }
}

/// What the output says about a rule, once per rule and not once per finding
#[derive(Clone, Debug)]
pub struct Meta {
    pub id: String,
    pub sev: Sev,
    pub msg: String,
    /// the shellcheck code, clippy lint or clang-tidy check this rule corresponds to ("" for user rules)
    pub refs: String,
    /// languages as written in the rule table
    pub langs: String,
    /// builtin | graph | user | flow
    pub origin: &'static str,
    /// for flow rules `int`, `mem` or `taint` (what `focus=int` selects), else empty
    pub fam: &'static str,
}

/// Thresholds the size rules read; `[limits]` in rules.toml changes them
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_fn_lines: u32,
    pub max_complexity: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_fn_lines: 150, max_complexity: 30 }
    }
}

/// A hit before it has an id: where, the text of the node, and an optional extra word for the message
#[derive(Clone, Debug, Default)]
pub struct Raw {
    pub line: u32,
    pub text: String,
    pub note: String,
    /// flow findings only: 1 maybe, 2 likely, 3 certain; 0 for every other rule
    pub conf: u8,
    /// flow findings only: the short value trace shown by `focus=#id` and in check.json
    pub trace: String,
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub rule: usize,
    pub file: String,
    pub line: u32,
    pub text: String,
    pub note: String,
    pub id: String,
    pub conf: u8,
    pub trace: String,
}

/// One file, as the syntax rules see it
pub struct Ctx<'a> {
    pub text: &'a str,
    pub lang: Lang,
    pub limits: Limits,
    /// the path says this file is a test (tests/ folder, test_*.py, *_test.go ...)
    pub test_file: bool,
}

impl Ctx<'_> {
    pub fn t(&self, n: Node) -> &str {
        n.utf8_text(self.text.as_bytes()).unwrap_or("")
    }
}

pub(crate) type Filter = fn(&Ctx, Node) -> Option<String>;
pub(crate) type Walk = fn(&Ctx, Node, &mut Vec<Raw>);

pub(crate) enum Kind {
    Query { q: Query, hit: u32, filter: Option<Filter> },
    Walk(Walk),
}

/// a rule compiled for one language
pub(crate) struct Plan {
    pub rule: usize,
    pub kind: Kind,
}

pub struct RuleSet {
    pub metas: Vec<Meta>,
    /// by `Lang::name()`
    pub plans: HashMap<&'static str, Vec<Plan>>,
    /// indexes into `metas` of the rules that read the graph, not a tree
    pub graph: Vec<usize>,
    pub limits: Limits,
    /// problems in rules.toml, one line each: reported, never fatal
    pub warnings: Vec<String>,
}

impl RuleSet {
    pub fn id_of(&self, id: &str) -> Option<usize> {
        self.metas.iter().position(|m| m.id == id)
    }
}

/// built-in rules, then the rules of `~/.config/graphify/rules.toml`, then the project's `.graphify/rules.toml`
pub fn build(root: &Path) -> RuleSet {
    build_in(root, true)
}

/// `global = false` leaves `~/.config/graphify/rules.toml` out: tests must not depend on the machine they run on
pub fn build_in(root: &Path, global: bool) -> RuleSet {
    let mut rs = RuleSet { metas: Vec::new(), plans: HashMap::new(), graph: Vec::new(), limits: Limits::default(), warnings: Vec::new() };
    let cfg = user::load(root, global, &mut rs.warnings);
    for d in syntax::DEFS {
        if cfg.disable.contains(d.id) {
            continue;
        }
        let idx = rs.metas.len();
        let sev = cfg.severity.get(d.id).copied().unwrap_or(d.sev);
        rs.metas.push(Meta { id: d.id.into(), sev, msg: d.msg.into(), refs: d.refs.into(), langs: d.langs.iter().map(|l| l.name()).collect::<Vec<_>>().join(","), origin: "builtin", fam: "" });
        for &l in d.langs {
            let Some(ts) = l.ts() else { continue };
            match &d.body {
                syntax::Body::Query(q, filter) => match Query::new(&ts, q) {
                    Ok(query) => {
                        let hit = query.capture_index_for_name("hit").unwrap_or(0);
                        rs.plans.entry(l.name()).or_default().push(Plan { rule: idx, kind: Kind::Query { q: query, hit, filter: *filter } });
                    }
                    // a built-in query that does not compile is a bug of this crate; a unit test compiles them all
                    Err(e) => rs.warnings.push(format!("builtin {} for {}: {e}", d.id, l.name())),
                },
                syntax::Body::Walk(w) => rs.plans.entry(l.name()).or_default().push(Plan { rule: idx, kind: Kind::Walk(*w) }),
            }
        }
    }
    for f in flow::RULES {
        if cfg.disable.contains(f.id) {
            continue;
        }
        let sev = cfg.severity.get(f.id).copied().unwrap_or(f.sev);
        rs.metas.push(Meta { id: f.id.into(), sev, msg: f.msg.into(), refs: f.refs.into(), langs: f.langs.into(), origin: "flow", fam: f.fam });
    }
    for g in graph::DEFS {
        if cfg.disable.contains(g.id) {
            continue;
        }
        let sev = cfg.severity.get(g.id).copied().unwrap_or(g.sev);
        rs.graph.push(rs.metas.len());
        rs.metas.push(Meta { id: g.id.into(), sev, msg: g.msg.into(), refs: g.refs.into(), langs: g.langs.into(), origin: "graph", fam: "" });
    }
    if let Some(l) = cfg.limits {
        rs.limits = l;
    }
    user::add_rules(&mut rs, cfg.rules);
    rs
}

/// Parse `text` and run every plan of its language. Hits inside a node with a parse error are dropped, and a line
/// that carries `graphify-ignore: rule-id` (or sits under such a line) is skipped.
#[cfg(test)]
pub fn scan_text(rs: &RuleSet, lang: Lang, path: &str, text: &str) -> (Vec<(usize, Raw)>, bool) {
    let (hits, err, _) = scan_text_with(rs, lang, path, text, Some(&flow::Sums::default()));
    (hits, err)
}

/// `sums` are the function summaries of the whole project; `None` leaves the flow analyses out
pub fn scan_text_with(rs: &RuleSet, lang: Lang, path: &str, text: &str, sums: Option<&flow::Sums>) -> (Vec<(usize, Raw)>, bool, Vec<String>) {
    // test files are left out of the flow analyses as they are of the pattern rules: they read the environment and write files on purpose
    let run_flow = sums.is_some() && flow::supports(lang) && !is_test_path(path) && rs.metas.iter().any(|m| m.origin == "flow");
    let none: Vec<Plan> = Vec::new();
    let plans = match rs.plans.get(lang.name()) {
        Some(p) => p,
        None if run_flow => &none,
        None => return (Vec::new(), false, Vec::new()),
    };
    let Some(ts) = lang.ts() else { return (Vec::new(), false, Vec::new()) };
    let mut parser = Parser::new();
    if parser.set_language(&ts).is_err() {
        return (Vec::new(), false, Vec::new());
    }
    let Some(tree) = parser.parse(text, None) else { return (Vec::new(), false, Vec::new()) };
    let ctx = Ctx { text, lang, limits: rs.limits, test_file: is_test_path(path) };
    let root = tree.root_node();
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<(usize, Raw)> = Vec::new();
    let mut warns: Vec<String> = Vec::new();
    for p in plans {
        let mut hits: Vec<Raw> = Vec::new();
        match &p.kind {
            Kind::Query { q, hit, filter } => {
                let mut cur = QueryCursor::new();
                cur.set_match_limit(4000);
                let mut it = cur.matches(q, root, text.as_bytes());
                while let Some(m) = it.next() {
                    let Some(cap) = m.captures().iter().find(|c| c.index == *hit).or(m.captures().first()) else { continue };
                    let n = cap.node;
                    if n.has_error() || in_error(n) {
                        continue;
                    }
                    let note = match filter {
                        Some(f) => match f(&ctx, n) {
                            Some(x) => x,
                            None => continue,
                        },
                        None => String::new(),
                    };
                    hits.push(Raw { line: n.start_position().row as u32 + 1, text: snippet(ctx.t(n)), note, ..Raw::default() });
                    if hits.len() >= 500 {
                        break;
                    }
                }
            }
            Kind::Walk(w) => w(&ctx, root, &mut hits),
        }
        let (id, refs) = (rs.metas[p.rule].id.as_str(), rs.metas[p.rule].refs.as_str());
        for h in hits {
            if ignored(&lines, h.line, id, refs) {
                continue;
            }
            if !out.iter().any(|(r, o)| *r == p.rule && o.line == h.line && o.text == h.text) {
                out.push((p.rule, h));
            }
        }
    }
    if let (true, Some(sums)) = (run_flow, sums) {
        let res = flow::analyze_file(lang, path, text, &tree, sums);
        for h in res.hits {
            let Some(r) = rs.id_of(h.rule) else { continue };
            let m = &rs.metas[r];
            if ignored(&lines, h.line, &m.id, &m.refs) {
                continue;
            }
            if !out.iter().any(|(x, o)| *x == r && o.line == h.line && o.text == h.text) {
                out.push((r, Raw { line: h.line, text: h.text, note: h.note, conf: h.conf, trace: h.trace }));
            }
        }
        warns = res.warns;
    }
    (out, root.has_error(), warns)
}

/// is the node inside a region the parser gave up on
fn in_error(n: Node) -> bool {
    let mut p = n.parent();
    while let Some(x) = p {
        if x.is_error() || x.is_missing() {
            return true;
        }
        p = x.parent();
    }
    false
}

/// the hit text on one line, whitespace collapsed
fn snippet(t: &str) -> String {
    let one: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 60 { format!("{}...", one.chars().take(57).collect::<String>()) } else { one }
}

/// `graphify-ignore: a, b` on the line or the line above; `graphify-ignore` alone silences every rule there.
/// A shell script that already says `# shellcheck disable=SC2086` is believed for the rules whose `refs` name SC2086.
fn ignored(lines: &[&str], line: u32, id: &str, refs: &str) -> bool {
    let at = |n: usize| lines.get(n.wrapping_sub(1)).copied().unwrap_or("");
    for l in [at(line as usize), at((line as usize).saturating_sub(1))] {
        if let Some(p) = l.find("shellcheck disable=") {
            let list = &l[p + "shellcheck disable=".len()..];
            if list.split(|c: char| c == ',' || c.is_whitespace()).any(|c| c.len() > 2 && c.starts_with("SC") && refs.contains(c)) {
                return true;
            }
        }
        if let Some(p) = l.find("graphify-ignore") {
            let rest = l[p + "graphify-ignore".len()..].trim_start_matches(':').trim();
            let words: Vec<&str> = rest.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()).collect();
            if words.is_empty() || words.contains(&id) || words.contains(&"all") {
                return true;
            }
        }
    }
    false
}

pub(crate) fn is_test_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    let base = p.rsplit('/').next().unwrap_or(&p);
    p.contains("/test/") || p.contains("/tests/") || p.starts_with("test/") || p.starts_with("tests/") || p.contains("/spec/") || p.contains("__tests__") || base.starts_with("test_") || base.contains("_test.") || base.contains("_tests.") || base.contains(".test.") || base.contains(".spec.") || base == "tests.rs" || base == "conftest.py"
}

/// 8 hex digits from the rule, the file, the text of the hit and how many identical hits came before it in the file:
/// moving code or editing other lines keeps the id
fn stable_id(rule: &str, file: &str, text: &str, nth: usize) -> String {
    let mut h = blake3::Hasher::new();
    for part in [rule, file, text] {
        h.update(part.as_bytes());
        h.update(&[0]);
    }
    h.update(&(nth as u64).to_le_bytes());
    h.finalize().to_hex()[..8].to_string()
}

pub struct Report {
    pub files: usize,
    pub rules: usize,
    pub findings: Vec<Finding>,
    pub syntax_errors: usize,
    pub warnings: Vec<String>,
    /// flow findings of confidence `maybe` that the default view leaves out
    pub maybe_hidden: usize,
}

/// What a `focus` argument asks for: a file or folder, a minimum severity, one rule, one analysis family
/// (`int`, `mem`, `taint`), `maybe` for the low-confidence flow findings, or `#id` for the trace of one finding
#[derive(Default, Debug, PartialEq)]
pub struct Args {
    pub path: Option<String>,
    pub sev: Option<Sev>,
    pub rule: Option<String>,
    pub list: bool,
    pub fam: Option<String>,
    pub maybe: bool,
    pub id: Option<String>,
}

pub fn parse_args(rs: &RuleSet, focus: Option<&str>) -> Args {
    let mut a = Args::default();
    for t in focus.unwrap_or("").split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()) {
        let t = t.trim_start_matches("severity=").trim_start_matches("rule=").trim_start_matches("target=");
        if t == "rules" || t == "list" {
            a.list = true;
        } else if matches!(t, "int" | "mem" | "taint") {
            a.fam = Some(t.to_string());
        } else if t == "maybe" {
            a.maybe = true;
        } else if let Some(id) = t.strip_prefix('#') {
            a.id = Some(id.to_string());
        } else if t == "all" {
            a.sev = Some(Sev::Info);
        } else if let Some(s) = Sev::parse(t) {
            a.sev = Some(s);
        } else if rs.id_of(t).is_some() {
            a.rule = Some(t.to_string());
        } else {
            a.path = Some(t.trim_start_matches("./").trim_end_matches('/').to_string());
        }
    }
    a
}

fn in_scope(path: &str, target: &Option<String>) -> bool {
    match target {
        None => true,
        Some(t) => path == t || path.starts_with(&format!("{t}/")) || (!t.contains('/') && path.rsplit('/').next() == Some(t.as_str())),
    }
}

/// Run every rule over the indexed files under `target`.
pub fn run(sh: &Shard, rs: &RuleSet, target: &Option<String>, only: Option<&str>) -> Result<Report> {
    let all = rows(&sh.c, "SELECT path,lang FROM files ORDER BY path", &[])?;
    let paths: Vec<(&str, &str)> = all.iter().map(|r| (r[0].as_str(), r[1].as_str())).filter(|(p, _)| in_scope(p, target)).collect();
    if paths.is_empty()
        && let Some(t) = target
    {
        bail!("no indexed file or folder '{t}': pass a path relative to the project root");
    }
    let wanted = |rule: usize| only.is_none_or(|o| rs.metas[rule].id == o);
    let dir = sh.root.clone();
    let flow_wanted = rs.metas.iter().enumerate().any(|(i, m)| m.origin == "flow" && wanted(i));
    let sums = if flow_wanted { Some(flow_sums(sh, rs, &paths, &dir)) } else { None };
    let scanned: Vec<(Vec<(usize, Raw)>, bool, &str, Vec<String>)> = paths
        .par_iter()
        .filter_map(|(p, l)| {
            let lang = Lang::from_name(l)?;
            if !rs.plans.contains_key(lang.name()) && !(sums.is_some() && flow::supports(lang)) {
                return None;
            }
            let bytes = std::fs::read(dir.join(p)).ok()?;
            let text = String::from_utf8_lossy(&bytes);
            let (hits, err, warns) = scan_text_with(rs, lang, p, &text, sums.as_ref());
            Some((hits, err, *p, warns))
        })
        .collect();
    let mut syntax_errors = 0;
    let mut warnings = rs.warnings.clone();
    let mut found: Vec<(usize, String, Raw)> = Vec::new();
    for (hits, err, p, warns) in scanned {
        syntax_errors += err as usize;
        warnings.extend(warns);
        for (r, h) in hits {
            if wanted(r) {
                found.push((r, p.to_string(), h));
            }
        }
    }
    let mut graph_hits: Vec<(String, String, Raw)> = Vec::new();
    for &g in &rs.graph {
        if !wanted(g) {
            continue;
        }
        let id = rs.metas[g].id.clone();
        for (file, raw) in graph::run(sh, rs, &id)? {
            if in_scope(&file, target) {
                graph_hits.push((id.clone(), file, raw));
            }
        }
    }
    for (id, file, raw) in graph_hits {
        let r = rs.id_of(&id).unwrap_or(0);
        found.push((r, file, raw));
    }
    found.sort_by(|a, b| (a.0, &a.1, a.2.line, &a.2.text).cmp(&(b.0, &b.1, b.2.line, &b.2.text)));
    let mut seen: HashMap<(usize, String, String), usize> = HashMap::new();
    let findings = found
        .into_iter()
        .map(|(rule, file, raw)| {
            let n = seen.entry((rule, file.clone(), raw.text.clone())).or_insert(0);
            let id = stable_id(&rs.metas[rule].id, &file, &raw.text, *n);
            *n += 1;
            Finding { rule, file, line: raw.line, text: raw.text, note: raw.note, id, conf: raw.conf, trace: raw.trace }
        })
        .collect();
    let active = rs.metas.iter().enumerate().filter(|(i, _)| wanted(*i)).count();
    Ok(Report { files: paths.len(), rules: active, findings, syntax_errors, warnings, maybe_hidden: 0 })
}

/// Function summaries for the whole project: one pass of the flow analysis over every file with no summaries,
/// keeping what each function frees, returns and passes to a sink. Run again with these, a call to a function in
/// another file is no longer a black box.
fn flow_sums(sh: &Shard, rs: &RuleSet, paths: &[(&str, &str)], dir: &Path) -> flow::Sums {
    let per_file: Vec<(String, Vec<(String, flow::Summary)>)> = paths
        .par_iter()
        .filter_map(|(p, l)| {
            let lang = Lang::from_name(l)?;
            if !flow::supports(lang) {
                return None;
            }
            let bytes = std::fs::read(dir.join(p)).ok()?;
            let text = String::from_utf8_lossy(&bytes);
            let ts = lang.ts()?;
            let mut parser = Parser::new();
            parser.set_language(&ts).ok()?;
            let tree = parser.parse(text.as_ref(), None)?;
            let res = flow::analyze_file(lang, p, &text, &tree, &flow::Sums::default());
            Some((p.to_string(), res.sums))
        })
        .collect();
    let mut sums = flow::Sums::default();
    for (file, list) in per_file {
        for (name, s) in list {
            sums.by_name.entry(name).or_default().push((file.clone(), s));
        }
    }
    if let Ok(r) = rows(&sh.c, "SELECT caller_file,line,callee_file FROM calls WHERE callee_file IS NOT NULL AND callee_file<>''", &[])
    {
        for c in r {
            if let Ok(l) = c[1].parse::<u32>() {
                sums.edges.insert((c[0].clone(), l), c[2].clone());
            }
        }
    }
    let _ = rs;
    sums
}

/// the text the `map view=check` tool returns
pub fn t_check(project: Option<&str>, focus: Option<&str>, n: Option<usize>, json: bool) -> Result<String> {
    let sh = open(project)?;
    let rs = build(&sh.root);
    let a = parse_args(&rs, focus);
    if a.list {
        return Ok(rule_table(&rs));
    }
    let mut rep = run(&sh, &rs, &a.path, a.rule.as_deref())?;
    if let Some(id) = &a.id {
        return Ok(trace_of(&rs, &rep, id));
    }
    if let Some(f) = &a.fam {
        rep.findings.retain(|x| rs.metas[x.rule].fam == f);
    }
    // a low-confidence flow finding is shown when asked for: `maybe`, one family or one rule
    let show_maybe = a.maybe || a.fam.is_some() || a.rule.as_deref().is_some_and(|r| rs.id_of(r).is_some_and(|i| rs.metas[i].origin == "flow"));
    let before = rep.findings.len();
    if !show_maybe {
        rep.findings.retain(|x| x.conf != 1);
    }
    rep.maybe_hidden = before - rep.findings.len();
    let min = a.sev.unwrap_or(if a.rule.is_some() || a.fam.is_some() { Sev::Info } else { Sev::Warn });
    Ok(if json { render_json(&rs, &rep, min) } else { render(&rs, &rep, min, n.unwrap_or(5).clamp(1, 200)) })
}

/// `focus=#id`: where, which rule, the confidence and the value trace of one finding
fn trace_of(rs: &RuleSet, rep: &Report, id: &str) -> String {
    let id = id.trim_start_matches('#');
    let Some(f) = rep.findings.iter().find(|f| f.id == id) else {
        return format!("no finding #{id}: ids change when the flagged text changes, run map view=check again\n");
    };
    let m = &rs.metas[f.rule];
    let mut s = format!("#{} {} {}:{}  {}\n{}\n", f.id, m.id, f.file, f.line, f.text, m.msg);
    if f.conf > 0 {
        s += &format!("confidence: {}\n", conf_name(f.conf));
    }
    if !f.note.is_empty() {
        s += &format!("{}\n", f.note);
    }
    if f.trace.is_empty() {
        s += "no trace: this rule matches a syntax pattern, not a value flow\n";
    } else {
        s += &f.trace;
        s.push('\n');
    }
    s
}

fn conf_name(c: u8) -> &'static str {
    match c {
        3 => "certain",
        2 => "likely",
        1 => "maybe",
        _ => "",
    }
}

pub fn rule_table(rs: &RuleSet) -> String {
    let mut s = String::from("id\tsev\tkind\tlangs\tcorresponds to\tmessage\n");
    for m in &rs.metas {
        s += &format!("{}\t{}\t{}\t{}\t{}\t{}\n", m.id, m.sev.name(), m.origin, m.langs, m.refs, m.msg);
    }
    for w in rs.warnings.iter().take(5) {
        s += &format!("! {w}\n");
    }
    s
}

pub fn render(rs: &RuleSet, rep: &Report, min: Sev, per_rule: usize) -> String {
    let mut by_rule: BTreeMap<usize, Vec<&Finding>> = BTreeMap::new();
    let mut hidden = 0;
    for f in &rep.findings {
        if rs.metas[f.rule].sev >= min {
            by_rule.entry(f.rule).or_default().push(f);
        } else {
            hidden += 1;
        }
    }
    let mut s = String::new();
    for w in rep.warnings.iter().take(5) {
        s += &format!("! {w}\n");
    }
    if rep.warnings.len() > 5 {
        s += &format!("! ({} more rule problems)\n", rep.warnings.len() - 5);
    }
    let total: usize = by_rule.values().map(|v| v.len()).sum();
    if total == 0 {
        s += &format!("clean: {} files, {} rules", rep.files, rep.rules);
        if hidden > 0 {
            s += &format!("; {hidden} info findings hidden, pass focus=info to see them");
        }
        s += "\n";
        return s;
    }
    s += &format!("{total} findings in {} files, {} rules{}\n", rep.files, rep.rules, if min == Sev::Info { "" } else { " (warn and error)" });
    // errors first, then by count
    let mut order: Vec<(&usize, &Vec<&Finding>)> = by_rule.iter().collect();
    order.sort_by(|a, b| rs.metas[*b.0].sev.cmp(&rs.metas[*a.0].sev).then(b.1.len().cmp(&a.1.len())).then(a.0.cmp(b.0)));
    for (r, fs) in order {
        let m = &rs.metas[*r];
        s += &format!("{}\t{}\t{}\t{}\n", m.id, m.sev.name(), fs.len(), m.msg);
        // spread the shown hits over files: the first per file before a second from the same one
        let mut shown = 0;
        for f in fs.iter().take(per_rule) {
            let note = match (f.conf, f.note.is_empty()) {
                (0, true) => String::new(),
                (0, false) => format!("  [{}]", f.note),
                (c, true) => format!("  [{}]", conf_name(c)),
                (c, false) => format!("  [{}; {}]", conf_name(c), f.note),
            };
            s += &format!("  {}:{} #{}  {}{}\n", f.file, f.line, f.id, f.text, note);
            shown += 1;
        }
        if fs.len() > shown {
            s += &format!("  ... {} more (n={} shows more, or focus={} for this rule only)\n", fs.len() - shown, (per_rule * 4).min(200), m.id);
        }
    }
    if hidden > 0 {
        s += &format!("{hidden} info findings hidden (focus=info)\n");
    }
    if rep.maybe_hidden > 0 {
        s += &format!("{} low-confidence flow findings hidden (focus=maybe, or focus=int|mem|taint)\n", rep.maybe_hidden);
    }
    if rep.syntax_errors > 0 {
        s += &format!("{} files have syntax errors; findings inside the broken parts are skipped\n", rep.syntax_errors);
    }
    s
}

pub fn render_json(rs: &RuleSet, rep: &Report, min: Sev) -> String {
    let rows: Vec<serde_json::Value> = rep
        .findings
        .iter()
        .filter(|f| rs.metas[f.rule].sev >= min)
        .map(|f| serde_json::json!({"id": f.id, "rule": rs.metas[f.rule].id, "sev": rs.metas[f.rule].sev.name(), "file": f.file, "line": f.line, "text": f.text, "note": f.note, "msg": rs.metas[f.rule].msg, "conf": conf_name(f.conf), "trace": f.trace}))
        .collect();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &rep.findings {
        if rs.metas[f.rule].sev >= min {
            *counts.entry(rs.metas[f.rule].id.as_str()).or_default() += 1;
        }
    }
    serde_json::json!({"files": rep.files, "rules": rep.rules, "counts": counts, "findings": rows, "warnings": rep.warnings}).to_string()
}
