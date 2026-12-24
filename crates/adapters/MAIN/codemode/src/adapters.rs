//! Adapters, host side: the registry of `adapters/<id>/` (manifest and TypeScript embedded in the binary), the checks of
//! the manifests, the files a run gets (only the adapters its code names) and the bridge op `omni.adapters`.
//!
//! The HTTP side of an adapter (keys, curl on stdin, host and path allowlists, OAuth refresh, the write guard, scrubbing)
//! is `omni::http`, the same code that serves the model providers; an adapter row is its manifest plus `name = id`.

use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

use serde_json::{Value, json};

use crate::omni::Cfg;

pub struct Adapter {
    pub id: &'static str,
    pub manifest: Value,
    ts: &'static str,
    /// Files next to adapter.ts (data), written with it.
    files: &'static [(&'static str, &'static str)],
}

macro_rules! ad {
    ($id:literal $(, $f:literal)*) => {
        (
            $id,
            include_str!(concat!("../adapters/", $id, "/adapter.json")),
            include_str!(concat!("../adapters/", $id, "/adapter.ts")),
            &[$(($f, include_str!(concat!("../adapters/", $id, "/", $f)))),*] as &[(&str, &str)],
        )
    };
}

type Raw = (&'static str, &'static str, &'static str, &'static [(&'static str, &'static str)]);
const RAW: &[Raw] = &[
    ad!("brave"), ad!("coderabbit"), ad!("context7"), ad!("ddg"), ad!("deepwiki"), ad!("digitalocean"), ad!("gcal"), ad!("gdocs"), ad!("gdrive"), ad!("gmail"), ad!("gsheets"), ad!("hetzner"), ad!("hosting"), ad!("jev"),
    ad!("license", "spdx.json"), ad!("linode"), ad!("models", "providers.json"), ad!("mscal"), ad!("notion"), ad!("obsidian"), ad!("onedrive"), ad!("outlook"), ad!("searxng"), ad!("slack"), ad!("vultr"), ad!("websearch"),
];

/// Written for every run that names an adapter: the shared transport and `adapters.list()`.
const ALWAYS: &[(&str, &str)] = &[("core.ts", include_str!("../adapters/core.ts")), ("list.ts", include_str!("../adapters/list.ts"))];
/// Written when a selected adapter lists the name in its manifest `shared`.
const SHARED: &[(&str, &str)] = &[("web.ts", include_str!("../adapters/web.ts")), ("privacy.ts", include_str!("../adapters/privacy.ts")), ("svc.ts", include_str!("../adapters/svc.ts"))];
const MOD: &str = include_str!("../adapters/mod.ts");

pub fn all() -> &'static Vec<Adapter> {
    static A: OnceLock<Vec<Adapter>> = OnceLock::new();
    A.get_or_init(|| {
        let list: Vec<Adapter> = RAW
            .iter()
            .map(|(id, json, ts, files)| Adapter { id, manifest: serde_json::from_str(json).unwrap_or_else(|e| panic!("adapters/{id}/adapter.json: {e}")), ts, files })
            .collect();
        // the tests keep this empty; a user's own build that breaks a manifest says so once, on stderr
        for e in validate(&list, &crate::omni::provider_names()) {
            eprintln!("codemode: adapter manifest: {e}");
        }
        list
    })
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

/// The adapters that talk HTTP, as rows for `omni::http`: the manifest with `name` = id.
pub fn rows() -> &'static Vec<Value> {
    static R: OnceLock<Vec<Value>> = OnceLock::new();
    R.get_or_init(|| {
        all()
            .iter()
            .filter(|a| a.manifest["base"].is_string() || a.manifest["base_env"].is_string())
            .map(|a| {
                let mut r = a.manifest.clone();
                r["name"] = json!(a.id);
                r
            })
            .collect()
    })
}

/// Names of the environment variables an adapter reads (auth `*env` fields and `base_env`). Never a value.
pub fn key_names(m: &Value) -> Vec<String> {
    let mut v: Vec<String> = m["auth"].as_object().into_iter().flatten().filter(|(k, _)| k.ends_with("env")).filter_map(|(_, x)| x.as_str().map(String::from)).collect();
    if let Some(b) = m["base_env"].as_str() {
        v.push(b.to_string());
    }
    v
}

/// A link to the page where a key is created: https only, at most 200 characters, one token (no whitespace, control character or
/// backslash), a host, and no userinfo (`https://x.test@evil.test/` would open the part after the @).
pub fn key_url_ok(u: &str) -> bool {
    let Some(rest) = u.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    u.len() <= 200 && !host.is_empty() && !host.contains('@') && !u.contains('\\') && !u.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The manifest `key_url` (key name to URL) as the list shows it: only names the adapter reads and links that pass `key_url_ok`.
fn key_urls(m: &Value) -> Value {
    let names = key_names(m);
    Value::Object(m["key_url"].as_object().into_iter().flatten().filter(|(k, u)| names.contains(k) && u.as_str().is_some_and(key_url_ok)).map(|(k, u)| (k.clone(), u.clone())).collect())
}

/// Per key name of a manifest: `here` (typed in the dashboard, `keys.rs`), `host` (the environment or a key file of the host) or
/// `no`. Names only, never a value.
fn key_state(cfg: &Cfg, m: &Value) -> Value {
    Value::Object(key_names(m).into_iter().map(|n| (n.clone(), json!(crate::keys::state_of(&n, (cfg.key)(&n).is_some())))).collect())
}

/// The adapters a piece of code names as `adapters.ID` or `adapters["ID"]` (for the last-use time stamps).
pub fn named_in(code: &str) -> Vec<&'static str> {
    let ident = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    all()
        .iter()
        .filter(|a| {
            let dot = format!("adapters.{}", a.id);
            let dotted = code.match_indices(&dot).any(|(i, _)| !ident(code[i + dot.len()..].chars().next()));
            dotted || code.contains(&format!("adapters[\"{}\"]", a.id)) || code.contains(&format!("adapters['{}']", a.id))
        })
        .map(|a| a.id)
        .collect()
}

/// The op `omni.adapters`: every adapter, `keyed` when everything it needs on the host is set and it is switched on (a
/// switched-off adapter reads as unconfigured, so `hosting` and `websearch` skip it). `enabled` is the dashboard switch,
/// `key_set` the key alone. No key, no address.
pub fn info(cfg: &Cfg) -> Value {
    info_with(cfg, &crate::switch::off())
}

pub fn info_with(cfg: &Cfg, off: &std::collections::BTreeSet<String>) -> Value {
    let used = crate::switch::last_use();
    Value::Array(
        all()
            .iter()
            .map(|a| {
                let m = &a.manifest;
                let http = m["base"].is_string() || m["base_env"].is_string();
                let row = rows().iter().find(|r| s(r, "name") == a.id);
                let key_set = !http || row.is_some_and(|r| crate::omni::keyed(cfg, r));
                let enabled = !off.contains(a.id);
                json!({
                    "id": a.id, "about": m["about"], "kind": m["kind"], "hosts": m["hosts"], "keys": key_names(m), "key_url": key_urls(m), "key_state": key_state(cfg, m),
                    "keyed": key_set && enabled, "key_set": key_set, "enabled": enabled, "last_use": used.get(a.id),
                    "state": if !enabled { "switched off" } else if !key_set { "no key" } else { "ready" },
                    "writes": m["writes"], "uses": m.get("uses").cloned().unwrap_or(json!([])), "license": m["license"], "notes": s(m, "notes"),
                })
            })
            .collect(),
    )
}

/// Does this code use `adapters`? (loose: a false yes only writes a few small files)
pub fn mentioned(code: &str) -> bool {
    code.contains("adapters")
}

/// `adapters[` followed by anything but a quote picks the adapter at run time, so every adapter is needed.
fn dynamic(code: &str) -> bool {
    code.match_indices("adapters[").any(|(i, _)| !matches!(code[i + 9..].trim_start().chars().next(), Some('"' | '\'' | '`')))
}

/// The adapters a run needs: those whose id the code names, plus what they `uses`; all of them for a dynamic lookup or `all`.
/// Switched-off adapters (see `switch`) are not asked for; one that an enabled adapter `uses` is still written (the code
/// imports it) but is not in `mod.ts`, and the host refuses its HTTP calls.
#[cfg(test)]
pub fn select(code: &str, all_of_them: bool) -> Vec<&'static Adapter> {
    select_off(code, all_of_them, &crate::switch::off())
}

pub fn select_off(code: &str, all_of_them: bool, off: &std::collections::BTreeSet<String>) -> Vec<&'static Adapter> {
    let every = all();
    let named = all_of_them || dynamic(code);
    let mut want: HashSet<&str> = every.iter().filter(|a| !off.contains(a.id) && (named || code.contains(a.id))).map(|a| a.id).collect();
    loop {
        let more: Vec<&str> = every.iter().filter(|a| want.contains(a.id)).flat_map(|a| a.manifest["uses"].as_array().into_iter().flatten().filter_map(Value::as_str)).filter(|u| !want.contains(u)).collect();
        if more.is_empty() {
            break;
        }
        want.extend(more);
    }
    every.iter().filter(|a| want.contains(a.id)).collect()
}

/// `mod.ts` with only the selected adapters that are switched on.
fn mod_for(sel: &[&Adapter], off: &std::collections::BTreeSet<String>) -> String {
    let ids: HashSet<&str> = sel.iter().map(|a| a.id).filter(|id| !off.contains(*id)).collect();
    MOD.lines()
        .filter(|l| match l.strip_prefix("export * as ") {
            Some(r) => r.split_whitespace().next().is_some_and(|id| ids.contains(id)),
            None => true,
        })
        .map(|l| format!("{l}\n"))
        .collect()
}

/// Only the transport (`omniapi` imports it too).
pub fn write_core(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("core.ts"), ALWAYS[0].1)
}

/// The files of a run: the shared transport, `list.ts`, a `mod.ts` of the selected adapters and each of them with its data.
pub fn write_lib(dir: &Path, code: &str, all_of_them: bool) -> std::io::Result<()> {
    write_lib_off(dir, code, all_of_them, &crate::switch::off())
}

pub fn write_lib_off(dir: &Path, code: &str, all_of_them: bool, off: &std::collections::BTreeSet<String>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (n, t) in ALWAYS {
        std::fs::write(dir.join(n), t)?;
    }
    let sel = select_off(code, all_of_them, off);
    let shared: HashSet<&str> = sel.iter().flat_map(|a| a.manifest["shared"].as_array().into_iter().flatten().filter_map(Value::as_str)).collect();
    for (n, t) in SHARED.iter().filter(|(n, _)| shared.contains(n)) {
        std::fs::write(dir.join(n), t)?;
    }
    for a in &sel {
        let d = dir.join(a.id);
        std::fs::create_dir_all(&d)?;
        std::fs::write(d.join("adapter.ts"), a.ts)?;
        for (n, t) in a.files {
            std::fs::write(d.join(n), t)?;
        }
    }
    std::fs::write(dir.join("mod.ts"), mod_for(&sel, off))
}

/// What is wrong with the manifests (empty when all is well). `providers` are the names of the model-provider table.
pub fn validate(list: &[Adapter], providers: &[String]) -> Vec<String> {
    let mut e = Vec::new();
    let ids: HashSet<&str> = list.iter().map(|a| a.id).collect();
    let env_ok = |v: &str| v.len() > 2 && v.starts_with(|c: char| c.is_ascii_uppercase()) && v.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
    let host = |u: &str| crate::omni::host_of(u).map(String::from);
    for a in list {
        let (id, m) = (a.id, &a.manifest);
        let mut bad = |t: String| e.push(format!("{id}: {t}"));
        if m["id"] != json!(id) {
            bad(format!("manifest id is {}", m["id"]));
        }
        if !id.starts_with(|c: char| c.is_ascii_lowercase()) || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
            bad("id is a-z0-9".into());
        }
        if providers.iter().any(|p| p == id) {
            bad("id is also a name in providers.json".into());
        }
        let about = s(m, "about");
        if about.len() < 10 || about.len() > 260 {
            bad("about is 10 to 260 characters".into());
        }
        if s(m, "kind").is_empty() {
            bad("kind is missing".into());
        }
        if s(&m["license"], "spdx").is_empty() || s(&m["license"], "api_terms").len() < 3 {
            bad("license needs spdx and api_terms".into());
        }
        let hosts: Vec<&str> = m["hosts"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_else(|| {
            bad("hosts is not a list".into());
            vec![]
        });
        if !m["writes"].is_array() {
            bad("writes is not a list".into());
        }
        let http = m["base"].is_string() || m["base_env"].is_string();
        if let Some(b) = m["base"].as_str() {
            if !b.starts_with("https://") {
                bad("base is https".into());
            }
            if !host(b).is_some_and(|h| hosts.contains(&h.as_str())) {
                bad(format!("the host of base {b} is not in hosts"));
            }
        }
        if let Some(v) = m["base_env"].as_str() {
            if !env_ok(v) || m["base"].is_string() {
                bad("base_env is a variable name and excludes base".into());
            }
            if !hosts.contains(&format!("${v}").as_str()) {
                bad(format!("hosts needs \"${v}\""));
            }
        }
        if !http && !hosts.is_empty() {
            bad("hosts without a base".into());
        }
        if let Some(t) = m["auth"]["token_url"].as_str() {
            if !host(t).is_some_and(|h| hosts.contains(&h.as_str())) {
                bad("the host of token_url is not in hosts".into());
            }
        }
        if http && !matches!(s(&m["auth"], "t"), "none" | "bearer" | "header" | "query" | "basic" | "oauth") {
            bad("auth.t is none, bearer, header, query, basic or oauth".into());
        }
        for n in key_names(m) {
            if !env_ok(&n) {
                bad(format!("{n} is not a variable name"));
            }
        }
        if let Some(u) = m.get("key_url") {
            match u.as_object() {
                Some(map) if !map.is_empty() => {
                    let names = key_names(m);
                    for (k, v) in map {
                        if !names.contains(k) {
                            bad(format!("key_url names {k}, which this adapter does not read"));
                        }
                        if !v.as_str().is_some_and(key_url_ok) {
                            bad(format!("key_url of {k} is one https URL of at most 200 characters, no spaces, no userinfo"));
                        }
                    }
                }
                _ => bad("key_url is a map of key name to URL, not empty".into()),
            }
        }
        if m["auth"].get("optional").is_some() && (m["auth"]["optional"] != json!(true) || !matches!(s(&m["auth"], "t"), "bearer" | "header" | "query" | "basic")) {
            bad("auth.optional is true, and only for bearer, header, query or basic".into());
        }
        let writes = m["writes"].as_array().is_some_and(|w| !w.is_empty());
        if (writes && http || m["guard"] == json!(true)) && !(http && m["guard"] == json!(true)) {
            bad("a base with writes needs guard: true, and guard needs a base".into());
        }
        for p in m["read_post"].as_array().into_iter().flatten() {
            if !p.as_str().is_some_and(|p| p.starts_with('/')) {
                bad("read_post paths start with /".into());
            }
        }
        for u in m["uses"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !ids.contains(u) {
                bad(format!("uses {u}, which does not exist"));
            }
        }
        for n in m["shared"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !SHARED.iter().any(|(s, _)| *s == n) {
                bad(format!("shared file {n} is not embedded"));
            }
        }
        if let Some(f) = m["files"].as_array() {
            let mut want: Vec<&str> = std::iter::once("adapter.ts").chain(a.files.iter().map(|x| x.0)).collect();
            let mut got: Vec<&str> = f.iter().filter_map(Value::as_str).collect();
            want.sort();
            got.sort();
            if want != got {
                bad(format!("files {got:?} differ from the embedded {want:?}"));
            }
        }
        // a cycle in `uses`
        let (mut seen, mut stack) = (HashSet::new(), vec![id]);
        while let Some(x) = stack.pop() {
            for u in list.iter().find(|y| y.id == x).into_iter().flat_map(|y| y.manifest["uses"].as_array().into_iter().flatten().filter_map(Value::as_str)) {
                if u == id {
                    bad("uses itself through a cycle".into());
                } else if seen.insert(u) {
                    stack.push(u);
                }
            }
        }
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        crate::omni::provider_names()
    }

    #[test]
    fn the_registry_is_the_folder_and_mod_ts() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("adapters");
        let mut folders: Vec<String> = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).filter(|e| e.path().is_dir() && e.file_name() != "test").map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        folders.sort();
        let mut reg: Vec<String> = all().iter().map(|a| a.id.to_string()).collect();
        reg.sort();
        assert_eq!(folders, reg, "an adapter folder is not in RAW (or the other way round)");
        let mut in_mod: Vec<String> = MOD.lines().filter_map(|l| l.strip_prefix("export * as ")).filter_map(|r| r.split_whitespace().next()).map(String::from).collect();
        in_mod.sort();
        assert_eq!(in_mod, reg, "adapters/mod.ts and the registry differ");
        for a in all() {
            for f in ["adapter.test.ts", "adapter.json", "adapter.ts"] {
                assert!(dir.join(a.id).join(f).is_file(), "{}/{f}", a.id);
            }
        }
    }

    #[test]
    fn every_manifest_is_valid_and_ids_do_not_collide_with_providers() {
        assert_eq!(validate(all(), &names()), Vec::<String>::new());
        assert!(all().len() >= 17, "{}", all().len());
    }

    #[test]
    fn validate_names_the_problem() {
        let bad = |m: Value| {
            let a = Adapter { id: "x", manifest: m, ts: "", files: &[] };
            validate(&[a], &["groq".to_string()]).join(" | ")
        };
        let good = json!({"id": "x", "about": "a good about line", "kind": "k", "base": "https://api.x.test/v1", "auth": {"t": "bearer", "env": "X_KEY"}, "guard": true, "hosts": ["api.x.test"], "writes": ["send"], "license": {"spdx": "MIT", "api_terms": "https://x.test/terms"}});
        assert_eq!(bad(good.clone()), "");
        let mut m = good.clone();
        m["hosts"] = json!(["other.test"]);
        assert!(bad(m).contains("not in hosts"));
        let mut m = good.clone();
        m["guard"] = json!(false);
        assert!(bad(m).contains("guard"));
        let mut m = good.clone();
        m["base"] = json!("http://api.x.test/v1");
        assert!(bad(m).contains("https"));
        let mut m = good.clone();
        m["auth"]["env"] = json!("lower");
        assert!(bad(m).contains("variable name"));
        let mut m = good.clone();
        m["id"] = json!("y");
        assert!(bad(m).contains("manifest id"));
        let mut m = good.clone();
        m["uses"] = json!(["nope"]);
        assert!(bad(m).contains("does not exist"));
        let mut m = good.clone();
        m["license"] = json!({"spdx": "MIT"});
        assert!(bad(m).contains("license"));
        let mut m = good.clone();
        m["base_env"] = json!("X_URL");
        assert!(bad(m).contains("base_env"));
        // `optional` is a bool on a key that is sent (bearer, header, query, basic): not on `none` or `oauth`
        let mut m = good.clone();
        m["auth"]["optional"] = json!(true);
        assert_eq!(bad(m), "");
        let mut m = good.clone();
        m["auth"]["optional"] = json!("yes");
        assert!(bad(m).contains("optional"));
        let mut m = good.clone();
        m["auth"] = json!({"t": "none", "optional": true});
        assert!(bad(m).contains("optional"));
        let a = Adapter { id: "groq", manifest: json!({"id": "groq"}), ts: "", files: &[] };
        assert!(validate(&[a], &["groq".to_string()]).join("|").contains("also a name in providers.json"));
    }

    #[test]
    fn a_run_gets_only_the_adapters_its_code_names() {
        let ids = |code: &str| select(code, false).iter().map(|a| a.id).collect::<Vec<_>>();
        assert_eq!(ids("await adapters.gmail.search({})"), ["gmail"]);
        assert_eq!(ids("adapters.obsidian.read(); adapters.notion.read()"), ["notion", "obsidian"]);
        assert_eq!(ids("await adapters.list()"), Vec::<&str>::new());
        // `uses` come along, transitively
        assert_eq!(ids("adapters.hosting.servers()"), ["digitalocean", "hetzner", "hosting", "linode", "vultr"]);
        assert_eq!(ids("adapters.websearch.search()"), ["brave", "ddg", "searxng", "websearch"]);
        // a name chosen at run time needs all of them; a literal key does not
        assert_eq!(ids("adapters[name].search()").len(), all().len());
        assert_eq!(ids("adapters['gmail'].search()"), ["gmail"]);
        assert_eq!(select("", true).len(), all().len());
    }

    #[test]
    fn the_files_written_are_the_selection_and_nothing_else() {
        let d = std::env::temp_dir().join(format!("adapters-lib-{}", std::process::id()));
        write_lib(&d, "adapters.license.ask('MIT'); adapters.ddg.search()", false).unwrap();
        let mut got: Vec<String> = Vec::new();
        for e in walk(&d) {
            got.push(e.strip_prefix(&d).unwrap().to_string_lossy().into_owned());
        }
        got.sort();
        assert_eq!(got, ["core.ts", "ddg/adapter.ts", "license/adapter.ts", "license/spdx.json", "list.ts", "mod.ts", "web.ts"]);
        let m = std::fs::read_to_string(d.join("mod.ts")).unwrap();
        assert!(m.contains("export * as license") && m.contains("export * as ddg") && !m.contains("./gmail/") && m.contains("export { list }"), "{m}");
        let d2 = std::env::temp_dir().join(format!("adapters-lib2-{}", std::process::id()));
        write_lib(&d2, "adapters.list()", false).unwrap();
        assert!(!d2.join("web.ts").exists() && !d2.join("gmail").exists());
        write_core(&d2.join("again")).unwrap();
        assert!(d2.join("again/core.ts").is_file());
        // deepwiki brings its shared privacy.ts and no other adapter
        let d3 = std::env::temp_dir().join(format!("adapters-lib3-{}", std::process::id()));
        write_lib(&d3, "await adapters.deepwiki.ask('a/b', 'q')", false).unwrap();
        let mut got: Vec<String> = walk(&d3).iter().map(|e| e.strip_prefix(&d3).unwrap().to_string_lossy().into_owned()).collect();
        got.sort();
        assert_eq!(got, ["core.ts", "deepwiki/adapter.ts", "list.ts", "mod.ts", "privacy.ts"]);
        // context7 too, and its key is optional: the list says keyed with no key set
        let d4 = std::env::temp_dir().join(format!("adapters-lib4-{}", std::process::id()));
        write_lib(&d4, "await adapters.context7.docs('tokio', 'q')", false).unwrap();
        let mut got: Vec<String> = walk(&d4).iter().map(|e| e.strip_prefix(&d4).unwrap().to_string_lossy().into_owned()).collect();
        got.sort();
        assert_eq!(got, ["context7/adapter.ts", "core.ts", "list.ts", "mod.ts", "privacy.ts"]);
        let none = Cfg { fake: None, key: Box::new(|_| None) };
        let row = info(&none).as_array().unwrap().iter().find(|r| r["id"] == "context7").unwrap().clone();
        assert_eq!((row["keyed"].clone(), row["keys"].clone(), row["hosts"].clone()), (json!(true), json!(["CONTEXT7_API_KEY"]), json!(["context7.com"])));
        // models: its data table, the shared privacy.ts, and the web search adapters it uses; no keys of its own, no hosts of its own
        let d5 = std::env::temp_dir().join(format!("adapters-lib5-{}", std::process::id()));
        write_lib(&d5, "await adapters.models.ask('q')", false).unwrap();
        let mut got: Vec<String> = walk(&d5).iter().map(|e| e.strip_prefix(&d5).unwrap().to_string_lossy().into_owned()).collect();
        got.sort();
        assert_eq!(got, ["brave/adapter.ts", "core.ts", "ddg/adapter.ts", "list.ts", "mod.ts", "models/adapter.ts", "models/providers.json", "privacy.ts", "searxng/adapter.ts", "web.ts", "websearch/adapter.ts"]);
        let row = info(&none).as_array().unwrap().iter().find(|r| r["id"] == "models").unwrap().clone();
        assert_eq!((row["keyed"].clone(), row["keys"].clone(), row["hosts"].clone()), (json!(true), json!([]), json!([])));
    }

    #[test]
    fn the_service_adapters_bring_privacy_and_svc_and_name_their_hosts_and_keys() {
        let d = std::env::temp_dir().join(format!("adapters-svc-{}", std::process::id()));
        write_lib(&d, "await adapters.slack.search('q')", false).unwrap();
        let mut got: Vec<String> = walk(&d).iter().map(|e| e.strip_prefix(&d).unwrap().to_string_lossy().into_owned()).collect();
        got.sort();
        assert_eq!(got, ["core.ts", "list.ts", "mod.ts", "privacy.ts", "slack/adapter.ts", "svc.ts"]);
        let none = Cfg { fake: None, key: Box::new(|_| None) };
        let rows = info(&none);
        let hosts = |id: &str| rows.as_array().unwrap().iter().find(|r| r["id"] == id).unwrap()["hosts"].clone();
        assert_eq!(hosts("slack"), json!(["slack.com"]));
        assert_eq!(hosts("gsheets"), json!(["sheets.googleapis.com", "oauth2.googleapis.com"]));
        assert_eq!(hosts("onedrive"), json!(["graph.microsoft.com", "login.microsoftonline.com"]));
    }

    fn walk(d: &Path) -> Vec<std::path::PathBuf> {
        let mut o = Vec::new();
        for e in std::fs::read_dir(d).unwrap().flatten() {
            if e.path().is_dir() {
                o.extend(walk(&e.path()));
            } else {
                o.push(e.path());
            }
        }
        o
    }

    #[test]
    fn the_list_has_every_adapter_names_keys_and_never_values() {
        let secret = ["fake", "key", "0123456789abcdef"].join("-");
        let cfg = Cfg { fake: None, key: Box::new({ let s = secret.clone(); move |k| (k == "HCLOUD_TOKEN" || k == "SEARXNG_URL").then(|| s.clone()) }) };
        let v = info(&cfg);
        assert!(!v.to_string().contains(&secret), "a value is in the list");
        let rows = v.as_array().unwrap();
        assert_eq!(rows.len(), all().len());
        let by = |n: &str| rows.iter().find(|r| r["id"] == n).unwrap().clone();
        assert_eq!((by("hetzner")["keyed"].clone(), by("hetzner")["keys"].clone()), (json!(true), json!(["HCLOUD_TOKEN"])));
        assert_eq!(by("gmail")["keyed"], false);
        assert_eq!(by("gmail")["writes"], json!(["draft", "send"]));
        assert_eq!(by("obsidian")["keyed"], true, "no HTTP, nothing to set");
        assert_eq!(by("ddg")["keyed"], true, "no key");
        assert_eq!(by("searxng")["keyed"], true);
        assert_eq!(by("searxng")["keys"], json!(["SEARXNG_URL"]));
        assert_eq!(by("brave")["keyed"], false);
        assert!(by("gmail")["license"]["api_terms"].as_str().unwrap().starts_with("https://"));
    }

    fn problems(m: Value) -> String {
        validate(&[Adapter { id: "x", manifest: m, ts: "", files: &[] }], &["groq".to_string()]).join(" | ")
    }

    fn with_key_url(u: Value) -> Value {
        json!({"id": "x", "about": "a good about line", "kind": "k", "base": "https://api.x.test/v1", "auth": {"t": "bearer", "env": "X_KEY"}, "guard": true, "hosts": ["api.x.test"], "writes": ["send"], "license": {"spdx": "MIT", "api_terms": "https://x.test/terms"}, "key_url": u})
    }

    #[test]
    fn key_url_takes_https_only_and_names_a_key_of_the_adapter() {
        assert_eq!(problems(with_key_url(json!({"X_KEY": "https://x.test/keys?tab=api#new"}))), "");
        assert_eq!(problems(with_key_url(json!({"X_KEY": "https://x.test/@me"}))), "", "an @ in the path is not userinfo");
        let long = format!("https://x.test/{}", "a".repeat(200 - 15));
        assert_eq!(long.len(), 200);
        assert_eq!(problems(with_key_url(json!({"X_KEY": long}))), "", "200 characters is the limit and passes");
        let too_long = format!("https://x.test/{}", "a".repeat(200 - 14));
        assert_eq!(too_long.len(), 201);
        let refused = [
            ("http://x.test/keys", "http"),
            ("javascript:alert(1)", "javascript"),
            ("data:text/html,<b>x</b>", "data"),
            ("//x.test/keys", "no scheme"),
            ("HTTPS://x.test/keys", "upper case scheme"),
            ("https://user:pw@x.test/keys", "userinfo"),
            ("https://user@x.test/keys", "userinfo without password"),
            ("https://x.test/a b", "space"),
            ("https://x.test/a\tb", "tab"),
            ("https://x.test/a\nb", "newline"),
            ("https://x.test\\@evil.test/", "backslash"),
            ("https:///keys", "no host"),
            ("https://", "nothing after the scheme"),
            ("", "empty"),
            (too_long.as_str(), "201 characters"),
        ];
        for (u, why) in refused {
            assert!(problems(with_key_url(json!({"X_KEY": u}))).contains("key_url"), "{why}: {u:?} must be refused");
        }
        // the shape: a map of key name to one URL
        for (v, why) in [(json!("https://x.test/keys"), "a bare string"), (json!(["https://x.test/keys"]), "a list"), (json!({"X_KEY": 7}), "a number"), (json!({"X_KEY": ["https://x.test/"]}), "a list as value"), (json!({"OTHER_KEY": "https://x.test/keys"}), "a name the adapter does not read")] {
            assert!(problems(with_key_url(v)).contains("key_url"), "{why} must be refused");
        }
        // an adapter with no key has nothing to link
        let mut m = with_key_url(json!({"X_KEY": "https://x.test/keys"}));
        m.as_object_mut().unwrap().remove("base");
        m.as_object_mut().unwrap().remove("auth");
        m["guard"] = json!(false);
        m["hosts"] = json!([]);
        m["writes"] = json!([]);
        assert!(problems(m).contains("key_url"));
    }

    #[test]
    fn the_list_carries_key_url_next_to_keys_and_it_is_a_valid_link_for_every_row() {
        let none = Cfg { fake: None, key: Box::new(|_| None) };
        let rows = info(&none);
        let rows = rows.as_array().unwrap();
        let by = |n: &str| rows.iter().find(|r| r["id"] == n).unwrap().clone();
        assert_eq!(by("brave")["key_url"]["BRAVE_API_KEY"], json!("https://api-dashboard.search.brave.com/app/keys"));
        assert_eq!(by("ddg")["key_url"], json!({}), "no key, no link");
        assert_eq!(by("models")["key_url"], json!({}));
        let g = by("gmail")["key_url"].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(g, ["GOOGLE_CLIENT_ID", "GOOGLE_CLIENT_SECRET"], "a console page for the client pair, none for tokens that are minted");
        let linked = rows.iter().filter(|r| !r["key_url"].as_object().unwrap().is_empty()).count();
        assert_eq!(linked, 18, "every adapter with a key a person creates has a link");
        for r in rows {
            let keys: Vec<&str> = r["keys"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
            for (k, u) in r["key_url"].as_object().unwrap() {
                assert!(keys.contains(&k.as_str()), "{}: {k} is not one of its keys", r["id"]);
                let u = u.as_str().unwrap();
                assert!(u.starts_with("https://") && u.len() <= 200 && !u.contains(char::is_whitespace), "{}: {u}", r["id"]);
            }
        }
        // a URL is not a secret, and no value of a key comes with it
        let cfg = Cfg { fake: None, key: Box::new(|k| (k == "BRAVE_API_KEY").then(|| "fake-key-0123456789abcdef".to_string())) };
        assert!(!info(&cfg).to_string().contains("fake-key-0123456789abcdef"));
    }

    #[test]
    fn a_switched_off_adapter_is_not_in_the_run_and_reads_as_unconfigured() {
        let off: std::collections::BTreeSet<String> = ["gmail", "brave"].iter().map(|x| x.to_string()).collect();
        let ids = |code: &str, all_of_them: bool| select_off(code, all_of_them, &off).iter().map(|a| a.id).collect::<Vec<_>>();
        assert_eq!(ids("adapters.gmail.search({}); adapters.notion.read()", false), ["notion"], "named but off: not written");
        assert!(!ids("adapters[name].x()", false).contains(&"gmail"), "a dynamic lookup does not bring it back");
        assert!(!ids("", true).contains(&"gmail"));
        // websearch uses brave: the code is written so that the import resolves, but mod.ts does not export it
        assert_eq!(ids("adapters.websearch.search()", false), ["brave", "ddg", "searxng", "websearch"]);
        let d = std::env::temp_dir().join(format!("adapters-off-{}", std::process::id()));
        write_lib_off(&d, "adapters.websearch.search(); adapters.gmail.search()", false, &off).unwrap();
        assert!(d.join("brave/adapter.ts").is_file() && !d.join("gmail").exists());
        let m = std::fs::read_to_string(d.join("mod.ts")).unwrap();
        assert!(m.contains("export * as websearch") && m.contains("export * as ddg") && !m.contains("./brave/") && !m.contains("./gmail/") && m.contains("export { list }"), "{m}");
        // the list: enabled false, and keyed false even with the key set
        let cfg = Cfg { fake: None, key: Box::new(|k| (k == "BRAVE_API_KEY" || k == "GOOGLE_ACCESS_TOKEN").then(|| "x".to_string())) };
        let rows = info_with(&cfg, &off);
        let by = |n: &str| rows.as_array().unwrap().iter().find(|r| r["id"] == n).unwrap().clone();
        assert_eq!((by("brave")["enabled"].clone(), by("brave")["key_set"].clone(), by("brave")["keyed"].clone()), (json!(false), json!(true), json!(false)));
        assert_eq!((by("gmail")["enabled"].clone(), by("gmail")["keyed"].clone()), (json!(false), json!(false)));
        assert_eq!((by("ddg")["enabled"].clone(), by("ddg")["keyed"].clone()), (json!(true), json!(true)));
        assert_eq!(by("brave")["state"], "switched off", "off by you, not for a missing key");
        assert_eq!(by("gmail")["state"], "switched off");
        let on = info_with(&cfg, &Default::default());
        let st = |n: &str| on.as_array().unwrap().iter().find(|r| r["id"] == n).unwrap()["state"].clone();
        assert_eq!((st("brave"), st("ddg"), st("notion")), (json!("ready"), json!("ready"), json!("no key")), "a missing key is its own reason");
        assert_eq!(named_in("adapters.ddg.search(); adapters['brave'].x; adapters.hostingx; const adapters_ddg = 1"), ["brave", "ddg"]);
        assert_eq!(on.as_array().unwrap().iter().find(|r| r["id"] == "brave").unwrap()["keyed"], json!(true));
    }
}
