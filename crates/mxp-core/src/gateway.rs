//! The MCP face of the hub: four fixed tools, whatever number of servers stand behind them.

use std::sync::Arc;

use rmcp::{ServerHandler, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use crate::daemon::{enc, Remote};
use crate::hub::Hub;

/// Where the four tools are answered: by a hub in this process, or by the daemon that holds the one hub.
#[derive(Clone)]
pub enum Backend {
    Local(Arc<Hub>),
    Remote(Arc<Remote>),
}

#[derive(Clone)]
pub struct Gateway {
    pub backend: Backend,
}

#[derive(Deserialize, JsonSchema)]
struct SearchArgs {
    /// Words from the tool name or purpose, e.g. "blender render". Empty lists tools alphabetically.
    query: String,
    /// Only this server.
    server: Option<String>,
    /// Max results (default 8).
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct DescribeArgs {
    /// Tool as `server.tool`, as returned by search.
    tool: String,
}

#[derive(Deserialize, JsonSchema)]
struct StatusArgs {
    /// Also run the config checks.
    check: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct CallArgs {
    /// Tool as `server.tool`.
    tool: String,
    /// Arguments object, as in describe's signature.
    args: Option<Value>,
    /// Deadline in seconds; a server that does not answer is killed.
    timeout_s: Option<u64>,
    /// Your agent id (UUID) from `mxp.agents` action=register; sent to the daemon as `x-mxp-agent`.
    agent: Option<String>,
}

/// A hand-written input schema: schemars adds `$schema`, `format: uint64`, `minimum` and a `null` type to every
/// optional number, about a quarter of the four-tool list that every session pays for in tokens.
fn sch(s: &str) -> Arc<serde_json::Map<String, Value>> {
    Arc::new(serde_json::from_str(s).expect("static schema"))
}

fn text(s: String) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s)])
}
fn fail(s: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(s)])
}

fn search_text(total: usize, notes: &[String], hits: &[(String, String, String)]) -> String {
    let mut s = format!("{} of {} tools\n", hits.len(), total);
    for n in notes {
        s += &format!("note: {n}\n");
    }
    for (tool, about, state) in hits {
        s += &format!("{tool} - {about} [{state}]\n");
    }
    if let Some((tool, _, _)) = hits.first() {
        s += &format!("next: describe {tool}\n");
    }
    s
}

fn doctor_text(ok: bool, lines: &[String]) -> String {
    format!("--- check: {}\n{}\n", if ok { "all ok" } else { "problems" }, lines.join("\n"))
}

fn err_of(body: &str) -> String {
    serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_else(|| body.to_string())
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()
}

#[tool_router]
impl Gateway {
    #[tool(description = "Find tools of the servers behind this gateway by words. Returns `server.tool - about [state]`. Start here.", input_schema = sch(r#"{"type":"object","properties":{"query":{"type":"string","description":"Words from the tool name or purpose, e.g. \"blender render\". Empty lists tools alphabetically."},"server":{"type":"string","description":"Only this server."},"limit":{"type":"integer","description":"Max results (default 8)."}},"required":["query"]}"#))]
    async fn search(&self, Parameters(a): Parameters<SearchArgs>) -> CallToolResult {
        let limit = a.limit.unwrap_or(8);
        match &self.backend {
            Backend::Local(hub) => {
                let r = hub.search(&a.query, a.server.as_deref(), limit).await;
                let hits: Vec<_> = r.hits.iter().map(|h| (h.tool.clone(), h.about.clone(), h.state.to_string())).collect();
                text(search_text(r.total_tools, &r.notes, &hits))
            }
            Backend::Remote(r) => {
                let mut path = format!("/v1/search?q={}&limit={limit}", enc(&a.query));
                if let Some(s) = &a.server {
                    path += &format!("&server={}", enc(s));
                }
                match r.req("GET", &path, None).await {
                    Ok((200, b)) => {
                        let v: Value = serde_json::from_str(&b).unwrap_or_default();
                        let hits: Vec<_> = v["hits"].as_array().into_iter().flatten().map(|h| (h["tool"].as_str().unwrap_or("").to_string(), h["about"].as_str().unwrap_or("").to_string(), h["state"].as_str().unwrap_or("").to_string())).collect();
                        text(search_text(v["total_tools"].as_u64().unwrap_or(0) as usize, &strings(&v["notes"]), &hits))
                    }
                    Ok((_, b)) => fail(err_of(&b)),
                    Err(e) => fail(e),
                }
            }
        }
    }

    #[tool(description = "Signature and JSON schema of one tool (`server.tool`). Read it before the first call.", input_schema = sch(r#"{"type":"object","properties":{"tool":{"type":"string","description":"Tool as `server.tool`, as returned by search."}},"required":["tool"]}"#))]
    async fn describe(&self, Parameters(a): Parameters<DescribeArgs>) -> CallToolResult {
        match &self.backend {
            Backend::Local(hub) => match hub.describe(&a.tool).await {
                Ok(v) => text(v.to_string()),
                Err(e) => fail(e),
            },
            Backend::Remote(r) => match r.req("GET", &format!("/v1/describe?tool={}", enc(&a.tool)), None).await {
                Ok((200, b)) => text(b),
                Ok((_, b)) => fail(err_of(&b)),
                Err(e) => fail(e),
            },
        }
    }

    #[tool(description = "Call a tool `server.tool` with an args object. The server starts on first use and stops when idle. Long output is cut and saved to a file whose path is in the answer.", input_schema = sch(r#"{"type":"object","properties":{"tool":{"type":"string","description":"Tool as `server.tool`."},"args":{"type":"object","description":"Arguments object, as in describe's signature."},"timeout_s":{"type":"integer","description":"Deadline in seconds; a server that does not answer is killed."},"agent":{"type":"string","description":"Your agent id (UUID) from mxp.agents register."}},"required":["tool"]}"#))]
    async fn call(&self, Parameters(a): Parameters<CallArgs>) -> CallToolResult {
        let args = a.args.unwrap_or_else(|| Value::Object(Default::default()));
        let done = |v: Value| serde_json::from_value::<CallToolResult>(v.clone()).unwrap_or_else(|_| text(v.to_string()));
        match &self.backend {
            Backend::Local(hub) => match hub.call_as(Some(crate::daemon::local_who()), &a.tool, args, a.timeout_s).await {
                Ok(v) => done(v),
                Err(e) => fail(e),
            },
            Backend::Remote(r) => {
                let body = serde_json::json!({"tool": a.tool, "args": args, "timeout_s": a.timeout_s}).to_string();
                match r.req_as("POST", "/v1/call", Some(&body), a.agent.as_deref()).await {
                    Ok((200, b)) => done(serde_json::from_str(&b).unwrap_or_default()),
                    Ok((_, b)) => fail(err_of(&b)),
                    Err(e) => fail(e),
                }
            }
        }
    }

    #[tool(description = "State of every server: cold, starting, ready, busy, hung, dead; pid, idle time, start time, calls, errors, running calls. With check=true also runs the config checks (commands exist, paths, state dir) without starting anything.", input_schema = sch(r#"{"type":"object","properties":{"check":{"type":"boolean","description":"Also run the config checks."}}}"#))]
    async fn status(&self, Parameters(a): Parameters<StatusArgs>) -> CallToolResult {
        let check = a.check.unwrap_or(false);
        match &self.backend {
            Backend::Local(hub) => {
                let mut s = hub.status_text();
                if check {
                    let (ok, lines) = hub.doctor();
                    s += &doctor_text(ok, &lines);
                }
                text(s)
            }
            Backend::Remote(r) => {
                let mut s = match r.req("GET", "/v1/status.txt", None).await {
                    Ok((200, b)) => b,
                    Ok((_, b)) => return fail(err_of(&b)),
                    Err(e) => return fail(e),
                };
                if check {
                    if let Ok((200, b)) = r.req("GET", "/v1/doctor", None).await {
                        let v: Value = serde_json::from_str(&b).unwrap_or_default();
                        s += &doctor_text(v["ok"].as_bool().unwrap_or(false), &strings(&v["checks"]));
                    }
                }
                text(s)
            }
        }
    }
}

#[tool_handler(
    name = "mxp",
    version = "0.0.1",
    // Wording matters: the model reads this once per session, and it is the only place the gateway can say "use me instead of the shell".
    instructions = "Gateway to many MCP servers: search -> describe -> call, status for health. Servers start on first use. Prefer these over the shell and one-off tools: codemode.run batches bash/TypeScript steps (builds, tests, grep, curl) in one call; graphify.* finds code, links, static checks; gitforge.* does git/GitHub/GitLab; mem0.* is memory. Run search first. If a call is refused for a missing agent id, run mxp.agents action=register task=NAME once and pass the id as `agent` in every call."
)]
impl ServerHandler for Gateway {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_points_at_the_next_call() {
        let hits = vec![("graphify.find".to_string(), "find symbols".to_string(), "ready".to_string())];
        let s = search_text(1, &[], &hits);
        assert!(s.ends_with("next: describe graphify.find\n"), "{s}");
        assert!(!search_text(0, &[], &[]).contains("next:"));
    }

    #[test]
    fn the_call_tool_takes_an_agent_field() {
        let tools = Gateway::tool_router().list_all();
        let call = tools.iter().find(|t| t.name == "call").expect("call tool");
        let agent = call.input_schema.get("properties").and_then(|p| p.get("agent")).expect("the schema names the agent field");
        assert_eq!(agent["type"], "string");
        assert!(!call.input_schema.get("required").is_some_and(|r| r.to_string().contains("agent")), "it stays optional");
        let bytes = serde_json::to_string(&tools).unwrap().len();
        assert!(bytes < 2000, "the four tools cost {bytes} bytes of tools/list");
    }


    #[test]
    fn instructions_say_what_replaces_the_shell() {
        let i = include_str!("gateway.rs").lines().find(|l| l.trim_start().starts_with("instructions = ")).expect("instructions line");
        for w in ["codemode.run", "graphify", "gitforge", "mem0"] {
            assert!(i.contains(w), "{w} missing: {i}");
        }
    }

    #[tokio::test]
    async fn a_call_through_an_in_process_gateway_is_a_session() {
        let dir = std::env::temp_dir().join(format!("mxp-gw-{}", std::process::id()));
        let hub = Hub::new(Default::default(), dir);
        let g = Gateway { backend: Backend::Local(hub.clone()) };
        let r = g.call(Parameters(CallArgs { tool: "mxp.rules".into(), args: None, timeout_s: None, agent: None })).await;
        assert_ne!(r.is_error, Some(true), "{r:?}");
        let v = hub.sessions_json();
        let list = v.get("sessions").unwrap_or(&v).as_array().unwrap().clone();
        assert_eq!(list.len(), 1, "the dashboard of this process lists the client that called: {v}");
        assert_eq!(list[0]["pid"].as_str(), Some(std::process::id().to_string().as_str()), "{v}");
    }
}
