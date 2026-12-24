//! The hub: all children, the catalog, the call log, and the operations both front doors share
//! (the MCP tools in `gateway` and the REST API in `rest`).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::activity::{brief_args, brief_err, brief_out, Who};
use crate::catalog::{Catalog, describe_json};
use crate::child::{CallErr, Child, State};
use crate::config::{AgentMode, BUILTIN, Config, Tier, fnv};
use crate::stats::{Row, Stats, now};

/// Where the config came from, so it can be read again when the file changes (hot reload).
#[derive(Default)]
struct Source {
    path: Option<PathBuf>,
    mtime: Option<SystemTime>,
    error: Option<String>,
}

pub struct Hub {
    cfg: RwLock<Arc<Config>>,
    children: RwLock<Vec<Arc<Child>>>,
    source: Mutex<Source>,
    /// What each running child was built from, to tell a changed server from an unchanged one at reload.
    sigs: Mutex<HashMap<String, String>>,
    /// Fingerprint of the server binaries and manifests: (what the running children were built from, last one seen).
    /// A rebuilt binary or a new `tools.json` is acted on once the fingerprint has held for two polls (a linker may still be writing).
    disk: Mutex<(u64, u64)>,
    pub catalog: RwLock<Catalog>,
    pub events: broadcast::Sender<String>,
    pub stats: Stats,
    pub dir: PathBuf,
    pub rest_port: Mutex<Option<u16>>,
    /// Last calls, metadata only (no arguments, no results): what the dashboard shows.
    recent: Mutex<VecDeque<Value>>,
    sessions: Mutex<crate::activity::Sessions>,
    /// Who registered as an agent (see `agents`); the gate reads it at every call.
    pub agents: crate::agents::Registry,
    audit: crate::audit::Audit,
    /// The block list (see `rules`): read at start, written only through the `rules_*` methods below.
    pub rules: crate::rules::Rules,
    /// Calls being served now, so a call a script makes can be judged by the session that started the script.
    inflight: Mutex<Vec<Live>>,
    req_seq: AtomicU64,
    chain: crate::chain::Chain,
    started: Instant,
}

/// A call being served: the server it went to, who made it, and whether that was the person at the dashboard.
struct Live {
    id: u64,
    server: String,
    who: Option<Who>,
    user: bool,
}

/// Keeps a call in `Hub::inflight` while it runs.
pub struct Flight {
    hub: Arc<Hub>,
    id: u64,
}

impl Drop for Flight {
    fn drop(&mut self) {
        self.hub.inflight.lock().unwrap().retain(|f| f.id != self.id);
    }
}

pub struct Hit {
    pub tool: String,
    pub about: String,
    pub state: &'static str,
}

pub struct SearchOut {
    pub hits: Vec<Hit>,
    pub total_tools: usize,
    pub notes: Vec<String>,
}

pub fn split(q: &str) -> Option<(&str, &str)> {
    q.split_once('.').filter(|(s, t)| !s.is_empty() && !t.is_empty())
}

impl Hub {
    pub fn new(cfg: Config, dir: PathBuf) -> Arc<Self> {
        let (events, _) = broadcast::channel(256);
        let mut sigs = HashMap::new();
        let children: Vec<Arc<Child>> = cfg
            .server
            .iter()
            .map(|s| {
                let wrap = Self::wrap_for(&cfg, s);
                sigs.insert(s.name.clone(), sig(s, &wrap));
                Child::new(s.clone(), wrap, events.clone())
            })
            .collect();
        let catalog = Catalog::load(&dir.join("catalog.json"), &cfg.server);
        let stats = Stats::open(&dir.join("calls.db"));
        let audit = crate::audit::Audit::new(&dir);
        let agents = crate::agents::Registry::open(&dir);
        let rules = crate::rules::Rules::open(&dir);
        Arc::new(Self { cfg: RwLock::new(Arc::new(cfg)), children: RwLock::new(children), source: Mutex::new(Source::default()), sigs: Mutex::new(sigs), disk: Mutex::new((0, 0)), catalog: RwLock::new(catalog), events, stats, dir, rest_port: Mutex::new(None), recent: Mutex::new(VecDeque::new()), sessions: Mutex::new(Default::default()), agents, audit, rules, inflight: Mutex::new(Vec::new()), req_seq: AtomicU64::new(1), chain: Default::default(), started: Instant::now() })
    }

    pub fn cfg(&self) -> Arc<Config> {
        self.cfg.read().unwrap().clone()
    }

    pub fn children(&self) -> Vec<Arc<Child>> {
        self.children.read().unwrap().clone()
    }

    pub fn child(&self, name: &str) -> Option<Arc<Child>> {
        self.children.read().unwrap().iter().find(|c| c.cfg.name == name).cloned()
    }

    fn wrap_for(cfg: &Config, s: &crate::config::ServerCfg) -> Vec<String> {
        match s.tier {
            Tier::Trusted => cfg.isolation.trusted.wrap.clone(),
            Tier::Untrusted => cfg.isolation.untrusted.wrap.clone(),
        }
    }

    fn emit(&self, state: &str, detail: &str) {
        let _ = self.events.send(json!({"server": "*", "state": state, "detail": detail, "ts": now()}).to_string());
    }

    /// Remember where the config lives; from now on a change of the file is picked up by `maybe_reload`.
    pub fn watch_config(&self, path: PathBuf) {
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        *self.source.lock().unwrap() = Source { path: Some(path), mtime, error: None };
    }

    /// One `stat`; reloads only when the file's modification time changed.
    pub fn maybe_reload(&self) {
        let (path, last) = {
            let s = self.source.lock().unwrap();
            (s.path.clone(), s.mtime)
        };
        let Some(path) = path else { return };
        let now = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if now != last {
            let _ = self.reload_from(&path, now);
            return;
        }
        let cur = disk_stamp(&self.cfg().server);
        let act = {
            let mut d = self.disk.lock().unwrap();
            if d.0 == 0 {
                *d = (cur, cur);
                false
            } else if cur == d.0 {
                d.1 = cur;
                false
            } else if cur != d.1 {
                d.1 = cur;
                false
            } else {
                true
            }
        };
        if act {
            let _ = self.reload_from(&path, now);
        }
    }

    /// Read the config again now. Servers that did not change keep running; new ones appear cold; removed ones are
    /// stopped; changed ones are stopped and replaced (the next call starts them). A broken file changes nothing.
    pub fn reload(&self) -> Result<Value, String> {
        let path = self.source.lock().unwrap().path.clone().ok_or("the gateway was not started from a config file")?;
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        self.reload_from(&path, mtime)
    }

    fn reload_from(&self, path: &Path, mtime: Option<SystemTime>) -> Result<Value, String> {
        // the mtime is stored first, so a broken file is not parsed again on every poll
        self.source.lock().unwrap().mtime = mtime;
        let new = match Config::load(path) {
            Ok(c) => Arc::new(c),
            Err(e) => {
                let m = e.to_string();
                self.source.lock().unwrap().error = Some(m.clone());
                self.emit("config_error", &m);
                return Err(m);
            }
        };
        let (mut added, mut removed, mut changed) = (Vec::new(), Vec::new(), Vec::new());
        {
            let mut kids = self.children.write().unwrap();
            let mut sigs = self.sigs.lock().unwrap();
            let mut next: Vec<Arc<Child>> = Vec::new();
            for s in &new.server {
                let wrap = Self::wrap_for(&new, s);
                let sg = sig(s, &wrap);
                match kids.iter().find(|c| c.cfg.name == s.name) {
                    Some(c) if sigs.get(&s.name) == Some(&sg) => next.push(c.clone()),
                    Some(c) => {
                        c.stop(State::Cold, "config, binary or manifest changed");
                        changed.push(s.name.clone());
                        next.push(Child::new(s.clone(), wrap, self.events.clone()));
                    }
                    None => {
                        added.push(s.name.clone());
                        next.push(Child::new(s.clone(), wrap, self.events.clone()));
                    }
                }
                sigs.insert(s.name.clone(), sg);
            }
            for c in kids.iter() {
                if !new.server.iter().any(|s| s.name == c.cfg.name) {
                    c.stop(State::Cold, "removed from the config");
                    removed.push(c.cfg.name.clone());
                    sigs.remove(&c.cfg.name);
                }
            }
            *kids = next;
        }
        self.catalog.write().unwrap().sync(&new.server);
        *self.disk.lock().unwrap() = { let d = disk_stamp(&new.server); (d, d) };
        *self.cfg.write().unwrap() = new;
        self.source.lock().unwrap().error = None;
        if !(added.is_empty() && removed.is_empty() && changed.is_empty()) {
            self.emit("config", &format!("reloaded: +{} -{} ~{}", added.join(","), removed.join(","), changed.join(",")));
        }
        Ok(json!({"added": added, "removed": removed, "changed": changed}))
    }

    /// One line on how a server is kept apart from the machine, for the dashboard.
    fn isolation_text(cfg: &Config, s: &crate::config::ServerCfg) -> String {
        let wrap = Self::wrap_for(cfg, s);
        let wrap = if s.wrap.is_empty() { wrap } else { s.wrap.clone() };
        if let Some(w) = wrap.first() {
            let base = std::path::Path::new(w).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
            return format!("wrapped by {base}");
        }
        match s.tier {
            Tier::Trusted => "no isolation: runs with your rights".into(),
            Tier::Untrusted => format!("bwrap sandbox: home hidden, network {}, {} read-only and {} writable paths", if s.net { "ON" } else { "off" }, s.ro.len(), s.rw.len()),
        }
    }

    /// Watchdog (idle stop, heartbeat) and catalog invalidation on `tools/list_changed`.
    pub fn start_background(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(Duration::from_secs(1));
            loop {
                t.tick().await;
                me.maybe_reload();
                let beat = Duration::from_secs(me.cfg().limits.heartbeat_s.max(1));
                let to = Duration::from_secs(me.cfg().limits.heartbeat_timeout_s.max(1));
                for c in me.children() {
                    let c = c.clone();
                    tokio::spawn(async move { c.tick(beat, to).await });
                }
            }
        });
        let me = self.clone();
        let mut rx = self.events.subscribe();
        tokio::spawn(async move {
            while let Ok(m) = rx.recv().await {
                if let Ok(v) = serde_json::from_str::<Value>(&m) {
                    if v["state"] == "tools_changed" {
                        if let Some(s) = v["server"].as_str() {
                            me.catalog.write().unwrap().invalidate(s);
                        }
                    }
                }
            }
        });
        // blobs older than a week are not wanted any more
        let blobs = self.dir.join("blobs");
        std::thread::spawn(move || {
            let Ok(rd) = std::fs::read_dir(&blobs) else { return };
            for e in rd.flatten() {
                let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(7 * 86400));
                if old {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        });
    }

    /// Start the child if needed, read its tool list, store it. Returns the number of tools.
    pub async fn index(self: &Arc<Self>, name: &str) -> Result<usize, CallErr> {
        let c = self.child(name).ok_or_else(|| CallErr::Rpc(format!("no server {name:?}")))?.clone();
        let tools = c.list_tools().await?;
        let n = tools.len();
        self.catalog.write().unwrap().set_tools(&c.cfg, tools);
        Ok(n)
    }

    fn state_of(&self, name: &str) -> &'static str {
        if name == BUILTIN {
            return "builtin";
        }
        self.child(name).map(|c| c.snapshot().state).unwrap_or("?")
    }

    pub async fn search(self: &Arc<Self>, q: &str, only: Option<&str>, limit: usize) -> SearchOut {
        let mut notes = Vec::new();
        // only a server with nothing known at all is started to be indexed; after that it is cached on disk
        let todo: Vec<String> = {
            let cat = self.catalog.read().unwrap();
            cat.servers.iter().filter(|(n, s)| !s.indexed && s.tools.is_empty() && only.is_none_or(|o| o == n.as_str())).map(|(n, _)| n.clone()).collect()
        };
        if !todo.is_empty() {
            let rs = futures_util::future::join_all(todo.iter().map(|n| self.index(n))).await;
            for (n, r) in todo.iter().zip(rs) {
                match r {
                    Ok(k) => notes.push(format!("indexed {n}: {k} tools (first search, cached from now on)")),
                    Err(e) => notes.push(format!("could not index {n}: {e}")),
                }
            }
        }
        let cat = self.catalog.read().unwrap();
        let hits = cat
            .search(q, only, limit.clamp(1, 50))
            .into_iter()
            .map(|(s, t, _)| Hit { state: self.state_of(&s), tool: format!("{s}.{}", t.name), about: t.about })
            .collect();
        SearchOut { hits, total_tools: cat.total(), notes }
    }

    pub async fn describe(self: &Arc<Self>, qualified: &str) -> Result<Value, String> {
        let (s, t) = split(qualified).ok_or("tool must be written server.tool")?;
        if s != BUILTIN && self.child(s).is_none() {
            return Err(format!("no server {s:?}; servers: {}", self.children().iter().map(|c| c.cfg.name.clone()).collect::<Vec<_>>().join(", ")));
        }
        let have = self.catalog.read().unwrap().find(s, t).is_some_and(|e| e.tool.is_some());
        if !have {
            self.index(s).await.map_err(|e| format!("{s}: {e}"))?;
        }
        let cat = self.catalog.read().unwrap();
        match cat.find(s, t) {
            Some(e) => Ok(describe_json(s, e)),
            None => Err(self.unknown_tool(&cat, s, t)),
        }
    }

    fn unknown_tool(&self, cat: &Catalog, s: &str, t: &str) -> String {
        let near: Vec<String> = cat.search(t, Some(s), 3).into_iter().map(|(s, e, _)| format!("{s}.{}", e.name)).collect();
        format!("{s} has no tool {t:?}{}", if near.is_empty() { String::new() } else { format!("; similar: {}", near.join(", ")) })
    }

    /// Forward one call. `Err` is a gateway-level failure; a tool that fails by itself comes back as `Ok` with isError.
    pub async fn call(self: &Arc<Self>, qualified: &str, args: Value, timeout_s: Option<u64>) -> Result<Value, String> {
        self.call_as(None, qualified, args, timeout_s).await
    }

    /// `call`, made by a client session.
    pub async fn call_as(self: &Arc<Self>, who: Option<&Who>, qualified: &str, args: Value, timeout_s: Option<u64>) -> Result<Value, String> {
        self.call_via(None, who, qualified, args, timeout_s).await
    }

    /// `call`, noted under the client session that made it, or under the server `via` that made it for a script.
    /// A call from a server is refused when it would loop or nest too deep (see `chain`).
    ///
    /// This is where the block list is enforced (`rules`), for every door: REST, a gateway, a script's bridge.
    pub async fn call_via(self: &Arc<Self>, via: Option<&str>, who: Option<&Who>, qualified: &str, args: Value, timeout_s: Option<u64>) -> Result<Value, String> {
        self.call_inner(via, who, false, qualified, args, timeout_s).await
    }

    /// `call`, made by the person at the dashboard (the cookie session). The block list is for the model and its
    /// agents; the user is not held to it. The call is still audited, and a script it starts counts as the user's.
    pub async fn call_user(self: &Arc<Self>, who: Option<&Who>, qualified: &str, args: Value, timeout_s: Option<u64>) -> Result<Value, String> {
        self.call_inner(None, who, true, qualified, args, timeout_s).await
    }

    /// Register a call as in progress until the returned guard is dropped.
    pub fn flight(self: &Arc<Self>, server: &str, who: Option<Who>, user: bool) -> Flight {
        let id = self.req_seq.fetch_add(1, Ordering::Relaxed);
        self.inflight.lock().unwrap().push(Live { id, server: server.to_string(), who, user });
        Flight { hub: self.clone(), id }
    }

    /// Whom a call belongs to, for the scopes of the rules. A call that names its caller is that caller's. A script's call
    /// (`via` = the server running the script) carries no caller, so it is taken to belong to whoever has a call to that
    /// server in progress: any of them (the strict reading, when several run at once). `None` = exempt, because every such
    /// call in progress was made by the user.
    fn judged(&self, via: Option<&str>, who: Option<&Who>) -> Option<Vec<Who>> {
        if let Some(w) = who {
            return Some(vec![w.clone()]);
        }
        let Some(v) = via else { return Some(Vec::new()) };
        let live = self.inflight.lock().unwrap();
        let ours: Vec<&Live> = live.iter().filter(|f| f.server == v).collect();
        if !ours.is_empty() && ours.iter().all(|f| f.user) {
            return None;
        }
        Some(ours.iter().filter(|f| !f.user).filter_map(|f| f.who.clone()).collect())
    }

    async fn call_inner(self: &Arc<Self>, via: Option<&str>, who: Option<&Who>, user: bool, qualified: &str, args: Value, timeout_s: Option<u64>) -> Result<Value, String> {
        let (s, t) = split(qualified).ok_or("tool must be written server.tool")?;
        if s == BUILTIN {
            return self.call_builtin(who, via, t, &args);
        }
        let id = self.req_seq.fetch_add(1, Ordering::Relaxed);
        let what = brief_args(&args);
        if !user {
            if let Some(whos) = self.judged(via, who) {
                if let Err(r) = self.rules.check(now(), s, t, &args, &whos) {
                    self.note_call(id, who, via, s, t, &what, 0, false, 0, Some(&r.text), &brief_err(&r.text));
                    return Err(format!("{} [req {id}]", r.text));
                }
            }
        }
        let c = self.child(s).ok_or_else(|| format!("no server {s:?}"))?.clone();
        let _flight = self.flight(s, who.cloned(), user);
        let _edge = match via.map(|v| self.chain.enter(v, s)) {
            Some(Err(e)) => {
                self.note_call(id, who, via, s, t, &what, 0, false, 0, Some(&e), &brief_err(&e));
                return Err(format!("{e} [req {id}]"));
            }
            Some(Ok(edge)) => Some(edge),
            None => None,
        };
        {
            let cat = self.catalog.read().unwrap();
            if cat.servers.get(s).is_some_and(|x| x.indexed) && cat.find(s, t).is_none() {
                let e = self.unknown_tool(&cat, s, t);
                drop(cat);
                self.note_call(id, who, via, s, t, &what, 0, false, 0, Some(&e), &brief_err(&e));
                return Err(format!("{e} [req {id}]"));
            }
        }
        let dur = Duration::from_secs(timeout_s.unwrap_or(c.cfg.call_timeout_s).clamp(1, 3600));
        let nudge = crate::nudge::hint(s, t, &args, now());
        let t0 = Instant::now();
        let r = c.call_tool(t, args, dur).await;
        let ms = t0.elapsed().as_millis() as u64;
        let (ok, bytes, out) = match r {
            Ok(raw) => {
                let bytes = raw.get().len();
                let mut v: Value = serde_json::from_str(raw.get()).map_err(|e| format!("bad reply from {s}: {e}"))?;
                let is_err = v.get("isError").and_then(|b| b.as_bool()).unwrap_or(false);
                self.spill(&mut v, s, t);
                (!is_err, bytes, Ok(v))
            }
            Err(e) => (false, 0, Err(format!("{s}.{t}: {e} [req {id}]"))),
        };
        let shown = match &out {
            Ok(v) => brief_out(v),
            Err(e) => brief_err(e),
        };
        self.note_call(id, who, via, s, t, &what, ms, ok, bytes, out.as_ref().err().map(|e| e.as_str()), &shown);
        self.stats.record(Row { ts: now(), server: s.into(), tool: t.into(), ms, ok, bytes });
        if ok {
            return out.map(|mut v| {
                if let Some(h) = nudge {
                    crate::nudge::attach(&mut v, h);
                }
                v
            });
        }
        let sig =|| self.catalog.read().unwrap().find(s, t).and_then(|e| e.tool.as_ref().map(|x| crate::catalog::signature(&e.name, x)));
        match out {
            Err(e) if bad_params(&e) => Err(with_signature(&e, sig())),
            Ok(mut v) => {
                let first = v.get_mut("content").and_then(|c| c.get_mut(0)).and_then(|c| c.get_mut("text"));
                if let Some(Value::String(text)) = first {
                    if bad_params(text) {
                        *text = with_signature(text, sig());
                    }
                }
                Ok(v)
            }
            other => other,
        }
    }

    /// The tools of the server `mxp`, which the daemon answers itself. Today one: `agents`.
    fn call_builtin(&self, who: Option<&Who>, via: Option<&str>, tool: &str, args: &Value) -> Result<Value, String> {
        let id = self.req_seq.fetch_add(1, Ordering::Relaxed);
        let what = brief_args(args);
        let t0 = Instant::now();
        let r = match tool {
            "agents" => self.agents_tool(who, args),
            // read only on purpose: the arguments are not looked at, so no tool call can change a rule
            "rules" => Ok(self.rules_json()),
            _ => Err(format!("{BUILTIN} has no tool {tool:?}; it has: agents, rules")),
        };
        let ms = t0.elapsed().as_millis() as u64;
        match r {
            Ok(v) => {
                let text = v.to_string();
                self.note_call(id, who, via, BUILTIN, tool, &what, ms, true, text.len(), None, &brief_err(&text));
                Ok(json!({"content": [{"type": "text", "text": text}]}))
            }
            Err(e) => {
                self.note_call(id, who, via, BUILTIN, tool, &what, ms, false, 0, Some(&e), &brief_err(&e));
                Err(format!("{BUILTIN}.{tool}: {e} [req {id}]"))
            }
        }
    }

    /// `mxp.agents`: action register (task, optional client and session; they default to the caller's), list, or end (uuid).
    fn agents_tool(&self, who: Option<&Who>, args: &Value) -> Result<Value, String> {
        let text = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        match args.get("action").and_then(|v| v.as_str()).unwrap_or("") {
            "register" => {
                let pick = |given: String, own: Option<&String>| if given.trim().is_empty() { own.cloned().unwrap_or_default() } else { given };
                let (session, client) = (pick(text("session"), who.map(|w| &w.id)), pick(text("client"), who.map(|w| &w.client)));
                let a = self.agents.register(&session, &client, &text("task"), now())?;
                Ok(json!({"agent": a, "use": "pass the uuid as the `agent` field of every mxp call; end it with mxp.agents action=end when the work is done"}))
            }
            "list" => Ok(self.agents_json()),
            "end" => match self.agents.end(&text("uuid"), now()) {
                Some(a) => Ok(json!({"ended": a})),
                None => Err("no agent is registered under that uuid (it may have expired)".into()),
            },
            "" => Err("action is required: register (with task), list, or end (with uuid)".into()),
            other => Err(format!("unknown action {other:?}; use register, list or end")),
        }
    }

    /// The block list as the dashboard and `mxp.rules` show it.
    pub fn rules_json(&self) -> Value {
        self.rules.json(now())
    }

    /// One change of the block list, noted in the audit as the server `mxp`, tool `rules.NAME`, with who made it
    /// (`by`: the first characters of the dashboard session). Only `rest` calls these, behind the cookie session.
    fn rules_note<T>(&self, by: &str, name: &str, what: String, r: Result<T, String>) -> Result<T, String> {
        let id = self.req_seq.fetch_add(1, Ordering::Relaxed);
        let me = Who { client: "dashboard".into(), ..Default::default() };
        let what: String = format!("by={by} {what}").chars().take(220).collect();
        match &r {
            Ok(_) => self.note_call(id, Some(&me), None, BUILTIN, &format!("rules.{name}"), &what, 0, true, 0, None, "done"),
            Err(e) => self.note_call(id, Some(&me), None, BUILTIN, &format!("rules.{name}"), &what, 0, false, 0, Some(e), &brief_err(e)),
        }
        r
    }

    pub fn rules_add(&self, by: &str, input: crate::rules::RuleIn) -> Result<crate::rules::Rule, String> {
        let what = serde_json::to_string(&input.target).unwrap_or_default();
        let r = self.rules.add(input, now());
        let what = match &r {
            Ok(x) => format!("rule={} effect={:?} scope={:?}:{} target={what}", x.id, x.effect, x.scope.kind, x.scope.value),
            Err(_) => format!("target={what}"),
        };
        self.rules_note(by, "add", what, r)
    }

    pub fn rules_delete(&self, by: &str, id: &str) -> Result<crate::rules::Rule, String> {
        let r = self.rules.delete(id, now());
        self.rules_note(by, "delete", format!("rule={id}"), r)
    }

    pub fn rules_approve(&self, by: &str, pid: &str, mode: &str) -> Result<crate::rules::Rule, String> {
        let r = self.rules.approve(pid, mode, now());
        self.rules_note(by, "approve", format!("pending={pid} mode={mode}"), r)
    }

    pub fn rules_dismiss(&self, by: &str, pid: &str) -> Result<(), String> {
        let r = self.rules.dismiss(pid);
        self.rules_note(by, "dismiss", format!("pending={pid}"), r)
    }

    pub fn rules_reset(&self, by: &str) -> Result<(), String> {
        let r = self.rules.reset(now());
        self.rules_note(by, "reset", "the unreadable file was moved aside".into(), r)
    }

    /// The registry as the tool, REST and status show it: the gate mode and every entry (live and recently ended).
    pub fn agents_json(&self) -> Value {
        let list = self.agents.list(now());
        json!({"mode": self.cfg().gate.agents.as_str(), "live": list.iter().filter(|a| a.ended.is_none()).count(), "agents": list})
    }

    /// The gate, run by a front door before a call that came through a gateway or a script with the token. Off: the id is
    /// not looked at. Log: the call goes on, marked with what the daemon found (live, ended, unknown, missing). Require: a
    /// call without a live registered id is refused, in a message that says how to register, and the refusal is audited.
    /// `mxp.agents` itself is never refused (that is how an id is got). Returns the caller with `agent_state` filled in.
    /// The id is a label the caller states: this keeps a forgetful model honest, it does not stop a hostile one.
    pub fn gate(&self, who: Option<&Who>, qualified: &str) -> Result<Option<Who>, String> {
        let mode = self.cfg().gate.agents;
        if mode == AgentMode::Off {
            return Ok(who.cloned());
        }
        let state = self.agents.check(who.map(|w| w.agent.as_str()).unwrap_or(""), now());
        let marked = who.map(|w| Who { agent_state: state.as_str().to_string(), ..w.clone() });
        let exempt = qualified == format!("{BUILTIN}.agents");
        if mode == AgentMode::Require && state != crate::agents::State::Live && !exempt {
            let head = match state {
                crate::agents::State::Ended => "the agent id was ended",
                crate::agents::State::Unknown => "the agent id is not registered (or expired after 24 h unused)",
                _ => "no agent id was sent",
            };
            let e = format!("refused: {head}, and this daemon requires one ([gate] agents = \"require\"). Register once with mxp.agents action=register task=NAME (it needs no id; REST: POST /v1/agents) and pass the returned uuid as the `agent` field of every call");
            let (s, t) = split(qualified).unwrap_or((qualified, ""));
            let id = self.req_seq.fetch_add(1, Ordering::Relaxed);
            self.note_call(id, marked.as_ref(), None, s, t, "", 0, false, 0, Some(&e), &brief_err(&e));
            return Err(format!("{e} [req {id}]"));
        }
        Ok(marked)
    }

    #[allow(clippy::too_many_arguments)]
    fn note_call(&self, id: u64, who: Option<&Who>, via: Option<&str>, server: &str, tool: &str, what: &str, ms: u64, ok: bool, bytes: usize, error: Option<&str>, out: &str) {
        let ts = now();
        if let Some(w) = who.filter(|w| !w.id.is_empty()) {
            self.sessions.lock().unwrap().note(w, ts, &format!("{server}.{tool}"), what, ok);
        }
        let (sid, client, project) = who.map(|w| (w.id.as_str(), w.client.as_str(), w.project.as_str())).unwrap_or(("", "", ""));
        let (agent, agent_state, pid) = who.map(|w| (w.agent.as_str(), w.agent_state.as_str(), w.pid.as_str())).unwrap_or(("", "", ""));
        let client = match via {
            Some(v) if client.is_empty() => format!("via {v}"),
            Some(v) => format!("{client} via {v}"),
            None => client.to_string(),
        };
        let client = client.as_str();
        let entry = json!({"t": now_ms(), "id": id, "ts": ts, "server": server, "tool": tool, "ms": ms, "ok": ok, "bytes": bytes, "error": error, "session": sid, "pid": pid, "agent": agent, "agent_state": agent_state, "client": client, "project": project, "args": what, "out": out});
        self.audit.add(&entry, ts);
        let mut r = self.recent.lock().unwrap();
        if r.len() >= 300 {
            r.pop_front();
        }
        r.push_back(json!({"id": id, "ts": ts, "server": server, "tool": tool, "ms": ms, "ok": ok, "bytes": bytes, "error": error, "session": sid, "pid": pid, "agent": agent, "agent_state": agent_state, "client": client, "project": project, "args": what, "out": out}));
    }

    pub fn audit_page(&self, after: i64, before: i64, limit: usize, session: &str, q: &str, only_failed: bool) -> Value {
        self.audit.page(after, before, limit, session, q, only_failed)
    }

    pub fn sessions_json(&self) -> Value {
        self.sessions.lock().unwrap().json(now())
    }

    /// The Sessions answer: the list, this daemon, the other hubs of the state folder (ports only), and when the list is
    /// empty the reason. A session lives in the memory of the daemon that served the call, so an empty list on one
    /// dashboard can mean the clients talk to another daemon.
    pub fn sessions_view(&self, port: u16) -> Value {
        let list = self.sessions_json();
        let others = crate::daemon::other_daemons(&self.dir, std::process::id());
        let ports = others.iter().map(|(_, p)| p.to_string()).collect::<Vec<_>>().join(", ");
        let reason = match (list.as_array().is_some_and(|a| a.is_empty()), others.is_empty()) {
            (false, _) => Value::Null,
            (true, true) => json!(format!("no client has called through this daemon (port {port}) yet")),
            (true, false) => json!(format!("no client connected to this daemon (port {port}); other daemons: {ports}")),
        };
        json!({"sessions": list, "daemon": {"pid": std::process::id(), "port": port}, "other_daemons": others.iter().map(|(pid, p)| json!({"pid": pid, "port": p})).collect::<Vec<_>>(), "reason": reason})
    }

    /// Newest first.
    pub fn recent_calls(&self, limit: usize) -> Value {
        Value::Array(self.recent.lock().unwrap().iter().rev().take(limit).cloned().collect())
    }

    /// Every known tool, per server, without schemas.
    pub fn catalog_json(&self) -> Value {
        let cat = self.catalog.read().unwrap();
        let mut out = serde_json::Map::new();
        if let Some(b) = cat.servers.get(BUILTIN) {
            let tools: Vec<Value> = b.tools.iter().map(|t| json!({"name": t.name, "about": t.about, "has_schema": t.tool.is_some()})).collect();
            out.insert(BUILTIN.into(), json!({"about": "built into the daemon, not a child process", "indexed": true, "tools": tools}));
        }
        for c in self.children() {
            let n = &c.cfg.name;
            let tools: Vec<Value> = cat.servers.get(n).map(|s| s.tools.iter().map(|t| json!({"name": t.name, "about": t.about, "has_schema": t.tool.is_some()})).collect()).unwrap_or_default();
            out.insert(n.clone(), json!({"about": c.cfg.about, "indexed": cat.servers.get(n).is_some_and(|s| s.indexed), "tools": tools}));
        }
        Value::Object(out)
    }

    /// A text block over the limit goes to a file; the answer keeps its start and the path.
    fn spill(&self, v: &mut Value, server: &str, tool: &str) {
        let limit = self.cfg().limits.inline_bytes;
        let Some(items) = v.get_mut("content").and_then(|c| c.as_array_mut()) else { return };
        for it in items {
            let Some(text) = it.get("text").and_then(|t| t.as_str()) else { continue };
            if text.len() <= limit {
                continue;
            }
            let dir = self.dir.join("blobs");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(format!("{}-{server}-{tool}-{:08x}.txt", now(), fnv(text.as_bytes()) as u32));
            let mut cut = limit;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            let short = if std::fs::write(&path, text).is_ok() {
                format!("{}\n[cut: {} of {} bytes shown; full text in {}]", &text[..cut], cut, text.len(), path.display())
            } else {
                format!("{}\n[cut: {} of {} bytes shown; could not write the full text]", &text[..cut], cut, text.len())
            };
            it["text"] = Value::String(short);
        }
    }

    fn widget_path(cfg: &crate::config::ServerCfg) -> Option<std::path::PathBuf> {
        let w = cfg.widget.as_ref()?;
        Some(if w.is_absolute() { w.clone() } else { cfg.cwd.clone().unwrap_or_default().join(w) })
    }

    /// Servers that bring a widget: name, one line, tier.
    pub fn widgets_json(&self) -> Value {
        Value::Array(
            self.cfg().server.iter().filter(|s| s.widget.is_some()).map(|s| json!({"server": s.name, "about": s.about, "tier": s.tier})).collect(),
        )
    }

    /// The widget file of one server, read fresh each time (so editing it needs no restart). At most 512 KiB.
    pub fn widget_source(&self, name: &str) -> Result<String, String> {
        let conf = self.cfg();
        let cfg = conf.server.iter().find(|s| s.name == name).ok_or_else(|| format!("no server \"{name}\""))?;
        let p = Self::widget_path(cfg).ok_or_else(|| format!("{name} has no widget"))?;
        let meta = std::fs::metadata(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        if meta.len() > 512 * 1024 {
            return Err(format!("{}: widget is {} bytes, the limit is 524288", p.display(), meta.len()));
        }
        std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))
    }

    pub fn status(&self) -> Value {
        self.maybe_reload();
        let stats = self.stats.summary();
        let conf = self.cfg();
        let cat = self.catalog.read().unwrap();
        let servers: Vec<Value> = self
            .children()
            .iter()
            .map(|c| {
                let name = &c.cfg.name;
                let sc = conf.server.iter().find(|s| &s.name == name).unwrap_or(&c.cfg);
                let mut v = serde_json::to_value(c.snapshot()).unwrap_or(Value::Null);
                v["tools"] = json!(cat.servers.get(name).map(|s| s.tools.len()).unwrap_or(0));
                v["last_24h"] = stats.get(name).cloned().unwrap_or(Value::Null);
                v["about"] = json!(sc.about);
                v["tier"] = json!(sc.tier);
                v["isolation"] = json!(Self::isolation_text(&conf, sc));
                v["widget"] = json!(sc.widget.is_some());
                v
            })
            .collect();
        json!({
            "gateway": {"version": env!("CARGO_PKG_VERSION"), "uptime_s": self.started.elapsed().as_secs(), "pid": std::process::id(),
                        "rest_port": *self.rest_port.lock().unwrap(), "tools_known": cat.total(),
                        "config": self.source.lock().unwrap().path, "config_error": self.source.lock().unwrap().error},
            "servers": servers,
            "agents": self.agents_json(),
            "rules": self.rules.counts(now()),
        })
    }

    /// Short text form of `status` for the model.
    pub fn status_text(&self) -> String {
        let v = self.status();
        let g = &v["gateway"];
        let mut s = format!(
            "mxp {}  up {} s  {} tools known  REST {}\n",
            g["version"].as_str().unwrap_or(""),
            g["uptime_s"],
            g["tools_known"],
            g["rest_port"].as_u64().map(|p| format!("http://127.0.0.1:{p}/")).unwrap_or_else(|| "off".into())
        );
        for sv in v["servers"].as_array().into_iter().flatten() {
            let st = sv["state"].as_str().unwrap_or("?");
            s += &format!("{:<12} {:<8}", sv["name"].as_str().unwrap_or("?"), st);
            if let Some(p) = sv["pid"].as_u64() {
                s += &format!(" pid {p} up {} s idle {} s/{} s", sv["uptime_s"], sv["idle_s"], sv["idle_limit_s"]);
            }
            s += &format!("  tools {} calls {} errors {}", sv["tools"], sv["calls"], sv["errors"]);
            if let Some(ms) = sv["spawn_ms"].as_u64() {
                s += &format!("  start {ms} ms");
            }
            if let Some(ms) = sv["last_call_ms"].as_u64() {
                s += &format!("  last call {ms} ms");
            }
            s.push('\n');
            for f in sv["inflight"].as_array().into_iter().flatten() {
                s += &format!("    running {} for {} s\n", f["tool"].as_str().unwrap_or("?"), f["running_s"]);
            }
            if matches!(st, "hung" | "dead") {
                if let Some(e) = sv["last_error"].as_str() {
                    s += &format!("    {e}\n");
                }
                for l in sv["stderr_tail"].as_array().into_iter().flatten().rev().take(3).collect::<Vec<_>>().into_iter().rev() {
                    s += &format!("    stderr: {}\n", l.as_str().unwrap_or(""));
                }
            }
        }
        let a = &v["agents"];
        s += &format!("agents {}  {} live\n", a["mode"].as_str().unwrap_or("?"), a["live"]);
        for x in a["agents"].as_array().into_iter().flatten().filter(|x| x["ended"].is_null()) {
            s += &format!("    {} {} {:?} calls {}\n", x["uuid"].as_str().unwrap_or(""), x["client"].as_str().unwrap_or(""), x["task"].as_str().unwrap_or(""), x["calls"]);
        }
        s
    }

    /// Static checks, nothing is started: can each server's command be found, do the paths exist, is the state dir writable.
    /// Returns (ok, lines); a line starts with `ok`, `warn` or `FAIL`.
    pub fn doctor(&self) -> (bool, Vec<String>) {
        fn find(cmd: &str) -> bool {
            let p = std::path::Path::new(cmd);
            if cmd.contains('/') {
                return p.is_file();
            }
            std::env::var_os("PATH").is_some_and(|v| std::env::split_paths(&v).any(|d| d.join(cmd).is_file()))
        }
        let mut out = Vec::new();
        let mut ok = true;
        let probe = self.dir.join(".doctor");
        match std::fs::write(&probe, b"x").and_then(|_| std::fs::remove_file(&probe)) {
            Ok(()) => out.push(format!("ok   state dir {} is writable", self.dir.display())),
            Err(e) => {
                ok = false;
                out.push(format!("FAIL state dir {}: {e}", self.dir.display()));
            }
        }
        let mut any_untrusted_builtin = false;
        for c in &self.cfg().server {
            let wrap = if c.wrap.is_empty() {
                match c.tier {
                    crate::config::Tier::Trusted => &self.cfg().isolation.trusted.wrap,
                    crate::config::Tier::Untrusted => &self.cfg().isolation.untrusted.wrap,
                }
            } else {
                &c.wrap
            };
            let n = &c.name;
            if find(&c.command) {
                out.push(format!("ok   {n}: command {}", c.command));
            } else if wrap.is_empty() {
                ok = false;
                out.push(format!("FAIL {n}: command {:?} not found", c.command));
            } else {
                out.push(format!("warn {n}: command {:?} is not on the host; fine if it lives inside the wrap (VM image)", c.command));
            }
            if let Some(w) = wrap.first() {
                if !find(w) {
                    ok = false;
                    out.push(format!("FAIL {n}: wrap launcher {w:?} not found"));
                }
            } else if matches!(c.tier, crate::config::Tier::Untrusted) {
                any_untrusted_builtin = true;
            }
            for p in c.ro.iter().chain(c.rw.iter()) {
                if !std::path::Path::new(p).exists() {
                    out.push(format!("warn {n}: path {} does not exist", p.display()));
                }
            }
            if let Some(cwd) = &c.cwd {
                if !cwd.is_dir() {
                    ok = false;
                    out.push(format!("FAIL {n}: cwd {} is not a folder", cwd.display()));
                }
            }
            if let Some(p) = Self::widget_path(c) {
                if !p.is_file() {
                    out.push(format!("warn {n}: widget file {} not found", p.display()));
                }
            }
            if c.idle_s == 0 {
                out.push(format!("warn {n}: idle_s = 0, the server never stops"));
            }
        }
        if any_untrusted_builtin && !find("bwrap") {
            ok = false;
            out.push("FAIL an untrusted server uses the built-in jail but bwrap is not installed".into());
        }
        if self.cfg().server.is_empty() {
            out.push("warn no servers in the config".into());
        }
        (ok, out)
    }

    pub fn stop_server(&self, name: &str) -> Result<(), String> {
        self.child(name).ok_or_else(|| format!("no server {name:?}"))?.stop(State::Cold, "stopped by request");
        Ok(())
    }
}

/// What a server was built from, minus the parts that only the dashboard reads (so editing those restarts nothing).
fn sig(s: &crate::config::ServerCfg, wrap: &[String]) -> String {
    let mut c = s.clone();
    c.about.clear();
    c.widget = None;
    serde_json::to_string(&(c, wrap, crate::catalog::cache_key(s))).unwrap_or_default()
}

/// One number for the binaries and manifests of all servers (size and modification time, from `cache_key`).
fn disk_stamp(servers: &[crate::config::ServerCfg]) -> u64 {
    let keys: Vec<u64> = servers.iter().map(crate::catalog::cache_key).collect();
    fnv(format!("{keys:?}").as_bytes()).max(1)
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A reply that says the arguments did not fit the tool (JSON-RPC invalid params, serde field errors).
fn bad_params(text: &str) -> bool {
    if text.contains("(code -32602)") {
        return !text.contains("not found");
    }
    ["deserialize parameters", "missing field", "unknown field", "invalid type", "invalid value"].iter().any(|p| text.contains(p))
}

/// The error with the tool's signature behind it, so the next call needs no `describe`.
fn with_signature(text: &str, sig: Option<String>) -> String {
    match sig {
        Some(s) => format!("{text} | expects: {s}"),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AgentMode;

    fn gated(mode: AgentMode, n: &str) -> Arc<Hub> {
        let mut c = Config::default();
        c.gate.agents = mode;
        Hub::new(c, std::env::temp_dir().join(format!("mxp-hub-{n}-{}", std::process::id())))
    }

    fn caller(session: &str, agent: &str) -> Who {
        Who { id: session.into(), client: "claude".into(), project: "mxp".into(), agent: agent.into(), ..Default::default() }
    }

    /// The JSON a built-in tool answered, from its text block.
    fn said(v: &Value) -> Value {
        serde_json::from_str(v["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    async fn register(h: &Arc<Hub>, session: &str, task: &str) -> String {
        let r = h.call_via(None, Some(&caller(session, "")), "mxp.agents", json!({"action": "register", "task": task}), None).await.unwrap();
        said(&r)["agent"]["uuid"].as_str().unwrap().to_string()
    }

    #[tokio::test]
    async fn require_turns_away_a_call_without_a_live_id() {
        let h = gated(AgentMode::Require, "req");
        let none = h.gate(Some(&caller("s1", "")), "forge.repo").unwrap_err();
        assert!(none.contains("mxp.agents") && none.contains("register") && none.contains("no agent id"), "{none}");
        assert!(h.gate(None, "forge.repo").is_err(), "a call that says nothing about itself is refused too");
        let id = register(&h, "s1", "write tests").await;
        let w = h.gate(Some(&caller("s1", &id)), "forge.repo").unwrap().unwrap();
        assert_eq!((w.agent.as_str(), w.agent_state.as_str()), (id.as_str(), "live"));
        let other = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
        let e = h.gate(Some(&caller("s1", other)), "forge.repo").unwrap_err();
        assert!(e.contains("not registered") && e.contains("register"), "{e}");
        let e = h.gate(Some(&caller("s1", "main")), "forge.repo").unwrap_err();
        assert!(e.contains("not registered"), "{e}");
        h.call_via(None, Some(&caller("s1", &id)), "mxp.agents", json!({"action": "end", "uuid": id}), None).await.unwrap();
        let e = h.gate(Some(&caller("s1", &id)), "forge.repo").unwrap_err();
        assert!(e.contains("ended") && e.contains("register"), "{e}");
        assert!(h.gate(Some(&caller("s1", "")), "mxp.agents").is_ok(), "registering needs no id: that would lock everybody out");
        let last = &h.recent_calls(1)[0];
        assert_eq!((last["ok"].as_bool(), last["tool"].as_str(), last["agent_state"].as_str()), (Some(false), Some("repo"), Some("ended")), "the refusal is in the activity view: {last}");
    }

    #[tokio::test]
    async fn log_lets_every_call_through_and_marks_it() {
        let h = gated(AgentMode::Log, "log");
        let id = register(&h, "s1", "t").await;
        let mark = |agent: &str| h.gate(Some(&caller("s1", agent)), "forge.repo").unwrap().unwrap().agent_state;
        assert_eq!(mark(""), "missing");
        assert_eq!(mark("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"), "unknown");
        assert_eq!(mark(&id), "live");
        h.call_via(None, Some(&caller("s1", &id)), "mxp.agents", json!({"action": "end", "uuid": id}), None).await.unwrap();
        assert_eq!(mark(&id), "ended");
        let w = h.gate(Some(&caller("s1", "")), "mxp.agents").unwrap().unwrap();
        h.call_via(None, Some(&w), "mxp.agents", json!({"action": "list"}), None).await.unwrap();
        let row = &h.audit_page(-1, i64::MAX, 1, "", "", false)[0];
        assert_eq!((row["agent"].as_str(), row["agent_state"].as_str(), row["session"].as_str()), (Some(""), Some("missing"), Some("s1")), "{row}");
        let w = h.gate(Some(&caller("s1", &id)), "mxp.agents").unwrap().unwrap();
        h.call_via(None, Some(&w), "mxp.agents", json!({"action": "list"}), None).await.unwrap();
        let row = &h.audit_page(-1, i64::MAX, 1, "", "", false)[0];
        assert_eq!((row["agent"].as_str(), row["agent_state"].as_str()), (Some(id.as_str()), Some("ended")), "audit carries the id: {row}");
        assert_eq!(h.recent_calls(1)[0]["agent"].as_str(), Some(id.as_str()), "and the activity view");
        assert!(!h.audit_page(-1, i64::MAX, 10, "", &id[..13], false).as_array().unwrap().is_empty(), "the audit search finds an agent");
        assert!(h.audit_page(-1, i64::MAX, 10, "", "zzzz-no-such", false).as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn off_does_not_look_at_the_id() {
        let h = gated(AgentMode::Off, "off");
        let w = h.gate(Some(&caller("s1", "")), "forge.repo").unwrap().unwrap();
        assert_eq!(w.agent_state, "");
        assert!(h.gate(None, "forge.repo").is_ok());
    }

    #[tokio::test]
    async fn a_forged_session_header_does_not_reach_another_agents_record() {
        let h = gated(AgentMode::Require, "spoof");
        let a = register(&h, "session-a", "agent a").await;
        let b = register(&h, "session-b", "agent b").await;
        // a caller that sends the session of b but the id of a: a's record moves, b's does not
        h.gate(Some(&caller("session-b", &a)), "forge.repo").unwrap();
        let list = said(&h.call_via(None, Some(&caller("session-a", &a)), "mxp.agents", json!({"action": "list"}), None).await.unwrap());
        let calls = |id: &str| list["agents"].as_array().unwrap().iter().find(|x| x["uuid"] == id).unwrap()["calls"].as_u64().unwrap();
        assert_eq!((calls(&a), calls(&b)), (1, 0));
        // a session is not an identity, and neither is another agent's id used as a session
        assert!(h.gate(Some(&caller("session-a", "")), "forge.repo").is_err());
        assert!(h.gate(Some(&caller("session-b", "")), "forge.repo").is_err());
        assert!(h.gate(Some(&caller(&a, "")), "forge.repo").is_err());
        // a prefix of an id is not the id
        assert!(h.gate(Some(&caller("session-a", &a[..30])), "forge.repo").is_err());
    }

    #[tokio::test]
    async fn status_shows_the_live_agents() {
        let h = gated(AgentMode::Log, "status");
        let id = register(&h, "s1", "build the gate").await;
        let t = h.status_text();
        assert!(t.contains(&id) && t.contains("build the gate") && t.contains("claude"), "{t}");
        assert!(t.contains("agents log"), "the mode is shown: {t}");
        assert_eq!(h.status()["agents"]["live"], 1);
        h.call_via(None, Some(&caller("s1", &id)), "mxp.agents", json!({"action": "end", "uuid": id}), None).await.unwrap();
        assert!(!h.status_text().contains(&id), "an ended agent is not listed as live");
        assert_eq!(h.status()["agents"]["live"], 0);
    }

    #[tokio::test]
    async fn the_agents_tool_is_found_described_and_checks_its_arguments() {
        let h = gated(AgentMode::Log, "tool");
        let s = h.search("agents", None, 5).await;
        assert!(s.hits.iter().any(|x| x.tool == "mxp.agents" && x.state == "builtin"), "{:?}", s.hits.iter().map(|x| &x.tool).collect::<Vec<_>>());
        let d = h.describe("mxp.agents").await.unwrap();
        assert!(d["signature"].as_str().unwrap().contains("action"), "{d}");
        let w = caller("s9", "");
        let r = said(&h.call_via(None, Some(&w), "mxp.agents", json!({"action": "register", "task": "x", "client": "qwen"}), None).await.unwrap());
        assert_eq!((r["agent"]["session"].as_str(), r["agent"]["client"].as_str()), (Some("s9"), Some("qwen")), "session defaults to the caller's: {r}");
        let r = said(&h.call_via(None, Some(&w), "mxp.agents", json!({"action": "register", "task": "y"}), None).await.unwrap());
        assert_eq!(r["agent"]["client"], "claude", "client defaults to the caller's");
        for bad in [json!({}), json!({"action": "dance"}), json!({"action": "register"}), json!({"action": "end"}), json!({"action": "end", "uuid": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"})] {
            assert!(h.call_via(None, Some(&w), "mxp.agents", bad.clone(), None).await.is_err(), "{bad}");
        }
        assert!(h.call_via(None, Some(&w), "mxp.nothing", json!({}), None).await.is_err());
    }

    #[test]
    fn a_wrong_argument_error_carries_the_signature() {
        let sig = || Some("sql(query: string)".to_string());
        for e in ["failed to deserialize parameters: missing field `query`", "graphify.sql: bad (code -32602) [req 3]", "unknown field `q`, expected `query`", "invalid type: string \"5\", expected u64"] {
            assert!(bad_params(e), "{e}");
            assert!(with_signature(e, sig()).ends_with("expects: sql(query: string)"), "{e}");
        }
        assert!(!bad_params("graphify has no tool \"sqll\"; similar: graphify.sql"));
        assert!(!bad_params("timed out after 30s"));
        assert_eq!(with_signature("failed to deserialize parameters: x", None), "failed to deserialize parameters: x");
    }

    // ---- the block list ----

    fn ruled(n: &str) -> Arc<Hub> {
        gated(AgentMode::Off, n)
    }

    fn rin(v: Value) -> crate::rules::RuleIn {
        serde_json::from_value(v).unwrap()
    }

    #[tokio::test]
    async fn a_deny_rule_stops_a_call_before_it_is_forwarded_and_the_refusal_is_audited() {
        let h = ruled("bl-deny");
        let r = h.rules_add("dash0001", rin(json!({"effect": "deny", "target": {"tool": "forge.change", "arg_match": {"action": "push", "force": true}}, "note": "no force pushes"}))).unwrap();
        let w = caller("s1", "");
        let e = h.call_via(None, Some(&w), "forge.change", json!({"action": "push", "force": true, "token": "hunter2"}), None).await.unwrap_err();
        assert!(e.contains(&r.id) && e.contains("no force pushes") && crate::rules::is_refusal(&e), "{e}");
        let last = &h.recent_calls(1)[0];
        assert_eq!((last["ok"].as_bool(), last["tool"].as_str(), last["session"].as_str()), (Some(false), Some("change"), Some("s1")), "{last}");
        assert!(last["error"].as_str().unwrap().contains(&r.id), "the audit names the rule: {last}");
        assert!(!last.to_string().contains("hunter2"), "no argument values beyond what the audit stores already: {last}");
        let e = h.call_via(None, Some(&w), "forge.change", json!({"action": "push", "force": false}), None).await.unwrap_err();
        assert!(e.contains("no server"), "a plain push is not stopped by that rule: {e}");
    }

    #[tokio::test]
    async fn the_dashboard_user_and_the_daemons_own_tools_are_not_stopped() {
        let h = ruled("bl-user");
        h.rules_add("dash0001", rin(json!({"effect": "deny", "target": {"server": "forge"}}))).unwrap();
        h.rules_add("dash0001", rin(json!({"effect": "deny", "target": {"server": "mxp"}}))).unwrap();
        let e = h.call_user(None, "forge.repo", json!({}), None).await.unwrap_err();
        assert!(e.contains("no server"), "the person at the dashboard is not a model: {e}");
        assert!(h.call_via(None, Some(&caller("s1", "")), "mxp.agents", json!({"action": "list"}), None).await.is_ok(), "mxp.* stays usable");
        assert!(h.call_via(None, Some(&caller("s1", "")), "forge.repo", json!({}), None).await.unwrap_err().contains("blocked by rule"));
    }

    #[tokio::test]
    async fn ask_refuses_until_the_user_allows_one_call_and_then_asks_again() {
        let h = ruled("bl-ask");
        h.rules_add("dash0001", rin(json!({"effect": "ask", "target": {"server": "forge"}}))).unwrap();
        let w = caller("s1", "");
        let call = || h.call_via(None, Some(&w), "forge.change", json!({"action": "push"}), None);
        let e = call().await.unwrap_err();
        assert!(e.contains("needs approval") && e.contains("dashboard"), "{e}");
        let _ = call().await;
        let list = h.rules_json();
        assert_eq!(list["pending"].as_array().unwrap().len(), 1, "one entry for the same call: {list}");
        let pid = list["pending"][0]["id"].as_str().unwrap().to_string();
        h.rules_approve("dash0001", &pid, "once").unwrap();
        assert!(call().await.unwrap_err().contains("no server"), "allowed once: it went on to the lookup");
        assert!(call().await.unwrap_err().contains("needs approval"), "and the next one asks again");
        let last = h.recent_calls(50);
        assert!(last.as_array().unwrap().iter().any(|c| c["tool"] == "rules.approve"), "the approval is in the audit: {last}");
    }

    #[tokio::test]
    async fn a_script_call_is_judged_by_the_session_that_started_the_script() {
        let h = ruled("bl-bridge");
        h.rules_add("dash0001", rin(json!({"effect": "deny", "target": {"server": "forge"}, "scope": {"kind": "project", "value": "mxp"}}))).unwrap();
        h.rules_add("dash0001", rin(json!({"effect": "deny", "target": {"server": "mem0"}, "scope": {"kind": "session", "value": "s-other"}}))).unwrap();
        let bridge = |s: &'static str| {
            let h = h.clone();
            async move { h.call_via(Some("codemode"), None, s, json!({}), None).await }
        };
        assert!(bridge("forge.repo").await.unwrap_err().contains("no server"), "with no run in flight there is nobody to judge: only global rules apply");
        let run = h.flight("codemode", Some(caller("s1", "")), false);
        assert!(bridge("forge.repo").await.unwrap_err().contains("blocked by rule"), "a run started in project mxp is stopped by the project rule");
        assert!(bridge("mem0.x").await.unwrap_err().contains("no server"), "another session's rule does not reach it");
        drop(run);
        assert!(bridge("forge.repo").await.unwrap_err().contains("no server"), "the run is over: nothing in flight any more");
        let user = h.flight("codemode", None, true);
        assert!(bridge("forge.repo").await.unwrap_err().contains("no server"), "a script the user started is the user's");
        let _model = h.flight("codemode", Some(caller("s1", "")), false);
        assert!(bridge("forge.repo").await.unwrap_err().contains("blocked by rule"), "if a model run is in flight too, the rule counts");
        drop(user);
    }

    #[tokio::test]
    async fn a_bash_pattern_and_an_adapter_rule_see_the_code_of_a_run() {
        let h = ruled("bl-code");
        h.rules_add("dash0001", rin(json!({"effect": "deny", "target": {"bash_pattern": "git\\s+push\\s+.*--force"}}))).unwrap();
        h.rules_add("dash0001", rin(json!({"effect": "ask", "target": {"adapter": "slack"}}))).unwrap();
        let w = caller("s1", "");
        let run = |lang: &str, code: &str| h.call_via(None, Some(&w), "codemode.run", json!({"lang": lang, "code": code}), None);
        assert!(run("bash", "git push --force origin main").await.unwrap_err().contains("blocked by rule"));
        assert!(run("bash", "git push origin main").await.unwrap_err().contains("no server"));
        assert!(run("ts", "await adapters.slack.post({})").await.unwrap_err().contains("needs approval"));
        assert!(run("ts", "await adapters.gmail.list()").await.unwrap_err().contains("no server"));
    }

    #[tokio::test]
    async fn the_rules_tool_only_reads() {
        let h = ruled("bl-tool");
        let r = h.rules_add("dash0001", rin(json!({"effect": "deny", "target": {"server": "forge"}}))).unwrap();
        let w = caller("s1", "");
        let s = h.search("rules", None, 5).await;
        assert!(s.hits.iter().any(|x| x.tool == "mxp.rules"), "{:?}", s.hits.iter().map(|x| &x.tool).collect::<Vec<_>>());
        let v = said(&h.call_via(None, Some(&w), "mxp.rules", json!({}), None).await.unwrap());
        assert_eq!(v["rules"][0]["id"], r.id.as_str(), "{v}");
        for args in [json!({"action": "delete", "id": r.id}), json!({"action": "add", "effect": "allow", "target": {"server": "forge"}}), json!({"delete": r.id}), json!({"action": "approve"})] {
            let _ = h.call_via(None, Some(&w), "mxp.rules", args.clone(), None).await;
            let v = said(&h.call_via(None, Some(&w), "mxp.rules", json!({}), None).await.unwrap());
            assert_eq!(v["rules"].as_array().unwrap().len(), 1, "{args} changed nothing: {v}");
        }
    }

    #[tokio::test]
    async fn an_unreadable_rules_file_refuses_every_call_but_the_daemons_own_and_the_users() {
        let dir = std::env::temp_dir().join(format!("mxp-hub-bl-broken-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("rules.json"), "{ nope").unwrap();
        let h = Hub::new(Config::default(), dir);
        let w = caller("s1", "");
        let e = h.call_via(None, Some(&w), "forge.repo", json!({}), None).await.unwrap_err();
        assert!(e.contains("unreadable") && crate::rules::is_refusal(&e), "{e}");
        assert!(h.call_via(Some("codemode"), None, "forge.repo", json!({}), None).await.unwrap_err().contains("unreadable"), "a script gets no way round");
        assert!(h.call_via(None, Some(&w), "mxp.agents", json!({"action": "list"}), None).await.is_ok());
        assert!(h.call_user(None, "forge.repo", json!({}), None).await.unwrap_err().contains("no server"));
        h.rules_reset("dash0001").unwrap();
        assert!(h.call_via(None, Some(&w), "forge.repo", json!({}), None).await.unwrap_err().contains("no server"), "after the reset calls go on");
    }

    #[tokio::test]
    async fn every_change_of_the_rules_is_in_the_audit() {
        let h = ruled("bl-audit");
        let r = h.rules_add("dash0001", rin(json!({"effect": "deny", "target": {"server": "forge"}, "note": "n"}))).unwrap();
        h.rules_delete("dash0001", &r.id).unwrap();
        let calls = h.recent_calls(10);
        let tools: Vec<&str> = calls.as_array().unwrap().iter().filter_map(|c| c["tool"].as_str()).collect();
        assert_eq!(tools, ["rules.delete", "rules.add"], "{calls}");
        assert!(calls[1]["args"].as_str().unwrap().contains("dash0001"), "who made the change: {calls}");
        assert!(h.rules_add("dash0001", rin(json!({"effect": "deny", "target": {}}))).is_err());
        assert_eq!(h.recent_calls(1)[0]["ok"], false, "a refused change is audited too");
    }
}
