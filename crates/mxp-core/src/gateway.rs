//! The MCP face of the hub: four fixed tools, whatever number of servers stand behind them.

use std::sync::Arc;

use rmcp::{ServerHandler, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use crate::hub::Hub;

#[derive(Clone)]
pub struct Gateway {
    pub hub: Arc<Hub>,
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
}

fn text(s: String) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s)])
}
fn fail(s: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(s)])
}

#[tool_router]
impl Gateway {
    #[tool(description = "Find tools of the servers behind this gateway by words. Returns `server.tool - about [state]`. Start here.")]
    async fn search(&self, Parameters(a): Parameters<SearchArgs>) -> CallToolResult {
        let r = self.hub.search(&a.query, a.server.as_deref(), a.limit.unwrap_or(8)).await;
        let mut s = format!("{} of {} tools\n", r.hits.len(), r.total_tools);
        for n in &r.notes {
            s += &format!("note: {n}\n");
        }
        for h in &r.hits {
            s += &format!("{} - {} [{}]\n", h.tool, h.about, h.state);
        }
        text(s)
    }

    #[tool(description = "Signature and JSON schema of one tool (`server.tool`). Read it before the first call.")]
    async fn describe(&self, Parameters(a): Parameters<DescribeArgs>) -> CallToolResult {
        match self.hub.describe(&a.tool).await {
            Ok(v) => text(v.to_string()),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Call a tool `server.tool` with an args object. The server starts on first use and stops when idle. Long output is cut and saved to a file whose path is in the answer.")]
    async fn call(&self, Parameters(a): Parameters<CallArgs>) -> CallToolResult {
        match self.hub.call(&a.tool, a.args.unwrap_or_else(|| Value::Object(Default::default())), a.timeout_s).await {
            Ok(v) => serde_json::from_value::<CallToolResult>(v.clone()).unwrap_or_else(|_| text(v.to_string())),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "State of every server: cold, starting, ready, busy, hung, dead; pid, idle time, start time, calls, errors, running calls. With check=true also runs the config checks (commands exist, paths, state dir) without starting anything.")]
    async fn status(&self, Parameters(a): Parameters<StatusArgs>) -> CallToolResult {
        let mut s = self.hub.status_text();
        if a.check.unwrap_or(false) {
            let (ok, lines) = self.hub.doctor();
            s += &format!("--- check: {}\n{}\n", if ok { "all ok" } else { "problems" }, lines.join("\n"));
        }
        text(s)
    }
}

#[tool_handler(
    name = "mxp",
    version = "0.0.1",
    instructions = "Gateway to many MCP servers through 4 tools: search -> describe -> call, status for health. Servers start on first use."
)]
impl ServerHandler for Gateway {}
