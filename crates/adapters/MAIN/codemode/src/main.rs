//! codemode: run bash or TypeScript for the model in a sandbox, keep snippets, count what is used.
//!
//! Tools: `run`, `types`, `snippet`, `tool`, `stats` (also the history of bash commands) and `adapters` (the connectors tab of the
//! dashboard: on/off switches and the keys typed in it). Everything is local: one SQLite file, `history.jsonl`, `adapters-off.json`
//! and `keys/keys.env` in the state dir.

mod adapters;
mod bridge;
mod db;
mod dts;
mod exec;
mod hint;
mod history;
mod keys;
mod omni;
mod store;
mod switch;

use std::sync::Arc;

use rmcp::{ServiceExt, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router, transport::stdio, ServerHandler};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
struct RunArgs {
    /// "bash" (default) or "ts" (TypeScript on Deno). Taken from the snippet when `snippet` is given.
    lang: Option<String>,
    /// Code to run. Give this or `snippet`.
    code: Option<String>,
    /// Name of a saved snippet to run.
    snippet: Option<String>,
    /// Arguments: an array becomes $1 $2 ... in bash; an object or array is also JSON in env ARGS (`args` in ts).
    args: Option<Value>,
    /// Save the code under this name when it exits 0 (new version if the name exists with other code).
    save_as: Option<String>,
    /// One line about the snippet, used with save_as.
    about: Option<String>,
    /// Comma separated tags, used with save_as.
    tags: Option<String>,
    /// Wall-clock limit in seconds (default 30, max 600).
    timeout_s: Option<u64>,
    /// Allow network (default false).
    net: Option<bool>,
    /// Writable folder (default: current dir). Everything else is read-only.
    cwd: Option<String>,
    /// ts only: have Deno type-check the code against the `tools` declarations (see `types`) before it runs; a type error fails the run with no side effects.
    check: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct TypesArgs {
    /// Servers to describe, comma separated (default: all, when the gateway has at most 60 tools; else the server list).
    servers: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SnippetArgs {
    /// save | list | get | delete | search | history | rate | score
    action: String,
    name: Option<String>,
    /// For save: bash or ts.
    lang: Option<String>,
    code: Option<String>,
    about: Option<String>,
    tags: Option<String>,
    /// For search: words; all must appear in name, about, tags or code.
    query: Option<String>,
    /// For get with action=history: version number.
    version: Option<i64>,
    /// For rate: who rates, `user` (what the person said) or `model` (your own judgement after using it; the default). The `code` score is computed from runs, failures, spread and recency.
    by: Option<String>,
    /// For rate: 1 (bad) to 5 (very useful).
    score: Option<i64>,
}

#[derive(Deserialize, JsonSchema)]
struct ToolArgs {
    /// save | run | list | get | history | delete | set (name, enabled: the dashboard on/off switch of an own tool)
    action: String,
    /// Tool name: a-z, 0-9, _ (starts with a letter).
    name: Option<String>,
    /// save: ts (default) or bash.
    lang: Option<String>,
    /// save: the whole file; its first line is the header `// mxp-tool: {"about":"...","net":["host"],"tags":"a,b"}` (`#` in bash).
    code: Option<String>,
    /// save: `args` for the test run, which must exit 0 before the tool is stored and committed. run: the args of the call.
    args: Option<Value>,
    /// list: words; all must appear in name, about, tags or hosts.
    query: Option<String>,
    /// get: a commit id from `history` (default: the current file).
    version: Option<String>,
    /// set: true switches the tool on, false off (a switched-off tool is refused by `run` and `tools.own.NAME`).
    enabled: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct StatsArgs {
    /// heatmap | top | commands (every command with runs, fails, last use) | summary | recent | fails | history (every command ever run, whole, newest first)
    view: String,
    /// Look back this many days (default 30).
    days: Option<i64>,
    /// For heatmap: "cmd:git" (one command), "snippet:name", or "ts" / "bash". Default: all runs. For commands: "bash", "ts" or "all" (default).
    of: Option<String>,
    /// For history: a case-insensitive substring of the command, snippet name or folder, or a regular expression written /like this/.
    q: Option<String>,
    /// For commands: show only the N most used commands (default: all of them).
    top: Option<i64>,
    /// For history: entries per page (default 50, at most 200).
    limit: Option<u64>,
    /// For history: page, from 1 (default 1).
    page: Option<u64>,
    /// For history: `json` gives {entries, page, limit, next_page}; default is text.
    #[serde(rename = "as")]
    format: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct AdaptersArgs {
    /// list (default) | set | keys | key | key_clear
    action: Option<String>,
    /// For set: the adapter id (see list).
    id: Option<String>,
    /// For set: true switches the adapter on, false off.
    enabled: Option<bool>,
    /// For key and key_clear: the key name, as an adapter lists it (SLACK_TOKEN).
    name: Option<String>,
    /// For key: the value to store; write only, never shown again. (The name has `secret` in it so that the gateway audit and the bash history hide it.)
    secret: Option<Value>,
    /// For list and keys: `json` gives {adapters, core, off}; default is text.
    #[serde(rename = "as")]
    format: Option<String>,
}

#[derive(Clone)]
struct Codemode {
    db: Arc<db::Db>,
    hist: Arc<history::History>,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn text(s: String) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s)])
}
fn fail(s: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(s)])
}

#[tool_router]
impl Codemode {
    #[tool(description = "Run bash or TypeScript (Deno) in a bubblewrap sandbox: disk read-only, only cwd writable, no network unless net=true, secrets folders hidden. Bash is for the system (files, processes, pipes); TypeScript is for calling APIs with types: `tools.server.tool(args)` calls any gateway tool (see `types`), bash has `mx server.tool '{json}'`; check=true type-checks ts first. At most 200 tool calls a run; codemode.run is not callable from inside. Use `snippet` to run a saved one, `save_as` to keep a good one. Returns exit code, ms, stdout, stderr (cut at 16 KiB each).")]
    async fn run(&self, Parameters(a): Parameters<RunArgs>) -> CallToolResult {
        let (lang, code, snip) = match (&a.snippet, &a.code) {
            (Some(n), _) => match self.db.get_snippet(n) {
                Some(s) => (s.lang, s.code, Some(n.clone())),
                None => return fail(format!("no snippet {n:?}; `snippet` action=list shows the saved ones")),
            },
            (None, Some(c)) => (a.lang.clone().unwrap_or_else(|| "bash".into()), c.clone(), None),
            _ => return fail("give `code` or `snippet`".into()),
        };
        if lang != "bash" && lang != "ts" {
            return fail(format!("lang must be bash or ts, not {lang:?}"));
        }
        // the bridge is only made when the code can use it: `tools.x.y()` in ts, `mx x.y` in bash
        let check = a.check.unwrap_or(false) && lang == "ts";
        let uses = if lang == "ts" { code.contains("tools.") || code.contains("tools[") || omni::mentioned(&code) } else { code.contains("mx ") };
        let gw = bridge::Gateway::from_env();
        let mut dts = None;
        if check {
            let Some(g) = &gw else { return fail("check needs the gateway types; codemode was not started by mxp".into()) };
            let names = match dts::server_names(g).await {
                Ok(n) => dts::used_servers(&code, n.iter().map(String::as_str)),
                Err(e) => return fail(e),
            };
            match dts::for_servers(g, &names).await {
                Ok(d) => dts = Some(d),
                Err(e) => return fail(e),
            }
        }
        let br = if uses || check {
            match bridge::Bridge::start(gw, true) {
                Ok(b) => Some(b),
                Err(e) => return fail(format!("could not make the bridge socket: {e}")),
            }
        } else {
            None
        };
        let started = now();
        let cwd_used = std::fs::canonicalize(a.cwd.as_deref().unwrap_or(".")).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| a.cwd.clone().unwrap_or_else(|| ".".into()));
        let spec = exec::Spec {
            bridge: br.as_ref().map(|b| b.dir.clone()),
            dts,
            lang: lang.clone(),
            code: code.clone(),
            args: a.args.clone().unwrap_or(Value::Null),
            timeout: std::time::Duration::from_secs(a.timeout_s.unwrap_or(30).clamp(1, 600)),
            net: a.net.unwrap_or(false),
            hosts: Vec::new(),
            cwd: a.cwd.clone().unwrap_or_else(|| ".".into()).into(),
        };
        let o = exec::run(spec).await;
        let ok = o.exit == Some(0);
        self.db.record_run(&lang, &code, snip.as_deref(), o.ms, o.exit, ok, o.out_total + o.err_total);
        if lang == "ts" {
            switch::touch(&adapters::named_in(&code).iter().map(|x| x.to_string()).collect::<Vec<_>>(), started);
        }
        self.hist.add(&history::Run { ts: started, cwd: &cwd_used, exit: o.exit, ms: o.ms, snippet: snip.as_deref(), timed_out: o.timed_out, lang: &lang, cmd: &code });
        let mut head = match (o.timed_out, o.exit) {
            (true, _) => format!("timeout after {} s, killed", a.timeout_s.unwrap_or(30).clamp(1, 600)),
            (_, Some(c)) => format!("exit {c}  {} ms", o.ms),
            (_, None) => format!("killed by signal  {} ms", o.ms),
        };
        if let (Some(name), true) = (&a.save_as, ok) {
            match self.db.save_snippet(name, &lang, &code, a.about.as_deref().unwrap_or(""), a.tags.as_deref().unwrap_or("")) {
                Ok(m) => head += &format!("\nsaved: {m}"),
                Err(e) => head += &format!("\nnot saved: {e}"),
            }
        } else if a.save_as.is_some() {
            head += "\nnot saved: only a run that exits 0 is saved";
        }
        let mut body = format!("{head}\n--- stdout\n{}\n--- stderr\n{}", o.stdout, o.stderr);
        // the one line after the answer: keep a repeated command as a snippet, or run the one that exists (hint.rs); never for a failed run
        if hint::enabled(std::env::var(hint::ENV).ok().as_deref()) {
            if let Some(h) = hint::line(&self.db, &lang, &code, ok, snip.is_some(), a.save_as.is_some(), now()) {
                body += &format!("\n{h}");
            }
        }
        if ok { text(body) } else { fail(body) }
    }

    #[tool(description = "TypeScript declarations (`declare const tools: {...}`) for the gateway's tools, made from their schemas. Read them before writing ts for `run`: `tools.server.tool(args)` is a call through the gateway and returns its text (or structured result). With run check=true Deno proves the code fits them.")]
    async fn types(&self, Parameters(a): Parameters<TypesArgs>) -> CallToolResult {
        let Some(g) = bridge::Gateway::from_env() else { return fail("codemode was not started by mxp (MXP_REST is not set)".into()) };
        let all = match dts::server_names(&g).await {
            Ok(n) => n,
            Err(e) => return fail(e),
        };
        let names: Vec<String> = match a.servers.as_deref() {
            Some(l) => l.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
            None => all.clone(),
        };
        if a.servers.is_none() {
            let cat = g.catalog().await.unwrap_or_default();
            let n: usize = all.iter().map(|s| cat[s]["tools"].as_array().map_or(0, Vec::len)).sum();
            if n > 60 {
                return text(format!("{n} tools in {} servers: ask for some with servers=a,b\n{}", all.len(), all.join(", ")));
            }
        }
        match dts::for_servers(&g, &names).await {
            Ok(d) => text(d),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Saved snippets: save, list, get, delete, search, history, rate, score. A snippet is bash or TypeScript with a name, one line about it and tags; run it with `run` snippet=name. Every snippet has three scores: `user` and `model` (1-5, set with rate by=user|model; rate a snippet as `model` after it helped or failed you) and `code` (0-100, computed from how often, how reliably, on how many days and how recently it ran). list and search sort by the combined score; `score` name=X shows the numbers.")]
    async fn snippet(&self, Parameters(a): Parameters<SnippetArgs>) -> CallToolResult {
        let name = a.name.clone().unwrap_or_default();
        let r: Result<String, String> = match a.action.as_str() {
            "save" => match (&a.code, a.name.as_deref()) {
                (Some(c), Some(n)) => self.db.save_snippet(n, a.lang.as_deref().unwrap_or("bash"), c, a.about.as_deref().unwrap_or(""), a.tags.as_deref().unwrap_or("")),
                _ => Err("save needs name and code".into()),
            },
            "list" => Ok(self.db.list_snippets(None)),
            "search" => Ok(self.db.list_snippets(a.query.as_deref().or(a.name.as_deref()))),
            "get" => self.db.get_snippet(&name).map(|s| format!("{} ({}, v{})  {}\ntags: {}\n---\n{}", s.name, s.lang, s.version, s.about, s.tags, s.code)).ok_or(format!("no snippet {name:?}")),
            "history" => self.db.history(&name, a.version),
            "rate" => match a.score {
                Some(sc) => self.db.rate(&name, a.by.as_deref().unwrap_or("model"), sc),
                None => Err("rate needs score 1-5".into()),
            },
            "score" => self.db.score(&name),
            "delete" => self.db.delete_snippet(&name),
            x => Err(format!("unknown action {x:?}")),
        };
        match r {
            Ok(s) => text(s),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Own tools: reusable TypeScript or bash files kept in a git repo of their own (MXP_TOOLS_DIR), one file per tool; the way to wrap an API or a local job once and call it from any run as `tools.own.NAME(args)` (ts) or `mx own.NAME '{json}'` (bash). Actions: save (name, lang, code with the header line, args for a test run that must exit 0; then it is committed, never pushed), run (name, args), list (query), get (name, version), history (name), delete (name; stays in git). The header `// mxp-tool: {\"about\":\"..\",\"net\":[\"host\"],\"tags\":\"..\"}` lists the only hosts a ts tool can reach (none by default); a bash tool has no network. The tool reads `args` (ts) or $ARGS (bash) and prints its result, JSON when it parses. An own tool cannot call another own tool.")]
    async fn tool(&self, Parameters(a): Parameters<ToolArgs>) -> CallToolResult {
        let name = a.name.clone().unwrap_or_default();
        let gw = bridge::Gateway::from_env();
        let r: Result<String, String> = match a.action.as_str() {
            "save" => match &a.code {
                Some(c) => store::save(&name, a.lang.as_deref().unwrap_or("ts"), c, a.args.clone().unwrap_or(Value::Null), gw).await,
                None => Err("save needs name and code".into()),
            },
            "run" => store::run(&name, a.args.clone().unwrap_or(Value::Null), gw, false).await.map(|v| match v {
                Value::String(s) => s,
                v => v.to_string(),
            }),
            "list" => Ok(store::list(a.query.as_deref())),
            "get" => store::get(&name, a.version.as_deref()).await,
            "history" => store::history(&name).await,
            "delete" => store::delete(&name).await,
            "set" => match a.enabled {
                Some(on) => {
                    let known: Vec<String> = store::names().iter().map(|n| switch::tool_key(n)).collect();
                    let known: Vec<&str> = known.iter().map(String::as_str).collect();
                    switch::set(&known, &switch::tool_key(&name), on).map(|_| format!("{name}: {}; takes effect in the next call", if on { "on" } else { "off" }))
                }
                None => Err("set needs name and enabled (true or false)".into()),
            },
            x => Err(format!("unknown action {x:?}")),
        };
        match r {
            Ok(s) => text(s),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Usage of codemode: heatmap (weekday x hour of runs, or of one command `cmd:git`, or one snippet `snippet:name`), top (snippets, commands, slowest), recent, fails, and history: every bash command ever run through `run`, whole and newest first, with time, folder, exit code, duration and snippet name (q = substring or /regex/, limit, page, as=json). Secrets in a command are masked before it is stored; output is not stored.")]
    async fn stats(&self, Parameters(a): Parameters<StatsArgs>) -> CallToolResult {
        if a.view == "history" {
            let (limit, page) = (a.limit.unwrap_or(50).clamp(1, history::MAX_PAGE as u64) as usize, a.page.unwrap_or(1).max(1) as usize);
            return match self.hist.query(a.q.as_deref().unwrap_or(""), limit, page) {
                Ok((rows, more)) if a.format.as_deref() == Some("json") => text(json!({"entries": rows, "page": page, "limit": limit, "next_page": more.then_some(page + 1), "q": a.q.clone().unwrap_or_default()}).to_string()),
                Ok((rows, more)) => text(history::render_text(&rows, page, more)),
                Err(e) => fail(e),
            };
        }
        match self.db.stats(&a.view, a.days.unwrap_or(30).clamp(1, 3650), a.of.as_deref(), a.top) {
            Ok(s) => text(s),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Connectors (the adapters, `adapters.NAME` in a run) with an on/off switch each and the keys they need: action list (default; id, about, tags, enabled, whether its key is set; as=json for machines), set (id, enabled=true|false), keys (every key name an adapter reads and whether it is set: here, host or no; never a value), key (name, secret: store a key typed by the user in the key file of this host, `keys/keys.env` in the state dir, mode 0600; write only, never returned or logged; the environment and ~/.secrets win over it) and key_clear (name). Only names an adapter lists can be set. Prefer the connectors tab of the dashboard for typing a key: a model that passes a secret through a chat has it in the transcript. A switched-off adapter is not written into the next runs, `adapters.NAME` says it is switched off, `adapters.list()` shows it as not enabled and its HTTP calls are refused. `core` and `list` are part of every run and cannot be switched off. The state is kept in adapters-off.json of the state dir; own tools are switched the same way with the `tool` tool, action set (their keys appear as tool:NAME in `off` of the json). as=json gives {adapters, core, off, last_use, key_file}; `state` is ready, no key (key missing) or switched off (by you).")]
    async fn adapters(&self, Parameters(a): Parameters<AdaptersArgs>) -> CallToolResult {
        let known: Vec<&str> = adapters::all().iter().map(|x| x.id).collect();
        match a.action.as_deref().unwrap_or("list") {
            "list" => text(adapter_list(a.format.as_deref() == Some("json"))),
            "set" => match (a.id.as_deref(), a.enabled) {
                (Some(id), Some(on)) => match switch::set(&known, id, on) {
                    Ok(_) => text(format!("{id}: {}; takes effect in the next run", if on { "on" } else { "off" })),
                    Err(e) => fail(e),
                },
                _ => fail("set needs id and enabled (true or false)".into()),
            },
            "keys" => text(key_list(a.format.as_deref() == Some("json"))),
            "key" => match (a.name.as_deref(), &a.secret) {
                (Some(n), Some(Value::String(v))) => match key_store(n, v) {
                    Ok(t) => text(t),
                    Err(e) => fail(e),
                },
                (Some(_), Some(_)) => fail("secret must be a string".into()),
                _ => fail("key needs name and secret".into()),
            },
            "key_clear" => match a.name.as_deref() {
                Some(n) => match key_remove(n) {
                    Ok(t) => text(t),
                    Err(e) => fail(e),
                },
                None => fail("key_clear needs name".into()),
            },
            x => fail(format!("unknown action {x:?}: list, set, keys, key or key_clear")),
        }
    }
}

/// The adapters whose manifest reads the variable `name`.
fn needed_by(name: &str) -> Vec<&'static str> {
    adapters::all().iter().filter(|a| adapters::key_names(&a.manifest).iter().any(|k| k == name)).map(|a| a.id).collect()
}

/// Is `name` set by the environment or a key file of the host, not by the dashboard's file? (the merged lookup says yes and the file has none)
fn host_sets(name: &str) -> bool {
    (omni::cfg().key)(name).is_some() && !keys::here(name)
}

/// The action `key`. The answer holds the name and the adapters that read it, never the value.
fn key_store(name: &str, value: &str) -> Result<String, String> {
    let shadow = host_sets(name);
    keys::set(name, value)?;
    let who = needed_by(name).join(", ");
    Ok(format!(
        "{name}: stored in the key file of this host (mode 0600, only you can read it); {who} use it from the next run{}",
        if shadow { "; the environment or a key file of the host also sets it and wins over this one" } else { "" }
    ))
}

/// The action `key_clear`.
fn key_remove(name: &str) -> Result<String, String> {
    let was = keys::clear(name)?;
    let left = (omni::cfg().key)(name).is_some();
    Ok(format!("{name}: {}{}", if was { "removed from the key file" } else { "was not in the key file" }, if left { "; the environment or a key file of the host still sets it" } else { "" }))
}

/// The action `keys`: every settable name with where it is set (names and states, no values).
fn key_list(json_out: bool) -> String {
    let cfg = omni::cfg();
    let rows: Vec<Value> = keys::allowed().into_iter().map(|n| json!({"name": n, "state": keys::state_of(&n, (cfg.key)(&n).is_some()), "adapters": needed_by(&n)})).collect();
    if json_out {
        return json!({"keys": rows, "key_file": switch::dir().map(|d| keys::file(d).to_string_lossy().into_owned())}).to_string();
    }
    let word = |s: &str| match s {
        "here" => "set here",
        "host" => "set on the host",
        _ => "not set",
    };
    let mut o = String::new();
    for r in &rows {
        o += &format!("{:<24} {:<16} {}\n", r["name"].as_str().unwrap_or(""), word(r["state"].as_str().unwrap_or("")), r["adapters"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default());
    }
    o + "here = typed in the dashboard (keys/keys.env in the state dir); host = environment or ~/.secrets, which win over it"
}

/// The listing of the `adapters` tool: the host's own view of every adapter, with the switch.
fn adapter_list(json_out: bool) -> String {
    let rows = adapters::info(omni::cfg());
    let rows: Vec<Value> = rows
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let writes = r["writes"].as_array().is_some_and(|w| !w.is_empty());
            let mut tags = vec![r["kind"].as_str().unwrap_or("").to_string(), if writes { "writes".into() } else { "read only".into() }];
            tags.push(if r["key_set"] == true { "key set".into() } else { "no key".into() });
            if r["hosts"].as_array().is_some_and(|h| h.is_empty()) {
                tags.push("no network".into());
            }
            let mut o = r.clone();
            o["tags"] = json!(tags);
            o
        })
        .collect();
    if json_out {
        return json!({"adapters": rows, "core": switch::CORE, "off": switch::off(), "last_use": switch::last_use(), "key_file": switch::dir().map(|d| keys::file(d).to_string_lossy().into_owned())}).to_string();
    }
    let mut s = String::new();
    for r in &rows {
        s += &format!("{:<14} {:<3}  {}  {}\n", r["id"].as_str().unwrap_or(""), if r["enabled"] == true { "on" } else { "OFF" }, r["tags"].as_array().map(|t| t.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default(), r["about"].as_str().unwrap_or(""));
    }
    s + &format!("core ({}) is part of every run and cannot be switched off", switch::CORE.join(", "))
}

#[tool_handler(
    name = "codemode",
    version = "0.0.1",
    instructions = "Run bash/TypeScript in a sandbox (run), read the typed API of all tools (types), keep snippets (snippet), see what you use (stats)."
)]
impl ServerHandler for Codemode {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let dir = std::env::var_os("MXP_STATE").map(std::path::PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("XDG_STATE_HOME").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state"))).unwrap_or_default().join("mxp")
    });
    std::fs::create_dir_all(&dir)?;
    let db = Arc::new(db::Db::open(&dir.join("codemode.db"))?);
    switch::init(&dir);
    if let Err(e) = keys::init(&dir) {
        eprintln!("codemode: key file: {e}");
    }
    let hist = Arc::new(history::History::new(&dir));
    // runs from before the history file: copied once, read only (the old table keeps 60 characters, the gateway's audit 90)
    let n = hist.import(&db.old_bash_runs(), &dir.join("audit.jsonl"));
    if n > 0 {
        eprintln!("codemode: history: imported {n} older bash runs (first lines only)");
    }
    Codemode { db, hist }.serve(stdio()).await?.waiting().await?;
    Ok(())
}
