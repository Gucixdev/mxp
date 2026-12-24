//! graphify: a code graph for any project, queried with SQL or with a few cheap lookup tools.
//!
//! One SQLite shard per project under `~/.local/share/mxp/graph` (or `$MXP_GRAPH_DIR`), opened only while a
//! tool runs. No arguments: serve MCP on stdio. With a command: `graphify index|sql|overview|find|outline|
//! trace|read|path|diagram|projects|schema ...` for use from a shell.

mod api;
mod arch;
mod check;
mod deps;
mod discover;
mod extra;
mod extract;
mod graph;
mod history;
mod rules;
mod index;
mod insight;
mod secrets;
mod store;
#[cfg(test)]
mod tests;
mod tools;

use rmcp::{ServiceExt, ServerHandler, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router, transport::stdio};
use schemars::JsonSchema;
use serde::Deserialize;

// One argument name per idea in every tool: project, target, to, dir, depth, n, q, view, focus.
// Doc comments on fields are sent to the model on every session, so each is a few words.

#[derive(Deserialize, JsonSchema)]
struct FindArgs {
    /// Name or part of one; a path or file:line works too.
    #[serde(alias = "name")]
    #[serde(alias = "query")]
    q: String,
    /// fn, struct, class, ...
    kind: Option<String>,
    /// File or symbol; ranks symbols close to it first.
    near: Option<String>,
    /// Max rows, default 15.
    #[serde(alias = "limit")]
    n: Option<usize>,
    /// Folder, name or number; omit if one project.
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ShowArgs {
    /// Symbol name, Type::method, node id, file path or file:line.
    #[serde(alias = "symbol")]
    #[serde(alias = "file")]
    target: String,
    /// Max source lines.
    #[serde(alias = "max_lines")]
    #[serde(alias = "limit")]
    n: Option<usize>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct LinksArgs {
    /// Symbol, file path or file:line.
    #[serde(alias = "symbol")]
    #[serde(alias = "file")]
    #[serde(alias = "from")]
    target: String,
    /// Other end: the chain.
    to: Option<String>,
    /// in (default) or out.
    dir: Option<String>,
    /// Hops, default 3.
    #[serde(alias = "max_hops")]
    depth: Option<usize>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct MapArgs {
    /// overview (default), arch, flow, report, god, surprising, questions, env, diagram, secrets, check.
    view: Option<String>,
    /// flow: folder. diagram: community id. check: file or folder, error|warn|info, a rule id, rules, int|mem|taint, maybe (low confidence), #id (trace).
    focus: Option<String>,
    /// Max rows for god, surprising, questions, secrets; check: hits per rule.
    #[serde(alias = "limit")]
    n: Option<usize>,
    project: Option<String>,
    /// Only for view=graph.json (the dashboard); left out of the schema to keep the tool list small.
    #[schemars(skip)]
    depth: Option<usize>,
    #[schemars(skip)]
    kinds: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SqlArgs {
    /// One SELECT. Empty: print the schema.
    #[serde(alias = "query")]
    q: Option<String>,
    /// Max rows, default 40.
    #[serde(alias = "limit")]
    n: Option<usize>,
    /// Max reply chars.
    chars: Option<usize>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct HistoryArgs {
    /// Symbol, file or file:line. Omit with from and to for all changes.
    target: Option<String>,
    /// Older commit: shows target then, or changes since.
    from: Option<String>,
    /// Newer commit, with from.
    to: Option<String>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ProjectsArgs {
    /// Folder; none lists projects.
    path: Option<String>,
    /// Reparse everything.
    force: Option<bool>,
    remove: Option<String>,
    /// discover (path = root) or index (path, size cap).
    action: Option<String>,
}

#[derive(Clone)]
struct Graphify;

fn out(r: anyhow::Result<String>) -> CallToolResult {
    match r {
        Ok(s) => CallToolResult::success(vec![ContentBlock::text(s)]),
        Err(e) => CallToolResult::error(vec![ContentBlock::text(e.to_string())]),
    }
}

/// The graph for the dashboard goes in `structuredContent`: the gateway cuts a long text block at 24 KB, which breaks JSON,
/// and leaves structured content alone. The text is one line, so nothing big is written to the gateway's blob folder.
fn graph_out(r: anyhow::Result<String>) -> CallToolResult {
    match r {
        Ok(s) => match serde_json::from_str::<serde_json::Value>(&s) {
            Ok(v) => {
                let note = format!("graph.json: {} nodes, {} edges, in structuredContent ({} bytes)", v["nodes"].as_array().map_or(0, Vec::len), v["edges"].as_array().map_or(0, Vec::len), s.len());
                let mut r = CallToolResult::success(vec![ContentBlock::text(note)]);
                r.structured_content = Some(v);
                r
            }
            Err(_) => out(Ok(s)),
        },
        e => out(e),
    }
}

#[tool_router]
impl Graphify {
    #[tool(description = "Find symbols by name, ranked. Use instead of grep.")]
    async fn find(&self, Parameters(a): Parameters<FindArgs>) -> CallToolResult {
        out(api::find(a.project.as_deref(), &a.q, a.kind.as_deref(), a.near.as_deref(), a.n))
    }
    #[tool(description = "Source and members of a symbol, or outline of a file.")]
    async fn show(&self, Parameters(a): Parameters<ShowArgs>) -> CallToolResult {
        out(api::show(a.project.as_deref(), &a.target, a.n))
    }
    #[tool(description = "Who uses target and what breaks if it changes; dir=out for what it uses; to= for the chain between two.")]
    async fn links(&self, Parameters(a): Parameters<LinksArgs>) -> CallToolResult {
        out(api::links(a.project.as_deref(), &a.target, a.to.as_deref(), a.dir.as_deref(), a.depth))
    }
    #[tool(description = "Project overview. Start here on an unknown project.")]
    async fn map(&self, Parameters(a): Parameters<MapArgs>) -> CallToolResult {
        let r = api::map_with(a.project.as_deref(), a.view.as_deref(), a.focus.as_deref(), a.n, a.depth, a.kinds.as_deref());
        if a.view.as_deref().map(str::trim) == Some("graph.json") { graph_out(r) } else { out(r) }
    }
    #[tool(description = "Read-only SQL over the code graph; empty q prints the schema.")]
    async fn sql(&self, Parameters(a): Parameters<SqlArgs>) -> CallToolResult {
        out(api::sql(a.project.as_deref(), a.q.as_deref(), a.n, a.chars))
    }
    #[tool(description = "Git time: commits that touched target, target at an older commit, or what changed between two.")]
    async fn history(&self, Parameters(a): Parameters<HistoryArgs>) -> CallToolResult {
        out(api::hist(a.project.as_deref(), a.target.as_deref(), a.from.as_deref(), a.to.as_deref()))
    }
    #[tool(description = "List projects, or index a folder; remove= drops one.")]
    async fn projects(&self, Parameters(a): Parameters<ProjectsArgs>) -> CallToolResult {
        out(api::projects(a.path.as_deref(), a.force, a.remove.as_deref(), a.action.as_deref()))
    }
}

#[tool_handler(
    name = "graphify",
    version = "0.1.0",
    instructions = "Code graph. map first, then find, show, links instead of reading files. target = name, file or file:line."
)]
impl ServerHandler for Graphify {}

fn cli(args: &[String]) -> anyhow::Result<String> {
    let a = |i: usize| args.get(i).map(String::as_str);
    let need = |i: usize, what: &str| a(i).ok_or_else(|| anyhow::anyhow!("missing {what}"));
    // graphify CMD [-p PROJECT] ARGS...
    let mut rest: Vec<&str> = Vec::new();
    let mut project: Option<&str> = None;
    let mut it = args.iter().skip(1).map(String::as_str);
    while let Some(x) = it.next() {
        if x == "-p" {
            project = it.next();
        } else {
            rest.push(x);
        }
    }
    let r = |i: usize, what: &str| rest.get(i).copied().ok_or_else(|| anyhow::anyhow!("missing {what}"));
    match need(0, "command")? {
        "show" => api::show(project, r(0, "target")?, rest.get(1).and_then(|x| x.parse().ok())),
        "links" => api::links(project, r(0, "target")?, rest.iter().find_map(|x| x.strip_prefix("to=")), rest.iter().find_map(|x| x.strip_prefix("dir=")), rest.iter().find_map(|x| x.strip_prefix("depth=")).and_then(|x| x.parse().ok())),
        "map" => {
            // depth=2 and kinds=fn,method may come after the view, for view=graph.json
            let pos: Vec<&str> = rest.iter().copied().filter(|x| !x.starts_with("depth=") && !x.starts_with("kinds=")).collect();
            api::map_with(
                project,
                pos.first().copied(),
                pos.get(1).copied(),
                pos.get(2).and_then(|x| x.parse().ok()),
                rest.iter().find_map(|x| x.strip_prefix("depth=")).and_then(|x| x.parse().ok()),
                rest.iter().find_map(|x| x.strip_prefix("kinds=")),
            )
        }
        "history" => api::hist(project, rest.iter().find(|x| !x.contains('=')).copied(), rest.iter().find_map(|x| x.strip_prefix("from=")), rest.iter().find_map(|x| x.strip_prefix("to="))),
        "index" => tools::t_index(r(0, "path")?, rest.contains(&"--force")),
        "sql" => tools::t_sql(project, r(0, "query")?, rest.get(1).and_then(|x| x.parse().ok()), rest.get(2).and_then(|x| x.parse::<usize>().ok()).map(|c| c / 4)),
        "schema" => Ok(tools::SCHEMA_HELP.to_string()),
        "projects" => match rest.first().copied() {
            Some(a @ ("discover" | "index")) => api::projects(rest.get(1).copied(), Some(rest.contains(&"--force")), None, Some(a)),
            _ => tools::t_projects(),
        },
        "overview" => tools::t_overview(project),
        "find" => api::find(project, r(0, "q")?, rest.get(1).copied().filter(|x| !x.contains('=')), rest.iter().find_map(|x| x.strip_prefix("near=")), None),
        "outline" => tools::t_outline(project, r(0, "file")?),
        "trace" => tools::t_trace(project, r(0, "symbol")?, rest.get(1).copied().unwrap_or("callers"), rest.get(2).and_then(|x| x.parse().ok())),
        "read" => tools::t_read(project, r(0, "symbol")?, None),
        "secrets" => tools::t_secrets(project, rest.first().and_then(|x| x.parse().ok())),
        "check" => api::map(project, Some("check"), rest.iter().find(|x| x.parse::<usize>().is_err()).copied(), rest.iter().find_map(|x| x.parse().ok())),
        "members" => tools::t_members(project, r(0, "symbol")?),
        "architecture" | "arch" => arch::t_architecture(project),
        "env" => deps::t_env(project),
        "flow" => arch::t_flow(project, rest.first().copied().filter(|x| *x != "json" && *x != "mermaid"), rest.iter().find(|x| **x == "json" || **x == "mermaid").copied()),
        "deps" => insight::t_deps(project, r(0, "file")?, rest.get(1).and_then(|x| x.parse().ok())),
        "filepath" => insight::t_filepath(project, r(0, "from")?, r(1, "to")?),
        "god" => insight::t_god(project, rest.first().and_then(|x| x.parse().ok())),
        "surprising" => insight::t_surprising(project, rest.first().and_then(|x| x.parse().ok())),
        "questions" => insight::t_questions(project, rest.first().and_then(|x| x.parse().ok())),
        "report" => insight::t_report(project),
        "impact" => arch::t_impact(project, r(0, "symbol")?, rest.get(1).and_then(|x| x.parse().ok())),
        "tree" => {
            let f = r(0, "file")?;
            let l = extract::Lang::from_path(f).ok_or_else(|| anyhow::anyhow!("unknown language"))?;
            Ok(extract::dump(l, &std::fs::read(f)?, rest.get(1).and_then(|x| x.parse().ok()).unwrap_or(8)))
        }
        "path" => tools::t_path(project, r(0, "from")?, r(1, "to")?, None),
        "diagram" => tools::t_diagram(project, rest.first().and_then(|x| x.parse().ok())),
        c => anyhow::bail!("unknown command {c}"),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        Graphify.serve(stdio()).await?.waiting().await?;
        return Ok(());
    }
    match cli(&args) {
        Ok(s) => print!("{s}"),
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
    Ok(())
}

#[cfg(test)]
mod surface {
    use super::*;

    /// The tool list is sent to the model every session. The old surface was 23 tools and 10952 bytes of JSON
    /// (about 2738 tokens at 4 bytes a token); this budget keeps the new one under a third of that.
    #[test]
    fn the_tool_list_stays_small_and_uses_one_vocabulary() {
        let tools = Graphify::tool_router().list_all();
        let names: Vec<String> = tools.iter().map(|t| t.name.to_string()).collect();
        assert_eq!(names.len(), 7, "{names:?}");
        let bytes = serde_json::to_string(&tools).unwrap().len();
        assert!(bytes < 4000, "tool list is {bytes} bytes");
        // the same idea has the same argument name in every tool
        for t in &tools {
            let schema = serde_json::to_value(&*t.input_schema).unwrap();
            let props = schema["properties"].as_object().unwrap();
            for bad in ["symbol", "file", "name", "query", "limit", "max_hops", "budget", "community", "from_commit"] {
                assert!(!props.contains_key(bad), "{} still has the argument {bad}", t.name);
            }
            if t.name != "projects" {
                assert!(props.contains_key("project"), "{} has no project argument", t.name);
            }
        }
    }

    /// callers written for the old tools (name, limit, symbol, query) keep working; the aliases cost nothing in the schema
    #[test]
    fn old_argument_names_still_deserialize() {
        let f: FindArgs = serde_json::from_value(serde_json::json!({"name": "x", "limit": 3})).unwrap();
        assert_eq!((f.q.as_str(), f.n), ("x", Some(3)));
        let s: ShowArgs = serde_json::from_value(serde_json::json!({"symbol": "x", "max_lines": 9})).unwrap();
        assert_eq!((s.target.as_str(), s.n), ("x", Some(9)));
        let q: SqlArgs = serde_json::from_value(serde_json::json!({"query": "SELECT 1"})).unwrap();
        assert_eq!(q.q.as_deref(), Some("SELECT 1"));
    }
}
