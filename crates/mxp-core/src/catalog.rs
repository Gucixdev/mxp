//! Tool catalog: names and one-liners of every child's tools, kept on disk so `search` never starts a child.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MConfig, Matcher};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::{BUILTIN, ServerCfg, fnv};

#[derive(Clone, Serialize, Deserialize)]
pub struct ToolEntry {
    pub name: String,
    pub about: String,
    /// The full tool object as the child sent it (inputSchema, description...). None for manifest hints.
    pub tool: Option<Value>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct ServerTools {
    /// Changes when the manifest entry or the binary changes; a stale key drops the cached tools.
    pub key: u64,
    pub indexed: bool,
    pub tools: Vec<ToolEntry>,
}

#[derive(Default)]
pub struct Catalog {
    pub servers: HashMap<String, ServerTools>,
    path: PathBuf,
}

pub fn cache_key(cfg: &ServerCfg) -> u64 {
    let mut s = serde_json::to_string(cfg).unwrap_or_default();
    if let Some(p) = resolve(&cfg.command) {
        if let Ok(m) = std::fs::metadata(&p) {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            s.push_str(&format!("|{}|{t}", m.len()));
        }
    }
    // a script server (`uv run --script x.py`): the script is part of the build
    for a in cfg.args.iter().filter(|a| !a.starts_with('-')) {
        let f = match &cfg.cwd {
            Some(c) if !a.starts_with('/') => c.join(a),
            _ => PathBuf::from(a),
        };
        if let Ok(md) = std::fs::metadata(&f) && md.is_file() {
            let t = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
            s.push_str(&format!("|a{}|{t}", md.len()));
        }
    }
    if let Some(m) = &cfg.manifest {
        let m = match &cfg.cwd {
            Some(c) if m.is_relative() => c.join(m),
            _ => m.clone(),
        };
        if let Ok(md) = std::fs::metadata(&m) {
            let t = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
            s.push_str(&format!("|m{}|{t}", md.len()));
        }
    }
    fnv(s.as_bytes())
}

fn resolve(cmd: &str) -> Option<PathBuf> {
    if cmd.contains('/') {
        return Some(PathBuf::from(cmd));
    }
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(cmd)).find(|f| f.is_file()))
}

pub fn about_of(tool: &Value) -> String {
    let d = tool.get("description").and_then(|d| d.as_str()).unwrap_or("");
    let first = d.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let cut: String = first.chars().take(110).collect();
    if first.chars().count() > 110 { format!("{cut}...") } else { cut }
}

/// `name(a: string, b?: number)` from a JSON schema; short enough to guess a call from.
pub fn signature(name: &str, tool: &Value) -> String {
    let schema = tool.get("inputSchema");
    let req: Vec<&str> = schema.and_then(|s| s.get("required")).and_then(|r| r.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
    let mut parts = Vec::new();
    if let Some(props) = schema.and_then(|s| s.get("properties")).and_then(|p| p.as_object()) {
        for (k, v) in props {
            let ty = match v.get("type") {
                Some(Value::String(t)) => t.clone(),
                Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str()).filter(|x| *x != "null").collect::<Vec<_>>().join("|"),
                _ => "any".into(),
            };
            parts.push(format!("{k}{}: {ty}", if req.contains(&k.as_str()) { "" } else { "?" }));
        }
    }
    format!("{name}({})", parts.join(", "))
}

/// Tools a server lists in its manifest file; empty when there is none or it does not parse.
pub fn manifest_tools(cfg: &ServerCfg) -> Vec<Value> {
    let Some(p) = &cfg.manifest else { return Vec::new() };
    let p = match &cfg.cwd {
        Some(c) if p.is_relative() => c.join(p),
        _ => p.clone(),
    };
    let Some(v) = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return Vec::new() };
    let list = match v {
        Value::Array(a) => a,
        Value::Object(mut o) => match o.remove("tools") {
            Some(Value::Array(a)) => a,
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    list.into_iter().filter(|t| t.get("name").and_then(|n| n.as_str()).is_some()).collect()
}

/// The tools of the server `mxp`, which the daemon answers itself (see `Hub::call_builtin`).
pub fn builtin_entries() -> Vec<ToolEntry> {
    let t = json!({
        "name": "agents",
        "description": "Agent ids. register (task, optional client and session) returns a UUID to pass as the `agent` field of mxp calls; list shows the live agents and the gate mode; end (uuid) retires one. An id is a label in the audit, not proof of who you are.",
        "inputSchema": {"type": "object", "properties": {
            "action": {"type": "string", "enum": ["register", "list", "end"]},
            "task": {"type": "string", "description": "register: a few words on what this agent does (required)."},
            "client": {"type": "string", "description": "register: claude, codex, qwen, kimi ... (default: the caller's program)."},
            "session": {"type": "string", "description": "register: the parent session (default: the caller's)."},
            "uuid": {"type": "string", "description": "end: the id to retire."}
        }, "required": ["action"]}
    });
    let rules = json!({
        "name": "rules",
        "description": "The block list, read only: the user's rules (deny, ask, allow) and the calls waiting for approval. Only the user changes it, in the dashboard (tab rules); no tool does.",
        "inputSchema": {"type": "object", "properties": {}}
    });
    vec![ToolEntry { name: "agents".into(), about: about_of(&t), tool: Some(t) }, ToolEntry { name: "rules".into(), about: about_of(&rules), tool: Some(rules) }]
}

/// What a cold server shows: the `tools` hints of the config, then the manifest file (full schemas).
fn hints(c: &ServerCfg) -> Vec<ToolEntry> {
    let mut v: Vec<ToolEntry> = manifest_tools(c).into_iter().map(|t| ToolEntry { name: t["name"].as_str().unwrap_or_default().to_string(), about: about_of(&t), tool: Some(t) }).collect();
    for h in &c.tools {
        if !v.iter().any(|e| e.name == h.name) {
            v.push(ToolEntry { name: h.name.clone(), about: h.about.clone(), tool: None });
        }
    }
    v
}

impl Catalog {
    pub fn load(path: &Path, cfgs: &[ServerCfg]) -> Self {
        let disk: HashMap<String, ServerTools> = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let mut servers = HashMap::new();
        for c in cfgs {
            let key = cache_key(c);
            let st = match disk.get(&c.name) {
                Some(d) if d.key == key => d.clone(),
                _ => ServerTools {
                    key,
                    indexed: false,
                    tools: hints(c),
                },
            };
            servers.insert(c.name.clone(), st);
        }
        servers.insert(BUILTIN.to_string(), ServerTools { key: 0, indexed: true, tools: builtin_entries() });
        Self { servers, path: path.to_path_buf() }
    }

    /// After a config reload: forget servers that are gone, add hints for new or changed ones, keep the rest.
    pub fn sync(&mut self, cfgs: &[ServerCfg]) {
        self.servers.retain(|k, _| k == BUILTIN || cfgs.iter().any(|c| &c.name == k));
        for c in cfgs {
            let key = cache_key(c);
            if self.servers.get(&c.name).is_some_and(|d| d.key == key) {
                continue;
            }
            let tools = hints(c);
            self.servers.insert(c.name.clone(), ServerTools { key, indexed: false, tools });
        }
    }

    pub fn save(&self) {
        if let Some(d) = self.path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        // write then rename, so a crash never leaves half a file
        let tmp = self.path.with_extension("tmp");
        if let Ok(s) = serde_json::to_string(&self.servers) {
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }

    pub fn set_tools(&mut self, cfg: &ServerCfg, tools: Vec<Value>) {
        let entries = tools
            .into_iter()
            .filter_map(|t| {
                let name = t.get("name")?.as_str()?.to_string();
                Some(ToolEntry { about: about_of(&t), name, tool: Some(t) })
            })
            .collect();
        self.servers.insert(cfg.name.clone(), ServerTools { key: cache_key(cfg), indexed: true, tools: entries });
        self.save();
    }

    pub fn invalidate(&mut self, server: &str) {
        if let Some(s) = self.servers.get_mut(server) {
            s.indexed = false;
        }
    }

    pub fn find(&self, server: &str, tool: &str) -> Option<&ToolEntry> {
        self.servers.get(server)?.tools.iter().find(|t| t.name == tool)
    }

    pub fn total(&self) -> usize {
        self.servers.values().map(|s| s.tools.len()).sum()
    }

    /// Fuzzy search over "server.tool about". Returns (server, entry, score), best first.
    pub fn search(&self, query: &str, only: Option<&str>, limit: usize) -> Vec<(String, ToolEntry, u32)> {
        struct H(usize, String);
        impl AsRef<str> for H {
            fn as_ref(&self) -> &str {
                &self.1
            }
        }
        let mut flat: Vec<(&String, &ToolEntry)> = Vec::new();
        for (s, st) in &self.servers {
            if only.is_some_and(|o| o != s) {
                continue;
            }
            for t in &st.tools {
                flat.push((s, t));
            }
        }
        flat.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
        if query.trim().is_empty() {
            return flat.into_iter().take(limit).map(|(s, t)| (s.clone(), t.clone(), 0)).collect();
        }
        let hay: Vec<H> = flat.iter().enumerate().map(|(i, (s, t))| H(i, format!("{s}.{} {}", t.name, t.about))).collect();
        let mut m = Matcher::new(MConfig::DEFAULT);
        let pat = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
        let mut hits = pat.match_list(hay, &mut m);
        hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.0.cmp(&b.0.0)));
        hits.into_iter().take(limit).map(|(h, sc)| (flat[h.0].0.clone(), flat[h.0].1.clone(), sc)).collect()
    }
}

pub fn describe_json(server: &str, e: &ToolEntry) -> Value {
    match &e.tool {
        Some(t) => json!({
            "tool": format!("{server}.{}", e.name),
            "signature": signature(&e.name, t),
            "description": t.get("description"),
            "inputSchema": t.get("inputSchema"),
            "outputSchema": t.get("outputSchema"),
        }),
        None => json!({"tool": format!("{server}.{}", e.name), "description": e.about, "note": "schema not read yet; the server has not been started"}),
    }
}
