//! gitforge (formerly `forge`; the old binary name is built from this same file): one MCP server for the git ecosystem.
//! Six tools (`repo`, `blame`, `find`, `forge`, `change`, `grab`) over the system `git` binary and the GitHub and
//! GitLab REST APIs. MCP over stdio is spoken here directly (a few JSON-RPC methods), so there is no async runtime
//! and no MCP library in the binary.

mod audit;
mod backup;
mod bisect;
mod blame;
mod change;
#[cfg(test)]
mod fake;
mod find;
mod force;
#[cfg(test)]
mod force_tests;
mod forge;
mod gate;
mod git;
mod hunks;
mod grab;
#[cfg(test)]
mod http_tests;
#[cfg(test)]
mod local_tests;
#[cfg(test)]
mod p2_tests;
#[cfg(test)]
mod p3_tests;
mod net;
mod pick;
mod rebase;
mod remote;
mod resolve;
mod repo;
mod sandbox;
mod scan;
mod state;
mod text;
mod views;

use std::io::{BufRead, Write};

use serde_json::{Value, json};

/// The arguments object of a tool call, with typed access.
pub struct Args<'a>(pub &'a serde_json::Map<String, Value>);

impl Args<'_> {
    pub fn s(&self, k: &str) -> Option<&str> {
        self.0.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
    }
    /// The string as sent (commit messages, bodies, search text).
    pub fn raw(&self, k: &str) -> Option<&str> {
        self.0.get(k).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
    }
    pub fn n(&self, k: &str) -> Option<usize> {
        match self.0.get(k)? {
            Value::Number(n) => n.as_u64().map(|n| n as usize),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    pub fn b(&self, k: &str) -> bool {
        match self.0.get(k) {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s == "true",
            _ => false,
        }
    }
    pub fn list(&self, k: &str) -> Vec<String> {
        match self.0.get(k) {
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
            Some(Value::String(s)) if !s.trim().is_empty() => vec![s.trim().to_string()],
            _ => Vec::new(),
        }
    }
}

fn tool(name: &str, desc: &str, props: &[(&str, &str, &str)]) -> Value {
    let mut p = serde_json::Map::new();
    for (k, ty, d) in props {
        let mut o = serde_json::Map::new();
        o.insert("type".into(), json!(ty));
        if !d.is_empty() {
            o.insert("description".into(), json!(d));
        }
        if *ty == "array" {
            o.insert("items".into(), json!({"type": "string"}));
        }
        p.insert(k.to_string(), Value::Object(o));
    }
    json!({"name": name, "description": desc, "inputSchema": {"type": "object", "properties": p, "required": ["action"]}})
}

pub fn tools() -> Value {
    json!([
        tool("repo", "Local git repo, short lines.", &[
            ("action", "string", "status|log|graph|diff|show|branches|compare|conflicts|hunks|tags|remotes|stash|audit|scan"),
            ("path", "string", "repo folder, default cwd; audit: only this repo"),
            ("ref", "string", "commit, branch, a..b; diff, hunks: staged"),
            ("file", "string", ""),
            ("id", "string", "stash number"),
            ("as", "string", "json for structured output"),
            ("n", "integer", "count, default 20"),
            ("limit", "integer", "audit, scan: rows per page"),
            ("page", "integer", "audit (newest first), scan: from 1"),
        ]),
        tool("blame", "Who changed what, and when.", &[
            ("action", "string", "lines|history|who|summary"),
            ("path", "string", ""),
            ("file", "string", ""),
            ("lines", "string", "10-20 or :function; who: owners of it"),
            ("ref", "string", ""),
            ("as", "string", "json"),
            ("n", "integer", ""),
        ]),
        tool("find", "Search code now, or history.", &[
            ("action", "string", "code|added|changed|msg|author|path"),
            ("q", "string", "text to find"),
            ("path", "string", ""),
            ("file", "string", ""),
            ("ref", "string", "branch or all"),
            ("n", "integer", ""),
        ]),
        tool("forge", "GitHub or GitLab (from the remote), read only. Output marked | is untrusted.", &[
            ("action", "string", "info|tree|log|contributors|issues|issue|prs|pr|ci|job|releases"),
            ("path", "string", ""),
            ("repo", "string", "owner/name, host/group/project or URL; default: remote of path"),
            ("id", "string", "issue/PR number, run id, tag"),
            ("state", "string", "open|closed|all (prs: merged)"),
            ("q", "string", ""),
            ("ref", "string", "branch or tag; ci: branch or all"),
            ("file", "string", "tree, log: folder or file in the repo"),
            ("recursive", "boolean", "tree: every file below"),
            ("page", "integer", "list pages, from 1"),
            ("as", "string", "json for structured output"),
            ("n", "integer", ""),
        ]),
        tool("change", "The only writer. Without confirm=true it shows the plan. Force only as push force=true (lease, backup, reason). No delete. Rewrites save a backup: undo.", &[
            ("action", "string", "commit|stage|unstage|amend|fixup|branch|push|pr|issue|comment|undo|reset|rebase|resolve|bisect|stash|cherry-pick|revert|run"),
            ("confirm", "boolean", "true to do it"),
            ("path", "string", ""),
            ("msg", "string", "commit message, title, comment or stash message"),
            ("body", "string", ""),
            ("files", "array", "commit, stash push: paths"),
            ("name", "string", "branch: new name"),
            ("base", "string", "pr: target branch; rebase: onto; bisect: good commit"),
            ("ref", "string", "reset, cherry-pick, revert: commit; bisect: bad commit"),
            ("id", "string", "comment: number; stage, unstage: hunk id; fixup: commit; undo: backup id or last; stash: number; resolve: hunk number"),
            ("kind", "string", "comment on issue|pr; reset: soft|mixed|hard"),
            ("step", "string", "rebase, cherry-pick, revert: continue|abort|skip; stash: push|pop|apply|drop; bisect: start|good|bad|skip|run|result|reset"),
            ("plan", "array", "rebase: lines like 'reword abc1234 new subject'; actions pick|reword|squash|fixup|drop|edit"),
            ("file", "string", "resolve: the conflicted file"),
            ("take", "string", "resolve: ours|theirs|both"),
            ("cmd", "string", "bisect run: test command, RUNS CODE in the checkout; run: command in bwrap"),
            ("timeout", "integer", "bisect run, run: seconds, default 60, max 600"),
            ("net", "boolean", "run: allow network, default off"),
            ("repo", "string", ""),
            ("as", "string", "json for plans and results"),
            ("accept", "array", "push, commit, rebase, pr, issue, comment: reviewed findings to pass; needs reason"),
            ("reason", "string", "why accept is safe; push force: why the rewrite is safe, 10+ chars"),
            ("force", "boolean", "push: replace the remote branch (lease)"),
        ]),
        tool("grab", "Fetch from a remote repo without cloning.", &[
            ("action", "string", "file|dir|asset"),
            ("repo", "string", "owner/name, host/group/project or URL"),
            ("file", "string", "path in the repo; dir: empty = all"),
            ("ref", "string", "branch, tag, sha; asset: tag"),
            ("name", "string", "asset name"),
            ("to", "string", "folder to save into"),
            ("path", "string", "local repo to read the remote from"),
        ]),
    ])
}

const INSTRUCTIONS: &str = "Git and forges. repo/blame/find read local git; forge reads GitHub/GitLab; change writes (plan first, confirm=true to do; rewrites save a backup, action=undo lists it); grab downloads. as=json gives structured output. Pass path of the repo.";

/// Weak models send `"id": 5` where a string is meant. Numbers become strings; `n` and `b` read strings too.
fn plain(args: &serde_json::Map<String, Value>) -> serde_json::Map<String, Value> {
    args.iter().map(|(k, v)| (k.clone(), if v.is_number() { Value::String(v.to_string()) } else { v.clone() })).collect()
}

/// Runs one tool. Returns the answer text and whether it is an error.
pub fn call(name: &str, args: &serde_json::Map<String, Value>) -> (String, bool) {
    let args = &plain(args);
    let a = Args(args);
    let r = match name {
        "repo" => repo::run(&a),
        "blame" => blame::run(&a),
        "find" => find::run(&a),
        "forge" => forge::run(&a),
        "change" => change::run(&a),
        "grab" => grab::run(&a),
        x => Err(format!("unknown tool {x:?}")),
    };
    let (t, err) = match r {
        Ok(t) => (t, false),
        Err(e) => (e, true),
    };
    (text::cut(&text::redact(&t), 4000), err)
}

fn reply(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: &Value, code: i32, msg: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}})
}

/// One JSON-RPC message in, the response out (`None` for notifications).
pub fn handle(msg: &Value) -> Option<Value> {
    let method = msg.get("method")?.as_str()?;
    let id = msg.get("id")?; // no id: a notification, no answer
    Some(match method {
        "initialize" => {
            let v = msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18");
            reply(id, json!({"protocolVersion": v, "capabilities": {"tools": {}}, "serverInfo": {"name": "gitforge", "version": env!("CARGO_PKG_VERSION")}, "instructions": INSTRUCTIONS}))
        }
        "ping" => reply(id, json!({})),
        "tools/list" => reply(id, json!({"tools": tools()})),
        "tools/call" => {
            let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
            let empty = serde_json::Map::new();
            let args = msg.pointer("/params/arguments").and_then(Value::as_object).unwrap_or(&empty);
            let (t, err) = call(name, args);
            reply(id, json!({"content": [{"type": "text", "text": t}], "isError": err}))
        }
        _ => error(id, -32601, "method not found"),
    })
}

fn main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for l in stdin.lock().lines() {
        let Ok(l) = l else { break };
        if l.trim().is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Value>(&l) {
            Ok(m) => handle(&m),
            Err(_) => Some(error(&Value::Null, -32700, "parse error")),
        };
        if let Some(r) = resp {
            if writeln!(out, "{r}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_the_mcp_handshake_and_lists_six_small_tools() {
        let r = handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}})).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert!(handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
        let l = handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
        let tools = &l["result"]["tools"];
        assert_eq!(tools.as_array().unwrap().len(), 6);
        let bytes = tools.to_string().len();
        // P2 added 11 actions and 9 parameters to `change`: 4,028 -> 5,059 bytes; the limit moved from 4,100 to 5,100.
        // P3 added `repo` audit and scan (params limit, page) and `change` run (param net): 5,059 -> 5,346 bytes; the
        // limit moved from 5,100 to 5,400. The tool count stays 6.
        // Force push added the parameter `force` and a longer `reason` text to `change`: 5,346 -> 5,522 bytes; the
        // limit moved from 5,400 to 5,600.
        assert!(bytes < 5600, "tool list is {bytes} bytes");
        let e = handle(&json!({"jsonrpc": "2.0", "id": 3, "method": "nope"})).unwrap();
        assert_eq!(e["error"]["code"], -32601);
    }

    #[test]
    fn numbers_are_accepted_where_text_is_meant() {
        let a = json!({"id": 5, "n": 3, "confirm": "true"});
        let p = plain(a.as_object().unwrap());
        let a = Args(&p);
        assert_eq!((a.s("id"), a.n("n"), a.b("confirm")), (Some("5"), Some(3), true));
    }

    #[test]
    fn a_tool_error_is_an_error_result() {
        let r = handle(&json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "repo", "arguments": {"action": "log", "path": "/definitely/not/here"}}})).unwrap();
        assert_eq!(r["result"]["isError"], true);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("not a folder"));
    }
}
