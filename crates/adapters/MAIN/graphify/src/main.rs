//! graphify: a code graph for any project, queried with SQL or with a few cheap lookup tools.
//!
//! One SQLite shard per project under `~/.local/share/mxp/graph` (or `$MXP_GRAPH_DIR`), opened only while a
//! tool runs. No arguments: serve MCP on stdio. With a command: `graphify index|sql|overview|find|outline|
//! trace|read|path|diagram|projects|schema ...` for use from a shell.

mod arch;
mod deps;
mod extract;
mod index;
mod insight;
mod secrets;
mod store;
mod tools;

use rmcp::{ServiceExt, ServerHandler, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router, transport::stdio};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct IndexArgs {
    /// Project folder to (re)index. Only changed files are parsed.
    path: String,
    /// Reparse everything.
    force: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct SqlArgs {
    /// One SELECT. Tables: files, nodes, edges, refs, imports, communities; views: symbols, calls. Call `schema` once.
    query: String,
    /// Project folder or name (see `projects`). Omit when only one is indexed.
    project: Option<String>,
    /// Max rows (default 40).
    limit: Option<usize>,
    /// Max tokens of output (default 1500).
    budget: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct SecretsArgs {
    project: Option<String>,
    /// Max rows (default 60).
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct ProjectArg {
    /// Project folder or name. Omit when only one is indexed.
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct FindArgs {
    /// Symbol name, or part of it (exact matches first), or `Type::method`.
    name: String,
    /// fn method struct enum trait impl class interface type mod const macro heading
    kind: Option<String>,
    project: Option<String>,
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct OutlineArgs {
    /// File path, or the end of it (`hub.rs`).
    file: String,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct TraceArgs {
    /// Symbol name, `Type::method`, or node id from `find`.
    symbol: String,
    /// callers (who uses it: the impact of changing it) or callees (what it uses)
    dir: String,
    /// 1-4, default 2
    depth: Option<usize>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ArchArgs {
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct FlowArgs {
    /// Folder or file prefix to zoom into, e.g. `src/net`. Files inside are drawn one by one, the rest as folders.
    focus: Option<String>,
    /// `mermaid` (default) or `json` (nodes with layer, edges with weight).
    format: Option<String>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct DepsArgs {
    /// File path, or its end (`src/main.rs`, `main.rs`) when that is unique.
    file: String,
    /// Hops to follow, default 2, max 6.
    depth: Option<usize>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct FilePathArgs {
    /// Start file.
    from: String,
    /// End file.
    to: String,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct TopArgs {
    /// How many rows, default 10 (questions: 3 per kind).
    limit: Option<usize>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ImpactArgs {
    /// Symbol name, `Type::method`, or node id from `find`.
    symbol: String,
    /// Hops to follow, default 3, max 8.
    depth: Option<usize>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct MembersArgs {
    /// Symbol name, `Type::method`, or node id from `find`.
    symbol: String,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ReadArgs {
    /// Symbol name, `Type::method`, or node id from `find`.
    symbol: String,
    /// Default 120.
    max_lines: Option<usize>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct PathArgs {
    from: String,
    to: String,
    /// Default 6.
    max_hops: Option<usize>,
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct DiagramArgs {
    /// Community id (from `overview`) to draw its files; omit for the communities of the whole project.
    community: Option<i64>,
    project: Option<String>,
}

#[derive(Clone)]
struct Graphify;

fn out(r: anyhow::Result<String>) -> CallToolResult {
    match r {
        Ok(s) => CallToolResult::success(vec![ContentBlock::text(s)]),
        Err(e) => CallToolResult::error(vec![ContentBlock::text(e.to_string())]),
    }
}

#[tool_router]
impl Graphify {
    #[tool(description = "Index a project folder into its graph (symbols, calls, imports, communities). Incremental. Other tools index on first use and refresh themselves, so you rarely need this.")]
    async fn index(&self, Parameters(a): Parameters<IndexArgs>) -> CallToolResult {
        out(tools::t_index(&a.path, a.force.unwrap_or(false)))
    }
    #[tool(description = "Query the code graph with SQL (read-only, one SELECT). Returns compact tab separated rows. Cheapest way to answer structural questions: longest functions, what calls X, unused code, most imported files.")]
    async fn sql(&self, Parameters(a): Parameters<SqlArgs>) -> CallToolResult {
        out(tools::t_sql(a.project.as_deref(), &a.query, a.limit, a.budget))
    }
    #[tool(description = "Tables, columns and example SQL for `sql`.")]
    async fn schema(&self) -> CallToolResult {
        out(Ok(tools::SCHEMA_HELP.to_string()))
    }
    #[tool(description = "Indexed projects with size and age.")]
    async fn projects(&self) -> CallToolResult {
        out(tools::t_projects())
    }
    #[tool(description = "One screen about a project: languages, symbol kinds, communities (the modules), most depended-on symbols. Start here instead of listing folders.")]
    async fn overview(&self, Parameters(a): Parameters<ProjectArg>) -> CallToolResult {
        out(tools::t_overview(a.project.as_deref()))
    }
    #[tool(description = "Find symbols by name: id, kind, qualified name, file:line, signature. Use instead of grep.")]
    async fn find(&self, Parameters(a): Parameters<FindArgs>) -> CallToolResult {
        out(tools::t_find(a.project.as_deref(), &a.name, a.kind.as_deref(), a.limit))
    }
    #[tool(description = "Symbols of one file with line ranges and signatures: the shape of a file for a fraction of its tokens. Use before reading a file.")]
    async fn outline(&self, Parameters(a): Parameters<OutlineArgs>) -> CallToolResult {
        out(tools::t_outline(a.project.as_deref(), &a.file))
    }
    #[tool(description = "Callers (impact) or callees of a symbol, breadth first, with confidence (local, unique, ambiguous).")]
    async fn trace(&self, Parameters(a): Parameters<TraceArgs>) -> CallToolResult {
        out(tools::t_trace(a.project.as_deref(), &a.symbol, &a.dir, a.depth))
    }
    #[tool(description = "Source of one symbol with line numbers, not the whole file.")]
    async fn read(&self, Parameters(a): Parameters<ReadArgs>) -> CallToolResult {
        out(tools::t_read(a.project.as_deref(), &a.symbol, a.max_lines))
    }
    #[tool(description = "Where secrets sit in the code (keys, tokens, passwords, private keys): file, line and kind, never the value. Every other tool shows such values masked as «secret».")]
    async fn secrets(&self, Parameters(a): Parameters<SecretsArgs>) -> CallToolResult {
        out(tools::t_secrets(a.project.as_deref(), a.limit))
    }
    #[tool(description = "How the project is built, in one page: manifests and external dependencies, entry points, layers of folders (what sits on what), dependency cycles, strongest links, files used by most others, the flow out of the main entry, and functions nothing names. Start here on a project you do not know.")]
    async fn architecture(&self, Parameters(a): Parameters<ArchArgs>) -> CallToolResult {
        out(arch::t_architecture(a.project.as_deref()))
    }
    #[tool(description = "The environment a project assumes: runtimes and toolchains (rust-toolchain, .nvmrc, go.mod, requires-python, Dockerfile images), the environment variables its code reads (names only, with where, and whether an env file declares them), and its dependencies: which declared ones the code really imports, which no file imports, which imports no manifest declares. Env file values are never read into the answer.")]
    async fn env(&self, Parameters(a): Parameters<ArchArgs>) -> CallToolResult {
        out(deps::t_env(a.project.as_deref()))
    }
    #[tool(description = "Diagram of how files and folders feed each other (like gitdiagram): mermaid flowchart, folders as groups, entry files marked, edge weight = links. Big projects are drawn per folder; pass `focus` to zoom into one folder file by file.")]
    async fn flow(&self, Parameters(a): Parameters<FlowArgs>) -> CallToolResult {
        out(arch::t_flow(a.project.as_deref(), a.focus.as_deref(), a.format.as_deref()))
    }
    #[tool(description = "File to file: what one file needs and what needs it (imports, calls, type links; weights and kinds per file), transitively by hop, with test files marked and a note when it sits in a dependency cycle. Raw rows: SQL view `file_edges`.")]
    async fn deps(&self, Parameters(a): Parameters<DepsArgs>) -> CallToolResult {
        out(insight::t_deps(a.project.as_deref(), &a.file, a.depth))
    }
    #[tool(description = "The shortest chain of files between two files (a needs ... needs b, else the other way, else ignoring direction): how does X reach Y.")]
    async fn filepath(&self, Parameters(a): Parameters<FilePathArgs>) -> CallToolResult {
        out(insight::t_filepath(a.project.as_deref(), &a.from, &a.to))
    }
    #[tool(description = "God nodes: the symbols most code leans on (by distinct files) and the hub files by fan-in and fan-out. Change these with care.")]
    async fn god(&self, Parameters(a): Parameters<TopArgs>) -> CallToolResult {
        out(insight::t_god(a.project.as_deref(), a.limit))
    }
    #[tool(description = "Surprising links: relations that cross communities (the only one between two), languages, or hang an edge of the graph on a hub, scored, with the reason and the INFERRED/AMBIGUOUS mark.")]
    async fn surprising(&self, Parameters(a): Parameters<TopArgs>) -> CallToolResult {
        out(insight::t_surprising(a.project.as_deref(), a.limit))
    }
    #[tool(description = "Questions this graph can answer, found from the graph itself: what breaks, why one symbol bridges communities, which ambiguous call, which cycle, which file nothing links to.")]
    async fn questions(&self, Parameters(a): Parameters<TopArgs>) -> CallToolResult {
        out(insight::t_questions(a.project.as_deref(), a.limit))
    }
    #[tool(description = "One page like the original graphify's GRAPH_REPORT: shape of the project, god nodes, surprising links, questions. Start here when you want the original's overview.")]
    async fn report(&self, Parameters(a): Parameters<ArchArgs>) -> CallToolResult {
        out(insight::t_report(a.project.as_deref()))
    }
    #[tool(description = "What a change to one symbol can break: everything that calls, references, extends or implements it, transitively, grouped by file, with the test files among them.")]
    async fn impact(&self, Parameters(a): Parameters<ImpactArgs>) -> CallToolResult {
        out(arch::t_impact(a.project.as_deref(), &a.symbol, a.depth))
    }
    #[tool(description = "Fields, enum variants, parameters, return type and methods of one symbol, with the types as written: a struct or class at a glance.")]
    async fn members(&self, Parameters(a): Parameters<MembersArgs>) -> CallToolResult {
        out(tools::t_members(a.project.as_deref(), &a.symbol))
    }
    #[tool(description = "Shortest chain of calls, inheritance and imports between two symbols.")]
    async fn path(&self, Parameters(a): Parameters<PathArgs>) -> CallToolResult {
        out(tools::t_path(a.project.as_deref(), &a.from, &a.to, a.max_hops))
    }
    #[tool(description = "Mermaid diagram of the architecture: communities and the edges between them, or the files of one community.")]
    async fn diagram(&self, Parameters(a): Parameters<DiagramArgs>) -> CallToolResult {
        out(tools::t_diagram(a.project.as_deref(), a.community))
    }
}

#[tool_handler(
    name = "graphify",
    version = "0.0.1",
    instructions = "Code graph for any project. Start with overview, then find/outline/trace/read instead of reading files; sql for anything structural (call schema once)."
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
        "index" => tools::t_index(r(0, "path")?, rest.contains(&"--force")),
        "sql" => tools::t_sql(project, r(0, "query")?, rest.get(1).and_then(|x| x.parse().ok()), None),
        "schema" => Ok(tools::SCHEMA_HELP.to_string()),
        "projects" => tools::t_projects(),
        "overview" => tools::t_overview(project),
        "find" => tools::t_find(project, r(0, "name")?, rest.get(1).copied(), None),
        "outline" => tools::t_outline(project, r(0, "file")?),
        "trace" => tools::t_trace(project, r(0, "symbol")?, rest.get(1).copied().unwrap_or("callers"), rest.get(2).and_then(|x| x.parse().ok())),
        "read" => tools::t_read(project, r(0, "symbol")?, None),
        "secrets" => tools::t_secrets(project, rest.first().and_then(|x| x.parse().ok())),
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
