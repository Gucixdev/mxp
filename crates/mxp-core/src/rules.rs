//! The block list: rules the user writes in the dashboard that stop a call before it is forwarded. A rule names a target
//! (a server, a tool, argument values, a codemode adapter, a bash pattern), a scope (everybody, one project, one session,
//! one agent) and an effect: `deny` refuses, `ask` refuses until the user allows it from the dashboard, `allow` overrides
//! `ask` (never `deny`). No matching rule means the call goes on, as before. The first matching deny wins.
//!
//! The file is `rules.json` in the state dir (mode 0600). Every change writes a private temp file, moves the previous
//! `rules.json` to `rules.json.1` and moves the temp file into place; a counter `version` rises with each write. The daemon
//! reads the file once, at start. A file that does not parse fails closed: every call except the daemon's own `mxp.*`
//! tools and the dashboard is refused until the user resets it in the dashboard (the broken file is moved aside, not deleted).
//!
//! Who may write: only the code behind the dashboard's cookie session (`rest.rs`); there is no MCP tool that changes a rule.
//! Time is passed in by the caller (seconds), so expiry is testable without waiting.

use std::collections::BTreeMap;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::activity::{Who, brief_args};
use crate::agents::uuid_v4;
use crate::config::fnv;

/// An approval from the dashboard lasts this long.
pub const APPROVE_TTL_S: i64 = 600;
const MAX_RULES: usize = 500;
const MAX_PENDING: usize = 100;
const PENDING_KEEP_S: i64 = 3600;
const MAX_PATTERN: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    Deny,
    Ask,
    Allow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ScopeKind {
    #[default]
    Global,
    Project,
    Session,
    Agent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[serde(default)]
    pub kind: ScopeKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
}

/// What a rule matches. Every field that is set must match; a target with no field set is refused when a rule is added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Target {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// The tool name without its server (`change`); `forge.change` is accepted and split.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// Top-level argument fields: `value` (text, `true`, `5`) or `/regex/`.
    #[serde(default, deserialize_with = "scalars", skip_serializing_if = "BTreeMap::is_empty")]
    pub arg_match: BTreeMap<String, String>,
    /// A codemode adapter: matches `codemode.run` with `lang=ts` whose code names `adapters.NAME`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    /// A regex over the code of `codemode.run lang=bash` (and over a bash snippet being saved).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bash_pattern: Option<String>,
    /// Set by an approval: the exact arguments of the one call that was allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args_hash: Option<String>,
}

fn scalars<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, String>, D::Error> {
    let m: BTreeMap<String, Value> = BTreeMap::deserialize(d)?;
    m.into_iter()
        .map(|(k, v)| match v {
            Value::String(s) => Ok((k, s)),
            Value::Bool(b) => Ok((k, b.to_string())),
            Value::Number(n) => Ok((k, n.to_string())),
            _ => Err(serde::de::Error::custom(format!("arg_match {k}: a text, a number, true or false, or /regex/"))),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub effect: Effect,
    pub target: Target,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub note: String,
    pub created: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
    /// An allow that is used up by the call it lets through.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub once: bool,
}

/// What the dashboard sends to make a rule.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct RuleIn {
    pub effect: Option<Effect>,
    #[serde(default)]
    pub target: Target,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub note: String,
    /// Seconds from now; none or 0 = no expiry.
    pub expires_in_s: Option<i64>,
}

enum Pat {
    Eq(String),
    Re(Regex),
}

impl Pat {
    fn new(p: &str) -> Result<Pat, String> {
        if p.len() >= 2 && p.starts_with('/') && p.ends_with('/') {
            return re(&p[1..p.len() - 1]).map(Pat::Re);
        }
        Ok(Pat::Eq(p.to_string()))
    }
    fn is(&self, got: &str) -> bool {
        match self {
            Pat::Eq(s) => s == got,
            Pat::Re(r) => r.is_match(got),
        }
    }
}

fn re(p: &str) -> Result<Regex, String> {
    if p.len() > MAX_PATTERN {
        return Err(format!("a pattern is at most {MAX_PATTERN} characters"));
    }
    RegexBuilder::new(p).size_limit(1 << 20).build().map_err(|e| format!("bad regex {p:?}: {e}"))
}

/// A rule with its patterns compiled once.
struct Entry {
    rule: Rule,
    args: Vec<(String, Pat)>,
    bash: Option<Regex>,
    adapter: Option<Regex>,
}

impl Clone for Entry {
    fn clone(&self) -> Self {
        Entry::new(self.rule.clone()).expect("a rule that compiled once compiles again")
    }
}

fn name_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 60 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

impl Entry {
    fn new(mut rule: Rule) -> Result<Entry, String> {
        let t = &mut rule.target;
        if let Some(q) = t.tool.clone() {
            if let Some((s, n)) = q.split_once('.') {
                if t.server.as_deref().is_some_and(|x| x != s) {
                    return Err(format!("tool {q:?} names the server {s}, the target says {:?}", t.server));
                }
                t.server = Some(s.to_string());
                t.tool = Some(n.to_string());
            }
        }
        for (what, v) in [("server", &t.server), ("tool", &t.tool), ("adapter", &t.adapter)] {
            if v.as_deref().is_some_and(|x| !name_ok(x)) {
                return Err(format!("{what}: letters, digits, _ - . only, at most 60"));
            }
        }
        let empty = t.server.is_none() && t.tool.is_none() && t.adapter.is_none() && t.bash_pattern.is_none() && t.arg_match.is_empty() && t.args_hash.is_none();
        if empty {
            return Err("a rule needs a target: a server, a tool, an argument, an adapter or a bash pattern".into());
        }
        if t.arg_match.keys().any(|k| k.is_empty() || k.len() > 60) {
            return Err("arg_match: a field name is 1 to 60 characters".into());
        }
        let args = t.arg_match.iter().map(|(k, v)| Pat::new(v).map(|p| (k.clone(), p))).collect::<Result<Vec<_>, _>>()?;
        let bash = t.bash_pattern.as_deref().map(re).transpose()?;
        let adapter = match t.adapter.as_deref() {
            Some(a) => {
                let q = regex::escape(a);
                Some(re(&format!(r#"adapters\s*(\.\s*{q}\b|\[\s*["']{q}["']\s*\])"#))?)
            }
            None => None,
        };
        let sc = &rule.scope;
        if sc.kind == ScopeKind::Global {
            if !sc.value.is_empty() {
                return Err("scope global takes no value".into());
            }
        } else if sc.value.is_empty() || sc.value.len() > 60 || !sc.value.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
            return Err("scope: a project folder name, a session uuid or an agent uuid (visible ASCII, at most 60)".into());
        }
        Ok(Entry { rule, args, bash, adapter })
    }

    fn expired(&self, now: i64) -> bool {
        self.rule.expires.is_some_and(|e| now >= e)
    }

    fn in_scope(&self, whos: &[Who]) -> bool {
        let v = self.rule.scope.value.as_str();
        match self.rule.scope.kind {
            ScopeKind::Global => true,
            ScopeKind::Project => whos.iter().any(|w| w.project == v),
            ScopeKind::Session => whos.iter().any(|w| w.id == v),
            ScopeKind::Agent => whos.iter().any(|w| w.agent == v),
        }
    }

    fn hits(&self, server: &str, tool: &str, args: &Value) -> bool {
        let t = &self.rule.target;
        if t.server.as_deref().is_some_and(|s| s != server) || t.tool.as_deref().is_some_and(|x| x != tool) {
            return false;
        }
        for (k, p) in &self.args {
            let Some(v) = args.get(k).filter(|v| !v.is_null()) else { return false };
            if !p.is(&text_of(v)) {
                return false;
            }
        }
        if t.args_hash.as_deref().is_some_and(|h| h != args_hash(args)) {
            return false;
        }
        if self.bash.is_some() || self.adapter.is_some() {
            let Some((ts, code)) = code_of(server, tool, args) else { return false };
            if self.bash.as_ref().is_some_and(|r| ts || !r.is_match(code)) || self.adapter.as_ref().is_some_and(|r| !ts || !r.is_match(code)) {
                return false;
            }
        }
        true
    }
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn args_hash(args: &Value) -> String {
    format!("{:016x}", fnv(args.to_string().as_bytes()))
}

/// The code a call would run and whether it is TypeScript: `codemode.run` with `code`, or a snippet being saved.
/// A run by `snippet` name carries no code here, so a code pattern cannot see it.
fn code_of<'a>(server: &str, tool: &str, args: &'a Value) -> Option<(bool, &'a str)> {
    if server != "codemode" {
        return None;
    }
    let ok = tool == "run" || (tool == "snippet" && args.get("action").and_then(Value::as_str) == Some("save"));
    let code = args.get("code").and_then(Value::as_str).filter(|_| ok)?;
    let lang = args.get("lang").and_then(Value::as_str).unwrap_or("bash").to_ascii_lowercase();
    Some((matches!(lang.as_str(), "ts" | "typescript"), code))
}

#[derive(Clone, Debug)]
pub struct Pending {
    pub id: String,
    key: u64,
    pub rule: String,
    pub server: String,
    pub tool: String,
    args: Value,
    pub brief: String,
    pub who: Who,
    pub created: i64,
    pub last: i64,
    pub count: u64,
}

/// What a refused call is told.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub rule: String,
    pub effect: Option<Effect>,
    pub text: String,
}

/// Does this error text come from the block list? (The REST door answers 403 for it.)
pub fn is_refusal(e: &str) -> bool {
    ["blocked by rule ", "needs approval, rule ", "the block list is unreadable"].iter().any(|p| e.starts_with(p))
}

struct Inner {
    version: u64,
    entries: Vec<Entry>,
    pending: Vec<Pending>,
    broken: Option<String>,
    /// The file was missing and the backup was read instead.
    recovered: bool,
}

pub struct Rules {
    path: PathBuf,
    inner: Mutex<Inner>,
}

fn parse(text: &str) -> Result<(u64, Vec<Entry>), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    let version = v["version"].as_u64().ok_or("no version counter")?;
    let list: Vec<Rule> = serde_json::from_value(v["rules"].clone()).map_err(|e| format!("rules: {e}"))?;
    let mut ids = std::collections::HashSet::new();
    let mut out = Vec::new();
    for r in list {
        if !ids.insert(r.id.clone()) {
            return Err(format!("rule id {} twice", r.id));
        }
        let id = r.id.clone();
        out.push(Entry::new(r).map_err(|e| format!("rule {id}: {e}"))?);
    }
    Ok((version, out))
}

fn side(path: &Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

/// Temp file, backup move, final move. Returns the new version.
fn persist(path: &Path, version: u64, rules: &[Rule]) -> Result<u64, String> {
    let next = version + 1;
    let text = serde_json::to_string_pretty(&json!({"version": next, "rules": rules})).map_err(|e| e.to_string())?;
    let tmp = side(path, ".tmp");
    std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| {
            use std::io::Write;
            f.write_all(text.as_bytes()).and_then(|_| f.sync_all())
        })
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    if path.exists() {
        std::fs::rename(path, side(path, ".1")).map_err(|e| format!("backup of rules.json: {e}"))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(next)
}

impl Rules {
    pub fn open(dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join("rules.json");
        let mut inner = Inner { version: 0, entries: Vec::new(), pending: Vec::new(), broken: None, recovered: false };
        match std::fs::read_to_string(&path) {
            Ok(t) => match parse(&t) {
                Ok((v, e)) => (inner.version, inner.entries) = (v, e),
                Err(e) => inner.broken = Some(format!("{}: {e}", path.display())),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // a crash between the two moves of a write leaves only the backup: read it, then write the file again
                if let Ok((v, e)) = std::fs::read_to_string(side(&path, ".1")).map_err(|e| e.to_string()).and_then(|t| parse(&t)) {
                    (inner.version, inner.entries, inner.recovered) = (v, e, true);
                }
                let rules: Vec<Rule> = inner.entries.iter().map(|e| e.rule.clone()).collect();
                if let Ok(v) = persist(&path, inner.version, &rules) {
                    inner.version = v;
                }
            }
            Err(e) => inner.broken = Some(format!("{}: {e}", path.display())),
        }
        Rules { path, inner: Mutex::new(inner) }
    }

    /// Write `next` as the new list (expired rules dropped); on success it becomes the live list.
    fn commit(&self, g: &mut Inner, mut next: Vec<Entry>, now: i64) -> Result<(), String> {
        next.retain(|e| !e.expired(now));
        let rules: Vec<Rule> = next.iter().map(|e| e.rule.clone()).collect();
        g.version = persist(&self.path, g.version, &rules)?;
        g.entries = next;
        Ok(())
    }

    fn unbroken(g: &Inner) -> Result<(), String> {
        match &g.broken {
            Some(b) => Err(format!("the block list is unreadable ({b}); changes are refused until it is reset in the dashboard")),
            None => Ok(()),
        }
    }

    pub fn add(&self, input: RuleIn, now: i64) -> Result<Rule, String> {
        let effect = input.effect.ok_or("effect is required: deny, ask or allow")?;
        let mut g = self.inner.lock().unwrap();
        Self::unbroken(&g)?;
        if g.entries.len() >= MAX_RULES {
            return Err(format!("at most {MAX_RULES} rules"));
        }
        let expires = match input.expires_in_s {
            Some(s) if s > 0 => Some(now + s),
            Some(s) if s < 0 => return Err("expires_in_s must be positive (or none for no expiry)".into()),
            _ => None,
        };
        let note: String = input.note.chars().filter(|c| !c.is_control()).take(200).collect();
        let id = uuid_v4().ok_or("no random source (/dev/urandom): no id was made")?;
        let e = Entry::new(Rule { id, effect, target: input.target, scope: input.scope, note: note.trim().to_string(), created: now, expires, once: false })?;
        let rule = e.rule.clone();
        let mut next = g.entries.clone();
        next.push(e);
        self.commit(&mut g, next, now)?;
        Ok(rule)
    }

    pub fn delete(&self, id: &str, now: i64) -> Result<Rule, String> {
        let mut g = self.inner.lock().unwrap();
        Self::unbroken(&g)?;
        let i = g.entries.iter().position(|e| e.rule.id == id).ok_or("no such rule (it may have expired)")?;
        let mut next = g.entries.clone();
        let gone = next.remove(i).rule;
        self.commit(&mut g, next, now)?;
        Ok(gone)
    }

    /// Move a file that does not parse aside as `rules.json.bad-<now>` and start with no rules.
    pub fn reset(&self, now: i64) -> Result<(), String> {
        let mut g = self.inner.lock().unwrap();
        if g.broken.is_none() {
            return Err("the block list is readable; nothing to reset".into());
        }
        if self.path.exists() {
            std::fs::rename(&self.path, side(&self.path, &format!(".bad-{now}"))).map_err(|e| e.to_string())?;
        }
        g.entries.clear();
        g.pending.clear();
        g.broken = None;
        self.commit(&mut g, Vec::new(), now)
    }

    /// Decide one call. `whos` are the callers it may belong to (see `hub`): a rule with a scope applies when any of them fits.
    pub fn check(&self, now: i64, server: &str, tool: &str, args: &Value, whos: &[Who]) -> Result<(), Refusal> {
        let mut g = self.inner.lock().unwrap();
        if let Some(b) = &g.broken {
            let text = format!("the block list is unreadable ({b}), so every call except mxp.* is refused. The user resets it in the dashboard (tab rules)");
            return Err(Refusal { rule: String::new(), effect: None, text });
        }
        let hit = |e: &&Entry, eff: Effect| e.rule.effect == eff && !e.expired(now) && e.in_scope(whos) && e.hits(server, tool, args);
        if let Some(e) = g.entries.iter().find(|e| hit(e, Effect::Deny)) {
            let text = format!("blocked by rule {}: {}. {server}.{tool} is not allowed here; this is the user's decision, made in the dashboard (tab rules). Do not look for a way round it, ask the user", e.rule.id, note(&e.rule));
            return Err(Refusal { rule: e.rule.id.clone(), effect: Some(Effect::Deny), text });
        }
        let Some(ask) = g.entries.iter().find(|e| hit(e, Effect::Ask)).map(|e| (e.rule.id.clone(), note(&e.rule))) else { return Ok(()) };
        if let Some(i) = g.entries.iter().position(|e| hit(&e, Effect::Allow)) {
            if g.entries[i].rule.once {
                let mut next = g.entries.clone();
                next.remove(i);
                // a failed write leaves the one-shot in memory, so it is used up in memory either way
                if self.commit(&mut g, next.clone(), now).is_err() {
                    g.entries = next;
                }
            }
            return Ok(());
        }
        let who = whos.first().cloned().unwrap_or_default();
        let key = fnv(format!("{}|{server}.{tool}|{args}|{}|{}", ask.0, who.id, who.agent).as_bytes());
        g.pending.retain(|p| now - p.last < PENDING_KEEP_S);
        let pid = match g.pending.iter_mut().find(|p| p.key == key) {
            Some(p) => {
                p.count += 1;
                p.last = now;
                p.id.clone()
            }
            None => {
                let id = uuid_v4().unwrap_or_else(|| format!("p{key:x}"));
                while g.pending.len() >= MAX_PENDING {
                    g.pending.remove(0);
                }
                g.pending.push(Pending { id: id.clone(), key, rule: ask.0.clone(), server: server.into(), tool: tool.into(), args: args.clone(), brief: brief_args(args), who, created: now, last: now, count: 1 });
                id
            }
        };
        let text = format!("needs approval, rule {}: {}. The user can allow this call once or for this session in the dashboard (tab rules, pending {}); then repeat the same call. Do not retry before that", ask.0, ask.1, &pid[..8.min(pid.len())]);
        Err(Refusal { rule: ask.0, effect: Some(Effect::Ask), text })
    }

    /// Allow a pending call: `once` (the same arguments, one time) or `session` (this tool, this session). Both expire
    /// after `APPROVE_TTL_S`. The pending entry is removed.
    pub fn approve(&self, pid: &str, mode: &str, now: i64) -> Result<Rule, String> {
        let mut g = self.inner.lock().unwrap();
        Self::unbroken(&g)?;
        let i = g.pending.iter().position(|p| p.id == pid).ok_or("no such pending call (it was answered or went stale)")?;
        let p = g.pending[i].clone();
        let (scope, target, once, note) = match mode {
            "once" => {
                let scope = if !p.who.id.is_empty() {
                    Scope { kind: ScopeKind::Session, value: p.who.id.clone() }
                } else if !p.who.agent.is_empty() {
                    Scope { kind: ScopeKind::Agent, value: p.who.agent.clone() }
                } else {
                    Scope::default()
                };
                (scope, Target { server: Some(p.server.clone()), tool: Some(p.tool.clone()), args_hash: Some(args_hash(&p.args)), ..Default::default() }, true, "allowed once from the dashboard")
            }
            "session" => {
                let scope = if !p.who.id.is_empty() {
                    Scope { kind: ScopeKind::Session, value: p.who.id.clone() }
                } else if !p.who.agent.is_empty() {
                    Scope { kind: ScopeKind::Agent, value: p.who.agent.clone() }
                } else {
                    return Err("this call carried no session or agent id, so it can only be allowed once".into());
                };
                (scope, Target { server: Some(p.server.clone()), tool: Some(p.tool.clone()), ..Default::default() }, false, "allowed for this session from the dashboard")
            }
            other => return Err(format!("mode {other:?}: use once or session")),
        };
        let id = uuid_v4().ok_or("no random source (/dev/urandom): no id was made")?;
        let e = Entry::new(Rule { id, effect: Effect::Allow, target, scope, note: note.into(), created: now, expires: Some(now + APPROVE_TTL_S), once })?;
        let rule = e.rule.clone();
        let mut next = g.entries.clone();
        next.push(e);
        self.commit(&mut g, next, now)?;
        g.pending.remove(i);
        Ok(rule)
    }

    pub fn dismiss(&self, pid: &str) -> Result<(), String> {
        let mut g = self.inner.lock().unwrap();
        let i = g.pending.iter().position(|p| p.id == pid).ok_or("no such pending call")?;
        g.pending.remove(i);
        Ok(())
    }

    /// Three numbers for the status view: rules in force, calls waiting for the user, and whether the file is unreadable.
    pub fn counts(&self, now: i64) -> Value {
        let g = self.inner.lock().unwrap();
        json!({"rules": g.entries.iter().filter(|e| !e.expired(now)).count(), "pending": g.pending.iter().filter(|p| now - p.last < PENDING_KEEP_S).count(), "broken": g.broken.is_some()})
    }

    /// Everything the dashboard and the read-only tool `mxp.rules` show.
    pub fn json(&self, now: i64) -> Value {
        let g = self.inner.lock().unwrap();
        let rules: Vec<Value> = g
            .entries
            .iter()
            .map(|e| {
                let mut v = serde_json::to_value(&e.rule).unwrap_or(Value::Null);
                v["active"] = json!(!e.expired(now));
                v
            })
            .collect();
        let pending: Vec<Value> = g
            .pending
            .iter()
            .filter(|p| now - p.last < PENDING_KEEP_S)
            .map(|p| json!({"id": p.id, "rule": p.rule, "tool": format!("{}.{}", p.server, p.tool), "args": p.brief, "session": p.who.id, "agent": p.who.agent, "client": p.who.client, "project": p.who.project, "created": p.created, "last": p.last, "count": p.count, "can_session": !p.who.id.is_empty() || !p.who.agent.is_empty()}))
            .collect();
        json!({"version": g.version, "broken": g.broken, "recovered": g.recovered, "approve_ttl_s": APPROVE_TTL_S, "now": now, "rules": rules, "pending": pending})
    }
}

fn note(r: &Rule) -> String {
    if r.note.is_empty() { "no note".to_string() } else { r.note.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const T0: i64 = 1_000_000;

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mxp-rules-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn who(session: &str, project: &str, agent: &str) -> Who {
        Who { id: session.into(), project: project.into(), agent: agent.into(), client: "claude".into(), ..Default::default() }
    }

    fn rule(effect: &str, target: Value) -> RuleIn {
        serde_json::from_value(json!({"effect": effect, "target": target, "note": "test"})).unwrap()
    }

    fn scoped(effect: &str, target: Value, kind: &str, value: &str) -> RuleIn {
        serde_json::from_value(json!({"effect": effect, "target": target, "scope": {"kind": kind, "value": value}, "note": "scoped"})).unwrap()
    }

    fn blocked(r: &Rules, s: &str, t: &str, a: Value, w: &[Who]) -> bool {
        r.check(T0, s, t, &a, w).is_err()
    }

    #[test]
    fn no_rule_means_the_call_goes_on() {
        let r = Rules::open(&tmp("none"));
        assert!(r.check(T0, "forge", "change", &json!({"action": "push"}), &[]).is_ok());
    }

    #[test]
    fn a_target_matches_by_server_tool_and_arguments() {
        let r = Rules::open(&tmp("match"));
        r.add(rule("deny", json!({"server": "forge"})), T0).unwrap();
        assert!(blocked(&r, "forge", "repo", json!({}), &[]), "a server rule covers all its tools");
        assert!(!blocked(&r, "graphify", "find", json!({}), &[]));
        let r = Rules::open(&tmp("match2"));
        let q = r.add(rule("deny", json!({"tool": "forge.change"})), T0).unwrap();
        assert_eq!((q.target.server.as_deref(), q.target.tool.as_deref()), (Some("forge"), Some("change")), "a qualified tool is split");
        assert!(blocked(&r, "forge", "change", json!({}), &[]));
        assert!(!blocked(&r, "forge", "repo", json!({}), &[]));
        assert!(!blocked(&r, "gitforge", "change", json!({}), &[]), "another server's tool of the same name stays free");
        assert!(r.add(rule("deny", json!({"server": "x", "tool": "forge.change"})), T0).is_err(), "server and tool disagree");
    }

    #[test]
    fn arguments_match_by_text_bool_number_and_regex() {
        let r = Rules::open(&tmp("args"));
        r.add(rule("deny", json!({"tool": "forge.change", "arg_match": {"action": "push", "force": true}})), T0).unwrap();
        assert!(blocked(&r, "forge", "change", json!({"action": "push", "force": true}), &[]));
        assert!(!blocked(&r, "forge", "change", json!({"action": "push", "force": false}), &[]), "a plain push is not blocked");
        assert!(!blocked(&r, "forge", "change", json!({"action": "push"}), &[]), "a missing field does not match");
        assert!(!blocked(&r, "forge", "change", json!({"action": "commit", "force": true}), &[]));
        assert!(blocked(&r, "forge", "change", json!({"action": "push", "force": "true"}), &[]), "text true and bool true read the same");
        let r = Rules::open(&tmp("args2"));
        r.add(rule("deny", json!({"server": "graphify", "arg_match": {"n": 5, "path": "/^\\/etc\\//"}})), T0).unwrap();
        assert!(blocked(&r, "graphify", "x", json!({"n": 5, "path": "/etc/passwd"}), &[]));
        assert!(!blocked(&r, "graphify", "x", json!({"n": 6, "path": "/etc/passwd"}), &[]));
        assert!(!blocked(&r, "graphify", "x", json!({"n": 5, "path": "/home/x"}), &[]), "the regex is anchored by the user's own ^");
        assert!(r.add(rule("deny", json!({"tool": "a.b", "arg_match": {"f": "/(/"}})), T0).is_err(), "a bad regex is refused at once");
        assert!(serde_json::from_value::<RuleIn>(json!({"effect": "deny", "target": {"arg_match": {"f": {"x": 1}}}})).is_err(), "an object is no argument pattern");
    }

    #[test]
    fn a_scope_limits_a_rule_to_a_project_a_session_or_an_agent() {
        let r = Rules::open(&tmp("scope"));
        r.add(scoped("deny", json!({"server": "forge"}), "project", "mxp"), T0).unwrap();
        r.add(scoped("deny", json!({"server": "mem0"}), "session", "s-1"), T0).unwrap();
        r.add(scoped("deny", json!({"server": "graphify"}), "agent", "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"), T0).unwrap();
        let a = who("s-9", "mxp", "");
        let b = who("s-1", "other", "");
        let c = who("s-2", "other", "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        assert!(blocked(&r, "forge", "x", json!({}), &[a.clone()]) && !blocked(&r, "forge", "x", json!({}), &[b.clone()]));
        assert!(blocked(&r, "mem0", "x", json!({}), &[b.clone()]) && !blocked(&r, "mem0", "x", json!({}), &[a.clone()]));
        assert!(blocked(&r, "graphify", "x", json!({}), &[c.clone()]) && !blocked(&r, "graphify", "x", json!({}), &[a.clone()]));
        assert!(!blocked(&r, "forge", "x", json!({}), &[]), "a call with no caller meets only global rules");
        assert!(blocked(&r, "forge", "x", json!({}), &[b, a]), "when the caller is one of several, any fit counts");
        assert!(r.add(scoped("deny", json!({"server": "x"}), "project", ""), T0).is_err(), "a scope needs its value");
        r.add(rule("deny", json!({"server": "slack"})), T0).unwrap();
        assert!(blocked(&r, "slack", "x", json!({}), &[]), "global applies to everybody");
    }

    #[test]
    fn a_rule_expires_and_goes_at_the_next_write() {
        let r = Rules::open(&tmp("exp"));
        let mut i = rule("deny", json!({"server": "forge"}));
        i.expires_in_s = Some(60);
        r.add(i, T0).unwrap();
        assert!(r.check(T0 + 59, "forge", "x", &json!({}), &[]).is_err());
        assert!(r.check(T0 + 60, "forge", "x", &json!({}), &[]).is_ok(), "past its time it does not apply");
        assert_eq!(r.json(T0 + 61)["rules"][0]["active"], false, "and is shown as expired");
        r.add(rule("deny", json!({"server": "mem0"})), T0 + 100).unwrap();
        assert_eq!(r.json(T0 + 100)["rules"].as_array().unwrap().len(), 1, "an expired rule is dropped when the file is written");
        let mut neg = rule("deny", json!({"server": "x"}));
        neg.expires_in_s = Some(-5);
        assert!(r.add(neg, T0).is_err());
    }

    #[test]
    fn the_first_deny_wins_and_the_refusal_names_the_rule_and_its_note() {
        let r = Rules::open(&tmp("first"));
        let a = r.add(rule("deny", json!({"server": "forge"})), T0).unwrap();
        let mut second = rule("deny", json!({"tool": "forge.change"}));
        second.note = "second".into();
        let b = r.add(second, T0).unwrap();
        let e = r.check(T0, "forge", "change", &json!({}), &[]).unwrap_err();
        assert_eq!((e.rule.as_str(), e.effect), (a.id.as_str(), Some(Effect::Deny)));
        assert!(e.text.contains(&a.id) && e.text.contains("test") && !e.text.contains(&b.id), "{}", e.text);
        assert!(is_refusal(&e.text));
        r.add(rule("allow", json!({"server": "forge"})), T0).unwrap();
        assert!(r.check(T0, "forge", "change", &json!({}), &[]).is_err(), "an allow never beats a deny");
    }

    #[test]
    fn a_refusal_carries_no_argument_values() {
        let r = Rules::open(&tmp("noargs"));
        r.add(rule("deny", json!({"server": "forge", "arg_match": {"action": "push"}})), T0).unwrap();
        let secret = ["hunter", "2"].concat();
        let e = r.check(T0, "forge", "change", &json!({"action": "push", "note": secret}), &[]).unwrap_err();
        assert!(!e.text.contains(&secret), "{}", e.text);
    }

    #[test]
    fn a_bash_pattern_looks_at_the_code_of_a_bash_run_only() {
        let r = Rules::open(&tmp("bash"));
        r.add(rule("deny", json!({"bash_pattern": "git\\s+push\\s+.*--force"})), T0).unwrap();
        let run = |lang: Option<&str>, code: &str| {
            let mut a = json!({"code": code});
            if let Some(l) = lang {
                a["lang"] = json!(l);
            }
            r.check(T0, "codemode", "run", &a, &[]).is_err()
        };
        assert!(run(Some("bash"), "cd x && git push origin main --force"));
        assert!(run(None, "git push --force"), "bash is the default language");
        assert!(!run(Some("bash"), "git push origin main"));
        assert!(!run(Some("ts"), "// git push --force"), "TypeScript is not a bash command");
        let save = json!({"action": "save", "name": "p", "lang": "bash", "code": "git push -f --force"});
        assert!(r.check(T0, "codemode", "snippet", &save, &[]).is_err(), "a snippet is checked when it is saved");
        assert!(r.check(T0, "codemode", "run", &json!({"snippet": "p"}), &[]).is_ok(), "a run by name carries no code: a filter, not a wall");
        assert!(r.check(T0, "forge", "change", &json!({"code": "git push --force"}), &[]).is_ok(), "only codemode has code");
        assert!(r.add(rule("deny", json!({"bash_pattern": "("})), T0).is_err());
        assert!(r.add(rule("deny", json!({"bash_pattern": "a".repeat(400)})), T0).is_err());
    }

    #[test]
    fn an_adapter_rule_matches_a_ts_run_that_names_the_adapter() {
        let r = Rules::open(&tmp("adapter"));
        r.add(rule("deny", json!({"adapter": "slack"})), T0).unwrap();
        let ts = |code: &str| r.check(T0, "codemode", "run", &json!({"lang": "ts", "code": code}), &[]).is_err();
        assert!(ts("await adapters.slack.post({text: 'x'})"));
        assert!(ts("await adapters [ \"slack\" ].post()"));
        assert!(ts("adapters['slack'].list()"));
        assert!(!ts("await adapters.slackish.post()"), "the whole name");
        assert!(!ts("await adapters.gmail.search()"));
        assert!(!r.check(T0, "codemode", "run", &json!({"lang": "bash", "code": "adapters.slack"}), &[]).is_err(), "adapters live in TypeScript runs");
    }

    #[test]
    fn ask_makes_one_pending_entry_per_distinct_call() {
        let r = Rules::open(&tmp("ask"));
        let a = r.add(rule("ask", json!({"server": "forge"})), T0).unwrap();
        let w = who("s-1", "mxp", "");
        let e = r.check(T0, "forge", "change", &json!({"action": "push"}), std::slice::from_ref(&w)).unwrap_err();
        assert_eq!(e.effect, Some(Effect::Ask));
        assert!(e.text.contains(&a.id) && e.text.contains("dashboard") && e.text.contains("once"), "{}", e.text);
        assert!(is_refusal(&e.text));
        for _ in 0..3 {
            let _ = r.check(T0 + 1, "forge", "change", &json!({"action": "push"}), std::slice::from_ref(&w));
        }
        let p = r.json(T0 + 2)["pending"].clone();
        assert_eq!(p.as_array().unwrap().len(), 1, "four identical calls, one entry: {p}");
        assert_eq!(p[0]["count"], 4);
        assert_eq!((p[0]["tool"].as_str(), p[0]["session"].as_str(), p[0]["project"].as_str()), (Some("forge.change"), Some("s-1"), Some("mxp")));
        let _ = r.check(T0, "forge", "change", &json!({"action": "commit"}), std::slice::from_ref(&w));
        let _ = r.check(T0, "forge", "change", &json!({"action": "push"}), &[who("s-2", "mxp", "")]);
        assert_eq!(r.json(T0)["pending"].as_array().unwrap().len(), 3, "other arguments or another session are other entries");
        assert!(r.check(T0, "graphify", "find", &json!({}), &[w]).is_ok(), "ask touches only what it targets");
    }

    #[test]
    fn approving_once_lets_one_call_through_then_asks_again() {
        let r = Rules::open(&tmp("once"));
        r.add(rule("ask", json!({"server": "forge"})), T0).unwrap();
        let w = [who("s-1", "mxp", "")];
        let call = json!({"action": "push"});
        let _ = r.check(T0, "forge", "change", &call, &w);
        let pid = r.json(T0)["pending"][0]["id"].as_str().unwrap().to_string();
        let allow = r.approve(&pid, "once", T0 + 5).unwrap();
        assert_eq!((allow.effect, allow.once, allow.expires), (Effect::Allow, true, Some(T0 + 5 + APPROVE_TTL_S)));
        assert_eq!(r.json(T0 + 5)["pending"].as_array().unwrap().len(), 0, "the entry is answered");
        assert!(r.check(T0 + 6, "forge", "change", &json!({"action": "push", "x": 1}), &w).is_err(), "other arguments were not allowed");
        assert!(r.check(T0 + 7, "forge", "change", &call, &[who("s-2", "mxp", "")]).is_err(), "another session was not allowed");
        assert!(r.check(T0 + 8, "forge", "change", &call, &w).is_ok(), "the approved call goes through");
        assert!(r.check(T0 + 9, "forge", "change", &call, &w).is_err(), "and only once");
        assert_eq!(r.json(T0 + 9)["pending"].as_array().unwrap().iter().filter(|p| p["session"] == "s-1").count(), 2, "the repeat is pending again (plus the other arguments)");
        assert!(r.approve(&pid, "once", T0).is_err(), "an answered entry cannot be answered twice");
    }

    #[test]
    fn approving_for_the_session_lasts_ten_minutes_and_never_beats_a_deny() {
        let r = Rules::open(&tmp("session"));
        r.add(rule("ask", json!({"tool": "forge.change"})), T0).unwrap();
        let w = [who("s-1", "mxp", "")];
        let _ = r.check(T0, "forge", "change", &json!({"a": 1}), &w);
        let pid = r.json(T0)["pending"][0]["id"].as_str().unwrap().to_string();
        let allow = r.approve(&pid, "session", T0).unwrap();
        assert_eq!((allow.scope.kind, allow.scope.value.as_str(), allow.once), (ScopeKind::Session, "s-1", false));
        for i in 0..3 {
            assert!(r.check(T0 + 10 + i, "forge", "change", &json!({"other": i}), &w).is_ok(), "any arguments of this tool, many times");
        }
        assert!(r.check(T0 + 10, "forge", "change", &json!({}), &[who("s-2", "mxp", "")]).is_err(), "not another session");
        assert!(r.check(T0 + APPROVE_TTL_S, "forge", "change", &json!({}), &w).is_err(), "after ten minutes it is asked again");
        let d = Rules::open(&tmp("session2"));
        d.add(rule("ask", json!({"server": "forge"})), T0).unwrap();
        let _ = d.check(T0, "forge", "change", &json!({}), &w);
        let pid = d.json(T0)["pending"][0]["id"].as_str().unwrap().to_string();
        d.approve(&pid, "session", T0).unwrap();
        d.add(rule("deny", json!({"server": "forge"})), T0).unwrap();
        assert!(d.check(T0 + 1, "forge", "change", &json!({}), &w).is_err());
        let anon = Rules::open(&tmp("session3"));
        anon.add(rule("ask", json!({"server": "forge"})), T0).unwrap();
        let _ = anon.check(T0, "forge", "change", &json!({}), &[]);
        let pid = anon.json(T0)["pending"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(anon.json(T0)["pending"][0]["can_session"], false);
        assert!(anon.approve(&pid, "session", T0).is_err(), "a call without a session or agent id can only be allowed once");
        assert!(anon.approve(&pid, "forever", T0).is_err());
        assert!(anon.approve(&pid, "once", T0).is_ok());
    }

    #[test]
    fn dismissing_a_pending_call_forgets_it() {
        let r = Rules::open(&tmp("dismiss"));
        r.add(rule("ask", json!({"server": "forge"})), T0).unwrap();
        let _ = r.check(T0, "forge", "x", &json!({}), &[]);
        let pid = r.json(T0)["pending"][0]["id"].as_str().unwrap().to_string();
        r.dismiss(&pid).unwrap();
        assert!(r.json(T0)["pending"].as_array().unwrap().is_empty());
        assert!(r.dismiss(&pid).is_err());
        assert!(r.json(T0 + PENDING_KEEP_S + 1)["pending"].as_array().unwrap().is_empty(), "a stale entry is not shown");
    }

    #[test]
    fn the_file_is_private_versioned_backed_up_and_survives_a_restart() {
        let d = tmp("file");
        let r = Rules::open(&d);
        let f = d.join("rules.json");
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600, "the file exists from the start, so a sandbox mask can bind it");
        let a = r.add(rule("deny", json!({"server": "forge"})), T0).unwrap();
        let b = r.add(rule("ask", json!({"server": "mem0"})), T0).unwrap();
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(d.join("rules.json.1")).unwrap().permissions().mode() & 0o777, 0o600);
        let now: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        let prev: Value = serde_json::from_str(&std::fs::read_to_string(d.join("rules.json.1")).unwrap()).unwrap();
        assert_eq!((now["version"].as_u64(), now["rules"].as_array().map(Vec::len)), (Some(3), Some(2)), "the counter rose with each write: {now}");
        assert_eq!((prev["version"].as_u64(), prev["rules"].as_array().map(Vec::len)), (Some(2), Some(1)), "the backup is the write before");
        assert!(!std::fs::read_dir(&d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".tmp")), "no temp file left");
        r.delete(&a.id, T0).unwrap();
        drop(r);
        let again = Rules::open(&d);
        assert_eq!(again.json(T0)["rules"][0]["id"], b.id.as_str());
        assert_eq!(again.json(T0)["version"], 4);
        assert!(again.check(T0, "mem0", "x", &json!({}), &[]).is_err(), "the rule is in force after a restart");
        assert!(again.check(T0, "forge", "x", &json!({}), &[]).is_ok(), "and the deleted one is gone");
        assert!(again.delete(&a.id, T0).is_err());
    }

    #[test]
    fn a_file_that_does_not_parse_fails_closed_and_can_be_reset() {
        for (n, text) in [("junk", "not json"), ("badrule", r#"{"version":1,"rules":[{"id":"x","effect":"deny","target":{},"created":1}]}"#), ("badre", r#"{"version":1,"rules":[{"id":"x","effect":"deny","target":{"bash_pattern":"("},"created":1}]}"#), ("nover", r#"{"rules":[]}"#)] {
            let d = tmp(n);
            std::fs::write(d.join("rules.json"), text).unwrap();
            let r = Rules::open(&d);
            let e = r.check(T0, "forge", "repo", &json!({}), &[]).unwrap_err();
            assert!(e.text.contains("unreadable") && e.text.contains("dashboard") && is_refusal(&e.text), "{n}: {}", e.text);
            assert!(r.json(T0)["broken"].as_str().is_some(), "{n}");
            assert!(r.add(rule("deny", json!({"server": "x"})), T0).is_err(), "{n}: no write on top of a broken file");
            assert_eq!(std::fs::read_to_string(d.join("rules.json")).unwrap(), text, "{n}: the broken file is not overwritten");
            r.reset(T0 + 7).unwrap();
            assert!(r.check(T0, "forge", "repo", &json!({}), &[]).is_ok(), "{n}: after the reset calls go on");
            assert_eq!(std::fs::read_to_string(d.join(format!("rules.json.bad-{}", T0 + 7))).unwrap(), text, "{n}: moved aside, not deleted");
            assert!(r.add(rule("deny", json!({"server": "x"})), T0).is_ok());
            assert!(r.reset(T0).is_err(), "a readable list needs no reset");
        }
    }

    #[test]
    fn a_missing_file_with_a_backup_is_read_from_the_backup() {
        let d = tmp("recover");
        let r = Rules::open(&d);
        r.add(rule("deny", json!({"server": "forge"})), T0).unwrap();
        drop(r);
        std::fs::rename(d.join("rules.json"), d.join("rules.json.1")).unwrap();
        let again = Rules::open(&d);
        assert_eq!(again.json(T0)["recovered"], true);
        assert!(again.check(T0, "forge", "x", &json!({}), &[]).is_err(), "a crash between the two moves must not drop a rule");
        assert!(d.join("rules.json").is_file(), "and the file is written again");
    }

    #[test]
    fn a_bad_rule_is_refused_with_a_reason() {
        let r = Rules::open(&tmp("bad"));
        for (what, i) in [
            ("no effect", serde_json::from_value::<RuleIn>(json!({"target": {"server": "x"}})).unwrap()),
            ("no target", rule("deny", json!({}))),
            ("bad name", rule("deny", json!({"server": "a b"}))),
            ("long name", rule("deny", json!({"server": "a".repeat(61)}))),
            ("global with value", scoped("deny", json!({"server": "x"}), "global", "x")),
        ] {
            assert!(r.add(i, T0).is_err(), "{what}");
        }
        assert!(serde_json::from_value::<RuleIn>(json!({"effect": "maybe", "target": {"server": "x"}})).is_err());
        assert!(serde_json::from_value::<RuleIn>(json!({"effect": "deny", "target": {"server": "x"}, "id": "mine"})).is_err(), "a caller does not choose the id");
        let n = r.add(rule("deny", json!({"server": "x"})), T0).unwrap();
        assert_eq!(n.id.len(), 36);
        assert_eq!(r.json(T0)["rules"].as_array().unwrap().len(), 1);
    }
}
