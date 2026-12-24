//! The three tools: `sessions`, `find`, `call`. Each is a few requests to the gateway's `/v1/*` REST API, answered in
//! short lines. The gateway answers TOON by default; every request here asks for JSON.

use serde_json::{Value, json};

use crate::{Args, net, text};

const DEFAULT_URL: &str = "http://127.0.0.1:9765";

/// The gateway (or single host adapter) to talk to: `url` argument, `DCC_MCP_GATEWAY_URL`, then the default port.
fn base(a: &Args) -> Result<String, String> {
    let u = a.s("url").map(String::from).or_else(|| std::env::var("DCC_MCP_GATEWAY_URL").ok().filter(|s| !s.trim().is_empty())).unwrap_or_else(|| DEFAULT_URL.into());
    net::check_base(&u)
}

fn call_secs() -> u64 {
    std::env::var("DCC_BRIDGE_TIMEOUT_S").ok().and_then(|s| s.trim().parse().ok()).filter(|n| *n > 0).unwrap_or(120)
}

struct ApiErr {
    status: u16,
    /// The gateway could not be reached at all (as opposed to answering with an error).
    down: bool,
    msg: String,
}

fn api(base: &str, method: &str, path: &str, body: Option<Value>, secs: u64) -> Result<(u16, Value), ApiErr> {
    let url = format!("{base}{path}");
    let json = body.map(|b| b.to_string());
    let r = net::send(method, &url, json.as_deref(), secs).map_err(|e| ApiErr { down: true, status: 0, msg: text::line(&e, 160) })?;
    let t = r.text();
    let v: Value = match serde_json::from_str(&t) {
        Ok(v) => v,
        Err(_) => {
            return Err(ApiErr { down: false, status: r.status, msg: format!("answer from {path} is not JSON (status {}): {}. Is {base} a dcc-mcp gateway?", r.status, text::line(&t, 100)) });
        }
    };
    if r.status >= 400 {
        return Err(ApiErr { down: false, status: r.status, msg: describe_error(r.status, &v) });
    }
    Ok((r.status, v))
}

fn describe_error(status: u16, v: &Value) -> String {
    let kind = v["kind"].as_str().unwrap_or("");
    let msg = v["message"].as_str().or_else(|| v["error"].as_str()).unwrap_or("");
    if kind.is_empty() && msg.is_empty() {
        return format!("http {status}: {}", text::line(&v.to_string(), 160));
    }
    let mut o = format!("{}: {}", if kind.is_empty() { format!("http {status}") } else { kind.to_string() }, text::line(msg, 240));
    if let Some(h) = v["hint"].as_str().filter(|h| !h.is_empty()) {
        o.push_str(&format!("\nhint: {}", text::line(h, 200)));
    }
    if let Some(c) = v["candidates"].as_array().filter(|c| !c.is_empty()) {
        let c: Vec<&str> = c.iter().filter_map(Value::as_str).take(6).collect();
        o.push_str(&format!("\ncandidates: {}", c.join(", ")));
    }
    if let Some(r) = v.pointer("/policy/reason").and_then(Value::as_str) {
        o.push_str(&format!("\npolicy: {}", text::line(r, 200)));
    }
    if kind == "skill-not-loaded" {
        if let Some(skill) = msg.split('\'').nth(1) {
            o.push_str(&format!("\nnext: call action=load skill={skill} dcc=<dcc>"));
        }
    }
    if status == 401 || kind == "unauthorized" {
        o.push_str("\nhint: the gateway wants a token: set DCC_MCP_API_KEY (environment, or ~/.secrets with mode 600)");
    }
    o
}

// ---- sessions ----

struct Host {
    id: String,
    dcc: String,
    version: String,
    scene: String,
    status: String,
    tools: Option<u64>,
    pid: Option<u64>,
    kind: String,
    url: String,
}

fn str_at(v: &Value, ptrs: &[&str]) -> String {
    ptrs.iter().find_map(|p| v.pointer(p).and_then(Value::as_str).filter(|s| !s.is_empty())).unwrap_or("").to_string()
}

fn gateway_hosts(v: &Value) -> Vec<Host> {
    let rows = v.get("instances").and_then(Value::as_array).or_else(|| v.as_array());
    rows.map(|rows| {
        rows.iter()
            .filter(|r| r["dcc_type"].as_str().is_some_and(|d| d != "__gateway__"))
            .map(|r| {
                let mut status = str_at(r, &["/transport/status", "/status"]);
                if r["dispatch_ready"] == json!(false) {
                    status = format!("{} (dispatch not ready)", if status.is_empty() { "?" } else { &status });
                }
                Host {
                    id: str_at(r, &["/instance_id"]),
                    dcc: str_at(r, &["/dcc_type"]),
                    version: str_at(r, &["/version"]),
                    scene: str_at(r, &["/scene"]),
                    status,
                    tools: r.pointer("/capabilities/tool_count").and_then(Value::as_u64),
                    pid: r.pointer("/lifecycle/pid").and_then(Value::as_u64).or_else(|| r["pid"].as_u64()),
                    kind: str_at(r, &["/lifecycle/instance_type"]),
                    url: str_at(r, &["/mcp_url"]),
                }
            })
            .collect()
    })
    .unwrap_or_default()
}

fn registry_file() -> Option<std::path::PathBuf> {
    let dir = match std::env::var_os("DCC_MCP_REGISTRY_DIR") {
        Some(d) if !d.is_empty() => std::path::PathBuf::from(d),
        _ => std::path::PathBuf::from(std::env::var_os("HOME")?).join(".dcc-mcp/registry-live"),
    };
    Some(dir.join("services.json"))
}

/// Hosts from the file registry of dcc-mcp (a JSON array of rows). A row whose process is gone is skipped.
fn registry_hosts() -> Option<Vec<Host>> {
    let t = std::fs::read_to_string(registry_file()?).ok()?;
    let v: Value = serde_json::from_str(&t).ok()?;
    let rows = v.as_array()?;
    Some(
        rows.iter()
            .filter(|r| r["dcc_type"].as_str().is_some_and(|d| d != "__gateway__"))
            .filter(|r| r["host_pid"].as_u64().or_else(|| r["pid"].as_u64()).is_none_or(|p| std::path::Path::new(&format!("/proc/{p}")).exists()))
            .map(|r| Host {
                id: str_at(r, &["/instance_id"]),
                dcc: str_at(r, &["/dcc_type"]),
                version: str_at(r, &["/version"]),
                scene: str_at(r, &["/scene"]),
                status: "registered".into(),
                tools: None,
                pid: r["pid"].as_u64(),
                kind: String::new(),
                url: match (r["host"].as_str(), r["port"].as_u64()) {
                    (Some(h), Some(p)) => format!("http://{h}:{p}/mcp"),
                    _ => String::new(),
                },
            })
            .collect(),
    )
}

fn hosts(base: &str) -> Result<(Vec<Host>, Option<String>), String> {
    match api(base, "GET", "/v1/instances", None, 5) {
        Ok((_, v)) => Ok((gateway_hosts(&v), None)),
        Err(e) if e.down => match registry_hosts() {
            Some(h) => Ok((h, Some(format!("gateway not reachable at {base} ({}); read from the registry file", e.msg)))),
            None => Err(format!("gateway not reachable at {base}: {}. No registry file either. Start a DCC host with its dcc-mcp adapter, or set DCC_MCP_GATEWAY_URL.", e.msg)),
        },
        // A single host adapter has no /v1/instances; its /v1/context describes itself.
        Err(e) if e.status == 404 || e.status == 405 => match api(base, "GET", "/v1/context", None, 5) {
            Ok((_, v)) if v["dcc"].is_string() => Ok((vec![context_host(&v, base)], Some(format!("{base} is one host adapter, not a gateway")))),
            _ => Err(format!("{} (is {base} a dcc-mcp gateway or host adapter?)", e.msg)),
        },
        Err(e) => Err(e.msg),
    }
}

fn context_host(v: &Value, base: &str) -> Host {
    Host {
        id: "this-host".into(),
        dcc: str_at(v, &["/dcc"]),
        version: str_at(v, &["/version"]),
        scene: str_at(v, &["/scene"]),
        status: "ready".into(),
        tools: v["action_count"].as_u64(),
        pid: None,
        kind: String::new(),
        url: base.to_string(),
    }
}

pub fn sessions(a: &Args) -> Result<String, String> {
    let base = base(a)?;
    let (mut hs, note) = hosts(&base)?;
    if let Some(d) = a.s("dcc") {
        hs.retain(|h| h.dcc.eq_ignore_ascii_case(d));
    }
    hs.sort_by(|x, y| (&x.dcc, &x.id).cmp(&(&y.dcc, &y.id)));
    let mut o = String::new();
    if let Some(n) = note {
        o.push_str(&n);
        o.push('\n');
    }
    if hs.is_empty() {
        o.push_str("no live DCC host. Start one with its dcc-mcp adapter enabled.");
        return Ok(o);
    }
    o.push_str(&format!("{} live host{}\n", hs.len(), if hs.len() == 1 { "" } else { "s" }));
    for h in &hs {
        o.push_str(&format!("{}  {} {} {}", h.id, h.dcc, h.version, h.status));
        if let Some(n) = h.tools {
            o.push_str(&format!(" tools={n}"));
        }
        if let Some(p) = h.pid {
            o.push_str(&format!(" pid={p}"));
        }
        if !h.kind.is_empty() {
            o.push_str(&format!(" {}", h.kind));
        }
        if !h.scene.is_empty() {
            o.push_str(&format!(" scene={}", text::cut_chars(&h.scene, 80)));
        }
        if !h.url.is_empty() && note_is_registry(&h.status) {
            o.push_str(&format!(" {}", h.url));
        }
        o.push('\n');
    }
    o.push_str(&format!("next: find q=<job in words> dcc={}", hs[0].dcc));
    Ok(o)
}

fn note_is_registry(status: &str) -> bool {
    status == "registered"
}

// ---- find ----

fn hit_session(h: &Value) -> String {
    str_at(h, &["/next_step/arguments/instance_id", "/next_step/mcp/arguments/instance_id", "/instance_id"])
}

pub fn find(a: &Args) -> Result<String, String> {
    let q = a.s("q").ok_or("q is required: the job in a few words, e.g. render frame")?;
    let base = base(a)?;
    let n = a.n("n").unwrap_or(8).clamp(1, 30);
    let mut body = json!({"query": q, "limit": n, "loaded_only": false, "response_format": "json"});
    if let Some(d) = a.s("dcc") {
        body["dcc_type"] = json!(d);
    }
    let (_, v) = api(&base, "POST", "/v1/search", Some(body), 15).map_err(|e| e.msg)?;
    let hits: Vec<&Value> = v["hits"].as_array().map(|h| h.iter().take(n).collect()).unwrap_or_default();
    if hits.is_empty() {
        return Ok(format!("no tool matches {q:?}. Try other words, drop dcc=, or run sessions to see what is connected."));
    }
    let total = v["total"].as_u64().unwrap_or(hits.len() as u64);
    let mut o = format!("{total} found, showing {}\n", hits.len());
    for h in &hits {
        let slug = h["slug"].as_str().unwrap_or("?");
        let sum = str_at(h, &["/summary", "/description", "/intent"]);
        o.push_str(slug);
        if !sum.is_empty() {
            o.push_str(&format!("  {}", text::line(&sum, 70)));
        }
        if h["loaded"] == json!(false) {
            let sess = hit_session(h);
            let skill = str_at(h, &["/skill", "/skill_name", "/next_step/arguments/skill_name"]);
            o.push_str(&format!("  [unloaded: call action=load skill={} dcc={}", if skill.is_empty() { "?" } else { &skill }, h["dcc"].as_str().unwrap_or("?")));
            if !sess.is_empty() {
                o.push_str(&format!(" session={sess}"));
            }
            o.push(']');
        }
        o.push('\n');
    }
    let first = hits.iter().find(|h| h["loaded"] != json!(false)).or(hits.first()).unwrap();
    o.push_str(&format!("next: call action=describe slug={}", first["slug"].as_str().unwrap_or("?")));
    Ok(o)
}

// ---- call ----

pub fn call(a: &Args) -> Result<String, String> {
    match a.s("action") {
        Some("describe") => describe(a),
        Some("run") => run(a),
        Some("load") => load(a, true),
        Some("unload") => load(a, false),
        _ => Err("action: describe|run|load|unload".into()),
    }
}

fn slug<'a>(a: &'a Args<'_>) -> Result<&'a str, String> {
    a.s("slug").ok_or_else(|| "slug is required: copy it from find (dcc.id.skill__tool)".to_string())
}

fn type_of(p: &Value) -> String {
    if let Some(e) = p["enum"].as_array().filter(|e| !e.is_empty()) {
        let v: Vec<String> = e.iter().take(8).map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect();
        return v.join("|");
    }
    match &p["type"] {
        Value::String(s) => s.clone(),
        Value::Array(t) => t.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("|"),
        _ => "any".into(),
    }
}

fn flag(tool: &Value, camel: &str, snake: &str, plain: &str) -> bool {
    tool.pointer(&format!("/annotations/{camel}")).and_then(Value::as_bool).or_else(|| tool.pointer(&format!("/annotations/{snake}")).and_then(Value::as_bool)).or_else(|| tool[plain].as_bool()).unwrap_or(false)
}

fn tool_of(v: &Value) -> &Value {
    if v["tool"].is_object() { &v["tool"] } else { v }
}

fn describe(a: &Args) -> Result<String, String> {
    let slug = slug(a)?;
    let base = base(a)?;
    let (_, v) = api(&base, "POST", "/v1/describe", Some(json!({"tool_slug": slug, "include_schema": true, "response_format": "json"})), 15).map_err(|e| e.msg)?;
    let tool = tool_of(&v);
    let schema = if tool["input_schema"].is_object() { &tool["input_schema"] } else { &tool["inputSchema"] };
    let required: Vec<&str> = schema["required"].as_array().map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let props = schema["properties"].as_object();
    let mut sig = Vec::new();
    let mut notes = String::new();
    let mut ex = serde_json::Map::new();
    if let Some(props) = props {
        for (i, (k, p)) in props.iter().enumerate() {
            let req = required.contains(&k.as_str());
            if i < 24 {
                sig.push(format!("{k}: {}{}", type_of(p), if req { "!" } else { "" }));
                if let Some(d) = p["description"].as_str().filter(|d| !d.is_empty() && i < 12) {
                    notes.push_str(&format!("  {k} - {}\n", text::line(d, 80)));
                }
            }
            if req {
                ex.insert(k.clone(), json!("..."));
            }
        }
        if props.len() > 24 {
            sig.push(format!("(+{} more)", props.len() - 24));
        }
    }
    let mut flags = Vec::new();
    for (c, s, p, name) in [("readOnlyHint", "read_only_hint", "read_only", "read-only"), ("destructiveHint", "destructive_hint", "destructive", "destructive"), ("idempotentHint", "idempotent_hint", "idempotent", "idempotent")] {
        if flag(tool, c, s, p) {
            flags.push(name);
        }
    }
    let mut o = format!("{slug}({})", sig.join(", "));
    let d = tool["description"].as_str().unwrap_or("");
    if !d.is_empty() {
        o.push_str(&format!(" - {}", text::line(d, 160)));
    }
    o.push('\n');
    o.push_str(&notes);
    if !flags.is_empty() {
        o.push_str(&format!("flags: {}\n", flags.join(", ")));
    }
    o.push_str(&format!("next: call action=run slug={slug} args={}", Value::Object(ex)));
    Ok(o)
}

/// Why a call should be planned before it is made, if it should. Read-only tools never need it.
fn needs_plan(tool: &Value, slug: &str) -> Option<&'static str> {
    if flag(tool, "readOnlyHint", "read_only_hint", "read_only") {
        return None;
    }
    if flag(tool, "destructiveHint", "destructive_hint", "destructive") {
        return Some("destructive");
    }
    // The host's own risk class: Blender's execute_python is declared destructive:false but risk host_script_execution.
    let risk = tool.pointer("/metadata/dcc/risk").and_then(Value::as_str).unwrap_or("").to_lowercase();
    if ["destructive", "escape", "script", "external", "delete"].iter().any(|w| risk.contains(w)) {
        return Some("risk class says it runs code or destroys data");
    }
    let name = slug.rsplit('.').next().unwrap_or(slug);
    let name = name.rsplit("__").next().unwrap_or(name).to_lowercase();
    ["execute", "eval", "exec_", "shell", "python", "script"].iter().any(|w| name.contains(w)).then_some("runs code in the host")
}

fn run(a: &Args) -> Result<String, String> {
    let slug = slug(a)?;
    let args = a.obj("args")?.unwrap_or_default();
    let base = base(a)?;
    if !a.b("confirm") {
        let (_, v) = api(&base, "POST", "/v1/describe", Some(json!({"tool_slug": slug, "include_schema": false, "response_format": "json"})), 15).map_err(|e| e.msg)?;
        if let Some(why) = needs_plan(tool_of(&v), slug) {
            return Ok(format!("DRY RUN, nothing was run.\n{slug} with args {}\nwhy: {why}\nTo do it, call again with confirm=true.", text::cut_chars(&Value::Object(args).to_string(), 300)));
        }
    }
    let (status, v) = api(&base, "POST", "/v1/call", Some(json!({"tool_slug": slug, "arguments": args, "response_format": "json"})), call_secs()).map_err(|e| e.msg)?;
    let out = &v["output"];
    if status == 202 {
        let id = out["job_id"].as_str().unwrap_or("?");
        return Ok(format!("job {id} started ({}); the call has not finished", out["status"].as_str().unwrap_or("pending")));
    }
    Ok(match out {
        Value::Null => "ok".into(),
        Value::String(s) => s.clone(),
        o => o.to_string(),
    })
}

/// Full instance id for a session given as the id, a prefix of it, or the short id.
fn resolve_session(base: &str, s: &str, dcc: Option<&str>) -> Result<String, String> {
    if s.len() >= 36 {
        return Ok(s.to_string());
    }
    let (hs, _) = hosts(base)?;
    let m: Vec<&Host> = hs.iter().filter(|h| h.id.starts_with(s) && dcc.is_none_or(|d| h.dcc.eq_ignore_ascii_case(d))).collect();
    match m.as_slice() {
        [h] => Ok(h.id.clone()),
        [] => Err(format!("no session starts with {s:?}; run sessions")),
        _ => Err(format!("{s:?} matches {} sessions; give more of the id", m.len())),
    }
}

fn load(a: &Args, load: bool) -> Result<String, String> {
    let skill = a.s("skill").ok_or("skill is required: the skill name from find, e.g. blender-render")?;
    let base = base(a)?;
    let mut body = json!({"skill_name": skill, "response_format": "json"});
    if let Some(d) = a.s("dcc") {
        body["dcc_type"] = json!(d);
    }
    if let Some(s) = a.s("session") {
        body["instance_id"] = json!(resolve_session(&base, s, a.s("dcc"))?);
    }
    let path = if load { "/v1/load_skill" } else { "/v1/unload_skill" };
    let (_, v) = api(&base, "POST", path, Some(body), 60).map_err(|e| e.msg)?;
    if !load {
        return Ok(format!("unloaded {skill}"));
    }
    let tools: Vec<String> = v["tools"].as_array().map(|t| t.iter().filter_map(|x| x.as_str().or_else(|| x["name"].as_str()).map(String::from)).take(30).collect()).unwrap_or_default();
    Ok(if tools.is_empty() { format!("loaded {skill}") } else { format!("loaded {skill}: {} tools: {}\nnext: find q=<job> to get their slugs", tools.len(), tools.join(", ")) })
}
