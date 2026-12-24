//! The tool surface: seven tools with the same argument names everywhere. A `target` is a symbol name, `Type::method`,
//! a node id, a file path or `file:line`, and is told apart here, so a caller never picks the right flag first.
//! Everything below calls the older per-topic functions; their output is unchanged.

use anyhow::{Result, bail};
use rusqlite::Connection;

use crate::tools::{self, is_file, open, rows};
use crate::{arch, deps, history, insight};

/// what a `target` argument names
#[derive(Debug, PartialEq)]
pub enum Target {
    File(String),
    /// a symbol, as text that `pick` understands (a node id when it came from file:line)
    Sym(String),
}

pub fn classify(c: &Connection, t: &str) -> Result<Target> {
    let t = t.trim().trim_start_matches("./");
    if t.is_empty() {
        bail!("target is empty: pass a symbol name, a file path or file:line");
    }
    if let Some((f, l)) = t.rsplit_once(':')
        && let Ok(line) = l.parse::<i64>()
        && let Some(fid) = is_file(c, f)?
    {
        let r = rows(
            c,
            "SELECT id FROM nodes WHERE file_id=?1 AND kind NOT IN ('file','note','cite') AND line<=?2 AND coalesce(end_line,line)>=?2 ORDER BY coalesce(end_line,line)-line, id LIMIT 1",
            &[&fid, &line],
        )?;
        return match r.first() {
            Some(x) => Ok(Target::Sym(x[0].clone())),
            None => bail!("no symbol at {t}: that line is outside every function and type; pass the file alone to see its outline"),
        };
    }
    if is_file(c, t)?.is_some() {
        let p = rows(c, "SELECT path FROM files WHERE path=?1 OR path LIKE '%/'||?1 ORDER BY length(path) LIMIT 1", &[&t])?;
        return Ok(Target::File(p[0][0].clone()));
    }
    Ok(Target::Sym(t.to_string()))
}

/// a failed lookup says what to type next instead of only what went wrong
fn hint(project: Option<&str>, e: anyhow::Error) -> anyhow::Error {
    let m = e.to_string();
    if let Some(name) = m.strip_prefix("no symbol '").and_then(|r| r.split('\'').next()) {
        let near = open(project).ok().and_then(|sh| {
            let w = tools::words(name).into_iter().max_by_key(|w| w.len())?;
            let r = rows(&sh.c, "SELECT DISTINCT name FROM nodes WHERE kind NOT IN ('file','note','cite') AND name LIKE '%'||?1||'%' LIMIT 3", &[&w]).ok()?;
            Some(r.into_iter().map(|x| x[0].clone()).collect::<Vec<_>>())
        });
        let more = near.filter(|n| !n.is_empty()).map(|n| format!(" (similar: {})", n.join(", "))).unwrap_or_default();
        return anyhow::anyhow!("no symbol '{name}': run find q={name}{more}");
    }
    e
}

pub fn find(project: Option<&str>, q: &str, kind: Option<&str>, near: Option<&str>, n: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    // a path or file:line is not a name: answer as show would
    if let Ok(Target::File(_)) = classify(&sh.c, q) {
        return show(project, q, n);
    }
    if q.contains(':') && !q.contains("::") && let Ok(Target::Sym(id)) = classify(&sh.c, q) {
        return show(project, &id, n);
    }
    drop(sh);
    tools::t_find(project, q, kind, n, near)
}

pub fn show(project: Option<&str>, target: &str, n: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let t = classify(&sh.c, target)?;
    drop(sh);
    match t {
        Target::File(f) => tools::t_outline(project, &f),
        Target::Sym(s) => {
            let members = tools::t_members(project, &s).map_err(|e| hint(project, e))?;
            if members.starts_with("several symbols") {
                return Ok(members);
            }
            let code = tools::t_read(project, &s, n)?;
            // the member list repeats the header line of the source; keep it only when it adds fields or methods
            let body = members.lines().skip(1).collect::<Vec<_>>().join("\n");
            Ok(if body.trim().is_empty() { code } else { format!("{members}{code}") })
        }
    }
}

pub fn links(project: Option<&str>, target: &str, to: Option<&str>, dir: Option<&str>, depth: Option<usize>) -> Result<String> {
    let sh = open(project)?;
    let a = classify(&sh.c, target)?;
    let b = match to.map(str::trim).filter(|x| !x.is_empty()) {
        Some(x) => Some(classify(&sh.c, x)?),
        None => None,
    };
    drop(sh);
    let dir = dir.map(str::trim).filter(|d| !d.is_empty()).unwrap_or("in");
    if !matches!(dir, "in" | "out") {
        bail!("dir is `in` (who uses it, the default) or `out` (what it uses), got '{dir}'");
    }
    match (a, b) {
        (Target::File(x), Some(Target::File(y))) => insight::t_filepath(project, &x, &y),
        (Target::Sym(x), Some(Target::Sym(y))) => tools::t_path(project, &x, &y, depth).map_err(|e| hint(project, e)),
        (_, Some(_)) => bail!("target and to must both be files or both be symbols: pass two paths, or two names"),
        (Target::File(f), None) => insight::t_deps(project, &f, depth),
        (Target::Sym(s), None) if dir == "in" => arch::t_impact(project, &s, depth).map_err(|e| hint(project, e)),
        (Target::Sym(s), None) => tools::t_trace(project, &s, "callees", depth).map_err(|e| hint(project, e)),
    }
}

pub const VIEWS: &str = "overview, arch, flow, report, god, surprising, questions, env, diagram, secrets, check";

pub fn map(project: Option<&str>, view: Option<&str>, focus: Option<&str>, n: Option<usize>) -> Result<String> {
    map_with(project, view, focus, n, None, None)
}

/// `depth` and `kinds` belong to the hidden `graph.json` view only; they are not in the tool schema.
pub fn map_with(project: Option<&str>, view: Option<&str>, focus: Option<&str>, n: Option<usize>, depth: Option<usize>, kinds: Option<&str>) -> Result<String> {
    match view.map(str::trim).filter(|v| !v.is_empty()).unwrap_or("overview") {
        "overview" => tools::t_overview(project),
        "arch" | "architecture" => arch::t_architecture(project),
        "flow" => arch::t_flow(project, focus, None),
        // the dashboard draws this one; not listed in the tool schema to keep it short
        "flow.json" => arch::t_flow(project, focus, Some("json")),
        // the dashboard draws this one too
        "graph.json" => crate::graph::t_graph(project, focus, depth, n, kinds),
        "report" => insight::t_report(project),
        "god" => insight::t_god(project, n),
        "surprising" => insight::t_surprising(project, n),
        "questions" => insight::t_questions(project, n),
        "env" => deps::t_env(project),
        "diagram" => {
            let c = match focus.map(str::trim).filter(|f| !f.is_empty()) {
                Some(f) => Some(f.parse::<i64>().map_err(|_| anyhow::anyhow!("for view=diagram, focus is a community id from overview, e.g. focus=3"))?),
                None => None,
            };
            tools::t_diagram(project, c)
        }
        "secrets" => tools::t_secrets(project, n),
        "check" => crate::check::t_check(project, focus, n, false),
        // the dashboard reads this one
        "check.json" => crate::check::t_check(project, focus, n, true),
        v => bail!("view '{v}' is not one of: {VIEWS}"),
    }
}

pub fn sql(project: Option<&str>, q: Option<&str>, n: Option<usize>, chars: Option<usize>) -> Result<String> {
    match q.map(str::trim).filter(|x| !x.is_empty() && *x != "schema") {
        None => Ok(tools::SCHEMA_HELP.to_string()),
        // the renderer counts tokens of about four characters
        Some(q) => tools::t_sql(project, q, n, chars.map(|c| c / 4)),
    }
}

pub fn hist(project: Option<&str>, target: Option<&str>, from: Option<&str>, to: Option<&str>) -> Result<String> {
    let t = match target.map(str::trim).filter(|x| !x.is_empty()) {
        Some(t) => {
            let sh = open(project)?;
            Some(match classify(&sh.c, t) {
                Ok(Target::File(f)) => f,
                Ok(Target::Sym(s)) => s,
                Err(e) => return Err(e),
            })
        }
        None => None,
    };
    history::t_history(project, t.as_deref(), from.map(str::trim).filter(|x| !x.is_empty()), to.map(str::trim).filter(|x| !x.is_empty()))
}

pub fn projects(path: Option<&str>, force: Option<bool>, remove: Option<&str>, action: Option<&str>) -> Result<String> {
    if let Some(r) = remove.map(str::trim).filter(|r| !r.is_empty()) {
        return tools::t_remove(r);
    }
    let path = path.map(str::trim).filter(|p| !p.is_empty());
    match action.map(str::trim).filter(|a| !a.is_empty()) {
        Some("discover") => crate::discover::t_discover(path, force.unwrap_or(false)),
        Some("index") => crate::discover::t_index(path.ok_or_else(|| anyhow::anyhow!("action=index needs `path`"))?),
        Some(a) => bail!("unknown action '{a}': discover (repositories without a graph under the roots; path= replaces the roots, force= walks again) or index (path= folder, with the size cap)"),
        None => match path {
            Some(p) => tools::t_index(p, force.unwrap_or(false)),
            None => tools::t_projects(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::demo;

    fn p() -> Option<&'static str> {
        demo().to_str()
    }

    #[test]
    fn a_target_is_told_apart_without_flags() {
        let c = open(p()).unwrap();
        assert_eq!(classify(&c.c, "b.py").unwrap(), Target::File("b.py".into()));
        assert_eq!(classify(&c.c, "helper").unwrap(), Target::Sym("helper".into()));
        assert_eq!(classify(&c.c, "Child::run").unwrap(), Target::Sym("Child::run".into()));
        // line 5 of b.py is inside helper; the answer is its node id
        let Target::Sym(id) = classify(&c.c, "b.py:5").unwrap() else { panic!("not a symbol") };
        assert!(id.parse::<i64>().is_ok(), "{id}");
    }

    #[test]
    fn show_gives_a_file_outline_or_a_symbol_with_its_source() {
        assert!(show(p(), "b.py", None).unwrap().contains("helper"));
        let s = show(p(), "b.py:5", None).unwrap();
        assert!(s.contains("return x"), "{s}");
    }

    #[test]
    fn find_accepts_a_path_as_well_as_a_name() {
        assert!(find(p(), "b.py", None, None, None).unwrap().contains("helper"));
        assert!(find(p(), "helper", None, None, None).unwrap().contains("b.py"));
    }

    #[test]
    fn links_picks_the_right_question_from_what_it_is_given() {
        // symbol, default direction: who breaks if it changes
        assert!(links(p(), "helper", None, None, None).unwrap().contains("go"));
        // symbol, out: what it uses
        assert!(links(p(), "go", None, Some("out"), None).is_ok());
        // file: file-level neighbours
        assert!(links(p(), "a.py", None, None, None).unwrap().contains("b.py"));
        // two files: the chain between them
        assert!(links(p(), "a.py", Some("b.py"), None, None).is_ok());
        // mixed ends: the error says what to pass
        let e = links(p(), "a.py", Some("helper"), None, None).unwrap_err().to_string();
        assert!(e.contains("both be files or both be symbols"), "{e}");
        let e = links(p(), "helper", None, Some("sideways"), None).unwrap_err().to_string();
        assert!(e.contains("`in`") && e.contains("`out`"), "{e}");
    }

    #[test]
    fn an_unknown_symbol_says_which_call_to_try() {
        let e = show(p(), "helpr", None).unwrap_err().to_string();
        assert!(e.contains("find q=helpr"), "{e}");
    }

    #[test]
    fn map_defaults_to_the_overview_and_lists_its_views_on_a_typo() {
        assert!(map(p(), None, None, None).unwrap().contains("languages:"));
        let e = map(p(), Some("overwiev"), None, None).unwrap_err().to_string();
        assert!(e.contains("overview") && e.contains("secrets"), "{e}");
    }

    fn graph(focus: Option<&str>, n: Option<usize>) -> anyhow::Result<serde_json::Value> {
        map(p(), Some("graph.json"), focus, n).map(|s| serde_json::from_str(&s).expect("graph.json is JSON"))
    }

    #[test]
    fn graph_json_lists_symbols_with_their_links_and_modules() {
        let g = graph(None, None).unwrap();
        for k in ["project", "focus", "total", "cut", "communities", "nodes", "edges"] {
            assert!(g.get(k).is_some(), "no {k} in {g}");
        }
        let nodes = g["nodes"].as_array().unwrap();
        let names: Vec<&str> = nodes.iter().map(|n| n["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"helper") && names.contains(&"go"), "{names:?}");
        for n in nodes {
            for k in ["id", "name", "kind", "file", "line", "end_line", "community", "degree"] {
                assert!(n.get(k).is_some(), "node without {k}: {n}");
            }
            let kind = n["kind"].as_str().unwrap();
            assert!(!["file", "note", "cite", "impl", "mod", "heading", "section"].contains(&kind), "{kind} is drawn");
        }
        // go calls helper: that edge is there, both ends are listed nodes
        let id_of = |name: &str| nodes.iter().find(|n| n["name"] == name).unwrap()["id"].clone();
        let (go, helper) = (id_of("go"), id_of("helper"));
        assert!(g["edges"].as_array().unwrap().iter().any(|e| e["s"] == go && e["t"] == helper), "{}", g["edges"]);
        assert!(g["total"]["nodes"].as_u64().unwrap() >= nodes.len() as u64);
    }

    #[test]
    fn graph_json_focus_keeps_the_file_and_follows_one_hop() {
        let g = graph(Some("c.py"), None).unwrap();
        let names: Vec<&str> = g["nodes"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"other"), "{names:?}");
        // a folder prefix and a symbol id are focuses too
        assert!(graph(Some("lib.rs"), None).unwrap()["nodes"].as_array().unwrap().iter().any(|n| n["name"] == "make"));
        let id = crate::tests::rows(demo(), "SELECT id FROM nodes WHERE name='helper'")[0][0].clone();
        let g = graph(Some(&id), None).unwrap();
        assert!(g["nodes"].as_array().unwrap().iter().any(|n| n["name"] == "helper"));
    }

    #[test]
    fn graph_json_keeps_the_focus_when_n_cuts_the_rest() {
        let g = graph(Some("b.py"), Some(1)).unwrap();
        let nodes = g["nodes"].as_array().unwrap();
        assert!(!nodes.is_empty() && nodes.len() <= 3, "{} nodes", nodes.len());
        assert!(g["cut"]["nodes"].as_u64().unwrap() > 0, "{g}");
        let id = crate::tests::rows(demo(), "SELECT id FROM nodes WHERE name='mk'")[0][0].clone();
        let g = graph(Some(&id), Some(1)).unwrap();
        assert!(g["nodes"].as_array().unwrap().iter().any(|n| n["name"] == "mk"), "{g}");
    }

    #[test]
    fn graph_json_unknown_focus_is_a_short_error() {
        let e = graph(Some("no/such/place"), None).unwrap_err().to_string();
        assert!(e.contains("no/such/place") && e.len() < 200, "{e}");
    }

    #[test]
    fn sql_without_a_query_prints_the_schema() {
        assert!(sql(p(), None, None, None).unwrap().contains("edges(src,dst,kind,conf,line)"));
        assert!(sql(p(), Some("SELECT count(*) FROM files"), None, None).unwrap().contains("count"));
    }

    #[test]
    fn sql_chars_moves_the_cut_of_the_reply() {
        let q = Some("SELECT printf('%0100d', a.id) AS x FROM nodes a, nodes b LIMIT 300");
        let cut = |chars: Option<usize>| sql(p(), q, Some(300), chars).unwrap();
        let (small, default, big) = (cut(Some(1000)), cut(None), cut(Some(40_000)));
        let rows = |s: &str| s.lines().filter(|l| l.len() >= 100).count();
        assert!(rows(&small) < rows(&default), "{} vs {}", rows(&small), rows(&default));
        assert!(default.len() <= 6100, "default reply is {} bytes", default.len());
        assert_eq!(rows(&big), 300);
    }

    #[test]
    fn the_schema_text_names_every_relation_kind() {
        let help = tools::SCHEMA_HELP;
        for k in [
            "calls", "extends", "implements", "references", "instantiates", "imports", "contains", "inherits", "imports_from", "re_exports", "dynamic_import", "includes", "mixes_in", "embeds", "indirect_call", "case_of", "method", "defines", "rationale_for", "cites", "requires_env", "handles", "emits", "listens", "registers", "tests", "reads_config",
        ] {
            assert!(help.contains(k), "SCHEMA_HELP does not mention {k}");
        }
    }
}
