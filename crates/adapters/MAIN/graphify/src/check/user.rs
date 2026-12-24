//! `.graphify/rules.toml` in the project and `~/.config/graphify/rules.toml`: your own rules, switches for the
//! built-in ones, and the size limits. A problem in the file is one line in the output (file, line, what), and
//! the rule it belongs to is skipped; the rest still runs.
//!
//! ```toml
//! disable = ["rs-unwrap", "untested-public"]      # built-in ids to switch off
//! [severity]
//! rs-todo = "error"                               # change a built-in's severity
//! [limits]
//! max_fn_lines = 200
//! max_complexity = 40
//! [[rule]]
//! id = "no-println"
//! language = "rust"
//! query = '(macro_invocation macro: (identifier) @m (#eq? @m "println")) @hit'
//! message = "use tracing, not println"
//! severity = "warn"
//! [[rule]]
//! id = "no-system"
//! language = ["c", "cpp"]
//! deny_call = ["system", "popen"]                 # shortcut for a query that matches calls by name
//! message = "shell out through execve"
//! ```

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use tree_sitter::Query;

use super::{Kind, Limits, Meta, Plan, RuleSet, Sev};
use crate::extract::Lang;

pub struct UserRule {
    pub id: String,
    pub langs: Vec<Lang>,
    pub query: String,
    pub msg: String,
    pub sev: Sev,
    /// where the `[[rule]]` header is, for the error line
    pub label: String,
}

#[derive(Default)]
pub struct Config {
    pub disable: HashSet<String>,
    pub severity: HashMap<String, Sev>,
    pub limits: Option<Limits>,
    pub rules: Vec<UserRule>,
}

const MAX_FILE: u64 = 256 * 1024;
const KEYS: &[&str] = &["id", "language", "query", "deny_call", "message", "severity"];
const TOP: &[&str] = &["disable", "severity", "limits", "rule"];

fn config_files(root: &Path, global: bool) -> Vec<(PathBuf, String)> {
    let mut v = Vec::new();
    let home = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    if let Some(h) = home.filter(|_| global) {
        v.push((h.join("graphify/rules.toml"), "~/.config/graphify/rules.toml".to_string()));
    }
    v.push((root.join(".graphify/rules.toml"), ".graphify/rules.toml".to_string()));
    v
}

pub fn load(root: &Path, global: bool, warnings: &mut Vec<String>) -> Config {
    let mut cfg = Config::default();
    for (p, label) in config_files(root, global) {
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        if !meta.is_file() {
            continue;
        }
        if meta.len() > MAX_FILE {
            warnings.push(format!("{label}: larger than {} KB, skipped", MAX_FILE / 1024));
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else {
            warnings.push(format!("{label}: not readable as UTF-8 text, skipped"));
            continue;
        };
        parse(&text, &label, &mut cfg, warnings);
    }
    cfg
}

fn line_at(text: &str, byte: usize) -> usize {
    text.as_bytes()[..byte.min(text.len())].iter().filter(|&&b| b == b'\n').count() + 1
}

/// the line of the n-th `[[rule]]` header
fn header_line(text: &str, n: usize) -> usize {
    text.lines().enumerate().filter(|(_, l)| l.trim() == "[[rule]]").nth(n).map(|(i, _)| i + 1).unwrap_or(1)
}

pub fn parse(text: &str, label: &str, cfg: &mut Config, warnings: &mut Vec<String>) {
    let table: toml::Table = match toml::from_str(text) {
        Ok(t) => t,
        Err(e) => {
            let line = e.span().map(|s| line_at(text, s.start)).unwrap_or(1);
            warnings.push(format!("{label}:{line}: {}; the whole file is skipped", e.message().lines().next().unwrap_or("syntax error")));
            return;
        }
    };
    for k in table.keys() {
        if !TOP.contains(&k.as_str()) {
            warnings.push(format!("{label}: unknown key '{k}' (expected one of {})", TOP.join(", ")));
        }
    }
    if let Some(d) = table.get("disable") {
        match d.as_array() {
            Some(a) => cfg.disable.extend(a.iter().filter_map(|x| x.as_str()).map(str::to_string)),
            None => warnings.push(format!("{label}: `disable` must be a list of rule ids")),
        }
    }
    if let Some(s) = table.get("severity").and_then(|s| s.as_table()) {
        for (id, v) in s {
            match v.as_str().and_then(Sev::parse) {
                Some(sev) => {
                    cfg.severity.insert(id.clone(), sev);
                }
                None => warnings.push(format!("{label}: severity of '{id}' must be error, warn or info")),
            }
        }
    }
    if let Some(l) = table.get("limits").and_then(|l| l.as_table()) {
        let mut lim = cfg.limits.unwrap_or_default();
        for (k, v) in l {
            match (k.as_str(), v.as_integer().filter(|n| *n > 0 && *n < 1_000_000)) {
                ("max_fn_lines", Some(n)) => lim.max_fn_lines = n as u32,
                ("max_complexity", Some(n)) => lim.max_complexity = n as u32,
                _ => warnings.push(format!("{label}: [limits] '{k}' is not max_fn_lines or max_complexity, or not a positive number")),
            }
        }
        cfg.limits = Some(lim);
    }
    let Some(rules) = table.get("rule") else { return };
    let Some(rules) = rules.as_array() else {
        warnings.push(format!("{label}: `rule` must be written as [[rule]] tables"));
        return;
    };
    for (n, r) in rules.iter().enumerate() {
        let at = format!("{label}:{}", header_line(text, n));
        match one_rule(r, &at) {
            Ok(rule) => {
                // a project rule replaces a global one with the same id
                cfg.rules.retain(|x| x.id != rule.id);
                cfg.rules.push(rule);
            }
            Err(e) => warnings.push(format!("{at}: {e}; rule skipped")),
        }
    }
}

fn one_rule(r: &toml::Value, at: &str) -> Result<UserRule, String> {
    let t = r.as_table().ok_or("a rule must be a table")?;
    for k in t.keys() {
        if !KEYS.contains(&k.as_str()) {
            return Err(format!("unknown key '{k}' (expected {})", KEYS.join(", ")));
        }
    }
    let id = t.get("id").and_then(|v| v.as_str()).ok_or("missing `id`")?.trim().to_string();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err(format!("id '{id}' may use letters, digits, - _ . only"));
    }
    let names: Vec<String> = match t.get("language").ok_or("missing `language`")? {
        toml::Value::String(s) => vec![s.clone()],
        toml::Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(str::to_string).collect(),
        _ => return Err("`language` is a name or a list of names".into()),
    };
    if names.is_empty() {
        return Err("`language` is empty".into());
    }
    let mut langs = Vec::new();
    for n in &names {
        let l = Lang::from_name(n).ok_or_else(|| format!("unknown language '{n}' (names are as in `map` overview: rust, python, c, cpp, js, ts, bash ...)"))?;
        if l.ts().is_none() {
            return Err(format!("'{n}' is parsed by hand, no tree-sitter grammar to query"));
        }
        langs.push(l);
    }
    let sev = match t.get("severity") {
        None => Sev::Warn,
        Some(v) => v.as_str().and_then(Sev::parse).ok_or("severity is error, warn or info")?,
    };
    let msg = t.get("message").and_then(|v| v.as_str()).map(str::to_string).unwrap_or_else(|| format!("matches rule {id}"));
    let query = match (t.get("query"), t.get("deny_call")) {
        (Some(q), None) => q.as_str().ok_or("`query` must be a string")?.to_string(),
        (None, Some(d)) => {
            let names: Vec<String> = d.as_array().ok_or("`deny_call` is a list of names")?.iter().filter_map(|x| x.as_str()).map(str::to_string).collect();
            if names.is_empty() {
                return Err("`deny_call` is empty".into());
            }
            deny_call_query(&langs, &names)?
        }
        (Some(_), Some(_)) => return Err("use `query` or `deny_call`, not both".into()),
        (None, None) => return Err("needs `query` (a tree-sitter query with a @hit capture) or `deny_call` (a list of function names)".into()),
    };
    Ok(UserRule { id, langs, query, msg, sev, label: at.to_string() })
}

/// the query `deny_call` stands for; one text for every language that has the same call shape, so a list of
/// several languages must all be in one family
fn deny_call_query(langs: &[Lang], names: &[String]) -> Result<String, String> {
    for n in names {
        if n.is_empty() || !n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '!' | '$' | '.' | ':')) {
            return Err(format!("deny_call name '{n}' may use letters, digits, _, . and :: , and a trailing ! for a macro"));
        }
    }
    let family = |l: Lang| match l {
        Lang::C | Lang::Cuda | Lang::Objc => 0,
        Lang::Cpp => 1,
        Lang::Rust => 2,
        Lang::Python => 3,
        Lang::Js | Lang::Ts | Lang::Tsx => 4,
        Lang::Go => 5,
        Lang::Java => 6,
        Lang::Bash => 7,
        Lang::Ruby => 8,
        Lang::Php => 9,
        Lang::Cs => 10,
        _ => -1,
    };
    let f = family(langs[0]);
    if f < 0 || langs.iter().any(|l| family(*l) != f) {
        return Err("deny_call works for c, cpp, rust, python, js/ts, go, java, bash, ruby, php, csharp, one family per rule; write a `query` for other languages".into());
    }
    // `name` is a plain call, `.name` a method call, `a.b` or `a::b` the whole called expression, `name!` a Rust macro
    let method: Vec<String> = names.iter().filter_map(|n| n.strip_prefix('.')).map(|n| format!("\"{n}\"")).collect();
    let qualified: Vec<String> = names.iter().filter(|n| !n.ends_with('!') && !n.starts_with('.') && (n.contains('.') || n.contains(':'))).map(|n| format!("\"{n}\"")).collect();
    let plain: Vec<String> = names.iter().filter(|n| !n.ends_with('!') && !n.contains('.') && !n.contains(':')).map(|n| format!("\"{n}\"")).collect();
    let macros: Vec<String> = names.iter().filter_map(|n| n.strip_suffix('!')).map(|n| format!("\"{n}\"")).collect();
    let mut q = String::new();
    if !plain.is_empty() {
        let list = plain.join(" ");
        q += &match f {
            0..=2 | 4 | 5 => format!("(call_expression function: (identifier) @name (#any-of? @name {list})) @hit\n"),
            3 => format!("(call function: (identifier) @name (#any-of? @name {list})) @hit\n"),
            6 => format!("(method_invocation name: (identifier) @name (#any-of? @name {list})) @hit\n"),
            7 => format!("(command name: (command_name (word) @name) (#any-of? @name {list})) @hit\n"),
            8 => format!("(call method: (identifier) @name (#any-of? @name {list})) @hit\n"),
            9 => format!("(function_call_expression function: (name) @name (#any-of? @name {list})) @hit\n"),
            _ => format!("(invocation_expression function: [(identifier) @name (member_access_expression name: (identifier) @name)] (#any-of? @name {list})) @hit\n"),
        };
    }
    if !method.is_empty() {
        let list = method.join(" ");
        q += &match f {
            1 | 2 => format!("(call_expression function: (field_expression field: (field_identifier) @name) (#any-of? @name {list})) @hit\n"),
            3 => format!("(call function: (attribute attribute: (identifier) @name) (#any-of? @name {list})) @hit\n"),
            4 => format!("(call_expression function: (member_expression property: (property_identifier) @name) (#any-of? @name {list})) @hit\n"),
            5 => format!("(call_expression function: (selector_expression field: (field_identifier) @name) (#any-of? @name {list})) @hit\n"),
            _ => return Err("a method name (.name) works for cpp, rust, python, js/ts and go; write a `query` for other languages".into()),
        };
    }
    if !qualified.is_empty() {
        // `std::process::exit`, `os.system`: compared with the whole text of the called expression
        let call = match f {
            0..=2 | 4 | 5 => "call_expression",
            3 => "call",
            _ => return Err("a qualified name (with . or ::) works for c, cpp, rust, python, js/ts and go; for other languages write a `query`".into()),
        };
        q += &format!("({call} function: (_) @name (#any-of? @name {})) @hit\n", qualified.join(" "));
    }
    if !macros.is_empty() {
        if f != 2 {
            return Err("a name ending in ! is a Rust macro; use it with language = \"rust\"".into());
        }
        q += &format!("(macro_invocation macro: [(identifier) @name (scoped_identifier name: (identifier) @name)] (#any-of? @name {})) @hit\n", macros.join(" "));
    }
    Ok(q)
}

/// compile each user rule for each of its languages; one that does not compile is a warning and nothing else
pub fn add_rules(rs: &mut RuleSet, rules: Vec<UserRule>) {
    for r in rules {
        if rs.metas.iter().any(|m| m.id == r.id) {
            rs.warnings.push(format!("{}: id '{}' is a built-in rule; pick another id, or list it under `disable`; rule skipped", r.label, r.id));
            continue;
        }
        let mut compiled: Vec<(&'static str, Query)> = Vec::new();
        let mut bad: Option<String> = None;
        for &l in &r.langs {
            let ts = l.ts().expect("checked when the rule was read");
            match Query::new(&ts, &r.query) {
                Ok(q) if q.capture_names().is_empty() => {
                    bad = Some("the query has no capture: name the node to report @hit".into());
                }
                Ok(q) => compiled.push((l.name(), q)),
                Err(e) => bad = Some(format!("query for {}: {} at {}:{}", l.name(), e.message, e.row + 1, e.column + 1)),
            }
            if bad.is_some() {
                break;
            }
        }
        if let Some(b) = bad {
            rs.warnings.push(format!("{}: rule '{}': {b}; rule skipped", r.label, r.id));
            continue;
        }
        let idx = rs.metas.len();
        rs.metas.push(Meta { id: r.id.clone(), sev: r.sev, msg: r.msg.clone(), refs: String::new(), langs: r.langs.iter().map(|l| l.name()).collect::<Vec<_>>().join(","), origin: "user", fam: "" });
        for (name, q) in compiled {
            let hit = q.capture_index_for_name("hit").unwrap_or(0);
            rs.plans.entry(name).or_default().push(Plan { rule: idx, kind: Kind::Query { q, hit, filter: None } });
        }
    }
}
