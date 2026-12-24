//! mem0 for MXP: long-term memory for the model, with the semantics of mem0 (add, search, get, get_all,
//! update, delete, delete_all, history) and no LLM and no cloud inside. The model extracts the facts;
//! this stores them, drops exact duplicates, merges near duplicates and shows the neighbours of a new fact
//! so the model can fix one that is now wrong. Everything is local: one SQLite file with FTS5.

mod store;

use std::sync::Arc;

use rmcp::{ServerHandler, ServiceExt, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router, transport::stdio};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use store::{Added, Event, Scope, Store};

/// Who the memories belong to; at least one is needed, as in mem0.
#[derive(Deserialize, JsonSchema, Default)]
struct Who {
    user_id: Option<String>,
    agent_id: Option<String>,
    run_id: Option<String>,
}

impl Who {
    fn scope(&self) -> Result<Scope, String> {
        let s = Scope { user_id: self.user_id.clone(), agent_id: self.agent_id.clone(), run_id: self.run_id.clone() };
        if s.is_empty() { Err("give at least one of user_id, agent_id, run_id".into()) } else { Ok(s) }
    }
}

#[derive(Deserialize, JsonSchema)]
struct AddArgs {
    /// The facts to remember, extracted by you from the conversation: short, one fact each, in the third person
    /// ("Likes black coffee"). A string, or an object `{text, replaces, trigger, name, description, evidence, metadata}`: `replaces` is the id of a memory this one corrects, `trigger` the words you will search it by, `name` and `description` make a note.
    facts: Vec<Value>,
    #[serde(flatten)]
    who: Who,
    /// Attached to every fact (merged into the metadata of an updated memory).
    metadata: Option<Map<String, Value>>,
    /// How these are kept: `fact` (default: near duplicates merge, the newest wins), `experience` (what happened:
    /// never merged, the same text again only raises `seen`) or `note` (keyed by `name`: the same name replaces the body).
    kind: Option<String>,
    /// Overlap (0..1) from which a new fact counts as the same memory and updates it (default 0.75).
    dedupe: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
struct SearchArgs {
    query: String,
    #[serde(flatten)]
    who: Who,
    /// Only memories whose metadata has these keys equal.
    filters: Option<Map<String, Value>>,
    /// How many (default 20).
    top_k: Option<usize>,
    /// Lowest score 0..1 (default 0.1).
    threshold: Option<f64>,
    /// Only this kind: fact, experience or note.
    kind: Option<String>,
    /// One short line per hit (id, name, description, first 140 characters) instead of the whole memory.
    brief: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct GetAllArgs {
    #[serde(flatten)]
    who: Who,
    filters: Option<Map<String, Value>>,
    /// How many (default 20).
    top_k: Option<usize>,
    /// Only this kind: fact, experience or note.
    kind: Option<String>,
    /// One short line per memory instead of the whole text: the cheap index to read at the start of a session.
    brief: Option<bool>,
    /// `new` (default, newest first) or `seen` (most repeated experiences first: candidates for a lesson).
    order: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct IdArgs {
    memory_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct UpdateArgs {
    memory_id: String,
    /// New text of the memory.
    text: Option<String>,
    /// Merged into the metadata.
    metadata: Option<Map<String, Value>>,
}

#[derive(Deserialize, JsonSchema)]
struct DeleteAllArgs {
    #[serde(flatten)]
    who: Who,
}

struct Mem0 {
    db: Arc<Store>,
}

fn text(v: Value) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(serde_json::to_string_pretty(&v).unwrap_or_default())])
}
fn fail(s: impl ToString) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(s.to_string())])
}

fn added(a: Added) -> Value {
    let (ev, old) = match &a.event {
        Event::Add => ("ADD", None),
        Event::Update { old } => ("UPDATE", Some(old.clone())),
        Event::Seen { .. } => ("SEEN", None),
        Event::None => ("NONE", None),
    };
    let mut o = json!({"id": a.mem.id, "event": ev, "memory": a.mem.text});
    if let Event::Seen { n } = &a.event {
        o["seen"] = json!(n);
    }
    if let Some(old) = old {
        o["previous_memory"] = json!(old);
    }
    if !a.similar.is_empty() {
        o["similar"] = Value::Array(a.similar.iter().map(|m| json!({"id": m.id, "memory": m.text, "score": (m.score * 100.0).round() / 100.0})).collect());
    }
    o
}

#[tool_router]
impl Mem0 {
    #[tool(description = "Remember facts about a user, agent or run (long-term memory, like mem0). Extract the facts yourself: short, one idea each, third person. The same fact again is NONE, a near duplicate updates the old memory (UPDATE, with `previous_memory`), anything else is ADD. `similar` lists memories alike but not the same: if one of them is now wrong, fix it with update (or give `replaces` in the fact object) or delete it. Needs user_id, agent_id or run_id. `kind`: fact (default), experience (what happened and what came of it: never merged, the same text again counts `seen`; give `trigger` = the words you will search it by, and `evidence`) or note (keyed by `name`, with a `description`: replaces the body of the note of that name).")]
    async fn add(&self, Parameters(a): Parameters<AddArgs>) -> CallToolResult {
        let sc = match a.who.scope() {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        let mut meta = a.metadata.unwrap_or_default();
        if let Some(k) = a.kind {
            meta.insert("kind".into(), json!(k));
        }
        let dup = a.dedupe.unwrap_or(0.75).clamp(0.3, 1.0);
        let mut res = Vec::new();
        for f in a.facts {
            let (t, rep, m) = match &f {
                Value::String(s) => (s.clone(), None, meta.clone()),
                Value::Object(o) => {
                    let mut m = meta.clone();
                    if let Some(Value::Object(x)) = o.get("metadata") {
                        m.extend(x.clone());
                    }
                    for k in ["trigger", "name", "description", "evidence"] {
                        if let Some(v) = o.get(k) {
                            m.insert(k.into(), v.clone());
                        }
                    }
                    (o.get("text").and_then(Value::as_str).unwrap_or("").to_string(), o.get("replaces").and_then(Value::as_str).map(String::from), m)
                }
                _ => return fail("a fact is a string or {text, replaces, metadata, trigger, name, description, evidence}"),
            };
            match self.db.add(&t, &sc, &m, rep.as_deref(), dup, sc.agent_id.as_deref()) {
                Ok(x) => res.push(added(x)),
                Err(e) => res.push(json!({"event": "ERROR", "memory": t, "error": e.to_string()})),
            }
        }
        text(json!({"results": res}))
    }

    #[tool(description = "Find memories for a question or topic: BM25 over the words, scored 0..1 by how much of the query they cover. Needs user_id, agent_id or run_id. Search before answering anything that may depend on what is known about the user. `kind` limits to fact, experience or note; `brief` returns one short line per hit.")]
    async fn search(&self, Parameters(a): Parameters<SearchArgs>) -> CallToolResult {
        let sc = match a.who.scope() {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        let mut f = a.filters.unwrap_or_default();
        if let Some(k) = a.kind {
            f.insert("kind".into(), json!(k));
        }
        let brief = a.brief.unwrap_or(false);
        match self.db.search(&a.query, &sc, &f, a.top_k.unwrap_or(20), a.threshold.unwrap_or(0.1)) {
            Ok(v) => text(json!({"results": v.iter().map(|m| if brief { m.brief() } else { m.json() }).collect::<Vec<_>>()})),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "All memories of a user, agent or run, newest first (no query); `order: seen` puts the most repeated experiences first (candidates for a lesson); `kind` limits; `brief: true` is the cheap index (name, description, first line) to read at the start of a session. Needs user_id, agent_id or run_id.")]
    async fn get_all(&self, Parameters(a): Parameters<GetAllArgs>) -> CallToolResult {
        let sc = match a.who.scope() {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        let mut f = a.filters.unwrap_or_default();
        if let Some(k) = a.kind {
            f.insert("kind".into(), json!(k));
        }
        let brief = a.brief.unwrap_or(false);
        match self.db.get_all(&sc, &f, a.top_k.unwrap_or(20), a.order.as_deref() == Some("seen")) {
            Ok(v) => text(json!({"results": v.iter().map(|m| if brief { m.brief() } else { m.json() }).collect::<Vec<_>>()})),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "One memory by id.")]
    async fn get(&self, Parameters(a): Parameters<IdArgs>) -> CallToolResult {
        match self.db.get(&a.memory_id) {
            Ok(Some(m)) => text(m.json()),
            Ok(None) => fail(format!("no memory {}", a.memory_id)),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Change the text and/or metadata of a memory; the old text stays in its history.")]
    async fn update(&self, Parameters(a): Parameters<UpdateArgs>) -> CallToolResult {
        match self.db.update(&a.memory_id, a.text.as_deref(), a.metadata.as_ref(), None) {
            Ok(m) => text(m.json()),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Forget one memory. Its history stays, marked deleted.")]
    async fn delete(&self, Parameters(a): Parameters<IdArgs>) -> CallToolResult {
        match self.db.delete(&a.memory_id, None) {
            Ok(()) => text(json!({"deleted": a.memory_id})),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Forget every memory of a user, agent or run (needs at least one id; only those given are matched). Irreversible except through history.")]
    async fn delete_all(&self, Parameters(a): Parameters<DeleteAllArgs>) -> CallToolResult {
        let sc = match a.who.scope() {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        match self.db.delete_all(&sc, None) {
            Ok(n) => text(json!({"deleted": n})),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Every change of one memory in order: ADD, UPDATE (old and new text), DELETE. Works for deleted ones too.")]
    async fn history(&self, Parameters(a): Parameters<IdArgs>) -> CallToolResult {
        match self.db.history(&a.memory_id) {
            Ok(v) if v.is_empty() => fail(format!("no history for {}", a.memory_id)),
            Ok(v) => text(json!({"history": v})),
            Err(e) => fail(e),
        }
    }
}

#[tool_handler(
    name = "mem0",
    version = "0.0.1",
    instructions = "Long-term memory: search before you answer about the user, add short facts when you learn one, update or delete what turned out wrong. Record what happened as kind=experience (raw, with a trigger), not as a conclusion; keep a conclusion as a fact or note only when it is certain and does not change."
)]
impl ServerHandler for Mem0 {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let home = || std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let dir = std::env::var_os("MXP_MEM0_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("XDG_DATA_HOME").map(std::path::PathBuf::from).unwrap_or_else(|| home().join(".local/share")).join("mxp")
    });
    std::fs::create_dir_all(&dir)?;
    if std::env::args().nth(1).as_deref() == Some("recall") {
        return recall(&dir);
    }
    Mem0 { db: Arc::new(Store::open(&dir.join("mem0.db"))?) }.serve(stdio()).await?.waiting().await?;
    Ok(())
}

/// `mem0 recall [--user U] [--kind K] [-n N] [QUERY...]`: the hit lines for a hook, one per line, nothing when there
/// is nothing. Without a query it lists the index of that kind (newest first, or the most repeated for experience).
fn recall(dir: &std::path::Path) -> anyhow::Result<()> {
    let (mut user, mut kind, mut n, mut q) = (std::env::var("MXP_MEM0_USER").unwrap_or_else(|_| "me".into()), None, 3usize, Vec::new());
    let mut a = std::env::args().skip(2);
    while let Some(x) = a.next() {
        match x.as_str() {
            "--user" => user = a.next().unwrap_or(user),
            "--kind" => kind = a.next(),
            "-n" => n = a.next().and_then(|v| v.parse().ok()).unwrap_or(n),
            _ => q.push(x),
        }
    }
    let db = Store::open(&dir.join("mem0.db"))?;
    let sc = Scope { user_id: Some(user), ..Default::default() };
    let f: Map<String, Value> = kind.iter().map(|k| ("kind".to_string(), json!(k))).collect();
    let q = q.join(" ");
    let hits = if q.trim().is_empty() { db.get_all(&sc, &f, n, kind.as_deref() == Some("experience"))? } else { db.search(&q, &sc, &f, n, 0.2)? };
    for m in hits {
        let b = m.brief();
        let tag = b["name"].as_str().or(b["trigger"].as_str()).unwrap_or("");
        let seen = b["seen"].as_i64().filter(|s| *s > 1).map(|s| format!(" x{s}")).unwrap_or_default();
        println!("[{}{}] {} {}", b["kind"].as_str().unwrap_or("fact"), seen, tag, b["memory"].as_str().unwrap_or(""));
    }
    Ok(())
}
