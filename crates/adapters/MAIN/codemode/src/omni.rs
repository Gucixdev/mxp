//! omniapi and adapters, host side: the keys and the HTTP calls of the TypeScript libraries in `omniapi/` (model providers)
//! and `adapters/` (services; the registry and the manifests are in `adapters.rs`).
//!
//! The sandbox asks over the bridge (`omni.http`, `omni.providers`, `omni.adapters`); this side holds the provider table, reads the keys
//! (environment, then `~/.secrets`, then `~/.config/openapi/keys.env`, then the key file of the dashboard, `keys.rs`; a file others can read is refused), puts them
//! in the request and calls `curl` with the request on stdin, so a key is in no argument list. Every answer is scrubbed
//! of the keys and tokens of its provider before it goes back.

use std::collections::HashMap;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// The table of providers, embedded: the sandbox never reads this file.
const TABLE: &str = include_str!("../omniapi/providers.json");
/// The TypeScript library, written into the bridge folder of a run that mentions `omni` (the sandbox imports it from there).
pub const LIB: &[(&str, &str)] = &[
    ("mod.ts", include_str!("../omniapi/mod.ts")),
    ("core.ts", include_str!("../omniapi/core.ts")),
    ("llm.ts", include_str!("../omniapi/llm.ts")),
    ("media.ts", include_str!("../omniapi/media.ts")),
    ("api.ts", include_str!("../omniapi/api.ts")),
];

/// `dir` is `<run>/omniapi`; its `core.ts` re-exports `../adapters/core.ts`, so that one is written beside it.
pub fn write_lib(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (n, t) in LIB {
        std::fs::write(dir.join(n), t)?;
    }
    crate::adapters::write_core(&dir.with_file_name("adapters"))
}

/// Does this code use `omni`? (a loose test: a false yes only writes six small files)
pub fn wants_omni(code: &str) -> bool {
    code.contains("omni")
}

/// Does this code use `omni` or `adapters`? Then the run needs the bridge.
pub fn mentioned(code: &str) -> bool {
    wants_omni(code) || crate::adapters::mentioned(code)
}

/// The host's own config, made once: environment variables and key files are read when asked, never put into a run.
pub fn cfg() -> &'static Cfg {
    static C: OnceLock<Cfg> = OnceLock::new();
    C.get_or_init(Cfg::from_env)
}

/// The bridge ops `omni.http`, `omni.providers` and `omni.adapters`.
pub async fn op(op: &str, req: &Value) -> Result<Value, String> {
    match op {
        "omni.http" => http(cfg(), &req["req"]).await,
        "omni.providers" => Ok(providers(cfg())),
        "omni.adapters" => Ok(crate::adapters::info(cfg())),
        x => Err(format!("unknown op {x:?}")),
    }
}

const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];
/// Request headers a script may set; everything else (Authorization, Cookie, Host, x-api-key) comes from the table or is refused.
const HEADERS: &[&str] = &["content-type", "accept", "prefer", "notion-version", "anthropic-version", "mcp-protocol-version", "mcp-session-id"];
const MAX_BODY: usize = 32 << 20;

pub struct Cfg {
    /// Tests: every base URL becomes `{fake}/{provider}`, a token URL `{fake}/{provider}/token`.
    pub fake: Option<String>,
    pub key: Box<dyn Fn(&str) -> Option<String> + Send + Sync>,
}

impl Cfg {
    /// `OMNIAPI_FAKE` is read here, on the host: the sandbox has a cleared environment and cannot set it.
    pub fn from_env() -> Cfg {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let files: Vec<PathBuf> = match std::env::var_os("OMNIAPI_KEYS") {
            Some(f) => vec![f.into()],
            None => vec![home.join(".secrets"), home.join(".config/openapi/keys.env")],
        };
        Cfg {
            fake: std::env::var("OMNIAPI_FAKE").ok().filter(|s| !s.is_empty()),
            key: Box::new(move |k| find_key(&|n| std::env::var(n).ok(), &files, k)),
        }
    }
}

/// Where a key comes from, in this order: the environment, the key files (`~/.secrets`, then `~/.config/openapi/keys.env`, or the one
/// named by `OMNIAPI_KEYS`), then what was typed in the dashboard (`keys.rs`). The first with a value wins, so a key the user already has
/// stays; a typed one is used only when the others have none.
pub(crate) fn find_key(env: &dyn Fn(&str) -> Option<String>, files: &[PathBuf], k: &str) -> Option<String> {
    env(k).filter(|v| !v.is_empty()).or_else(|| files.iter().find_map(|f| load_keyfile(f).ok().and_then(|m| m.get(k).cloned()))).or_else(|| crate::keys::lookup(k))
}

/// `KEY=VALUE` lines (`export` and quotes allowed). A missing file is empty; one that group or others can access is refused.
pub fn load_keyfile(path: &Path) -> Result<HashMap<String, String>, String> {
    let Ok(md) = std::fs::metadata(path) else { return Ok(HashMap::new()) };
    if md.mode() & 0o077 != 0 {
        return Err(format!("{}: readable by others, chmod 600 it", path.display()));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut m = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim().trim_start_matches("export ").trim();
        let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
        if !k.is_empty() && !v.is_empty() {
            m.insert(k.to_string(), v.to_string());
        }
    }
    Ok(m)
}

fn table() -> &'static Vec<Value> {
    static T: OnceLock<Vec<Value>> = OnceLock::new();
    T.get_or_init(|| {
        let mut rows: Vec<Value> = serde_json::from_str::<Value>(TABLE).ok().and_then(|v| v["providers"].as_array().cloned()).unwrap_or_default();
        // the user's own rows (a local server, another gateway); a row with an old name replaces it
        let extra = std::env::var_os("OMNIAPI_PROVIDERS").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config/omniapi/providers.json")));
        if let Some(Ok(v)) = extra.map(|p| std::fs::read_to_string(p).map(|t| serde_json::from_str::<Value>(&t).unwrap_or_default())) {
            for r in v["providers"].as_array().into_iter().flatten().filter(|r| r["name"].is_string() && r["base"].is_string() && r["auth"].is_object()) {
                rows.retain(|x| x["name"] != r["name"]);
                rows.push(r.clone());
            }
        }
        rows
    })
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

/// Names of the model-provider table (an adapter id may not equal one).
pub fn provider_names() -> Vec<String> {
    table().iter().map(|r| s(r, "name").to_string()).collect()
}

/// The host part of an `http(s)://host[:port]/...` URL; None for userinfo, other schemes or an empty host.
pub fn host_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let h = rest.split(['/', '?', '#']).next()?;
    (!h.is_empty() && !h.contains('@') && !h.contains(char::is_whitespace)).then_some(h)
}

/// An adapter row names the hosts it may reach (`$VAR` is the host of that variable). Rows of the provider table have no list.
fn hosts_ok(cfg: &Cfg, row: &Value, url: &str) -> Result<(), String> {
    let Some(hosts) = row["hosts"].as_array() else { return Ok(()) };
    let h = host_of(url).ok_or_else(|| format!("{}: {url:?} is not an http(s) URL", s(row, "name")))?;
    let ok = hosts.iter().filter_map(Value::as_str).any(|x| match x.strip_prefix('$') {
        Some(v) => (cfg.key)(v).is_some_and(|u| host_of(u.trim()) == Some(h)),
        None => x == h,
    });
    if ok { Ok(()) } else { Err(format!("{}: host {h} is not in the hosts of this adapter", s(row, "name"))) }
}

/// Is there what the row needs to authenticate (or does it need nothing)? An adapter with `base_env` also needs that variable.
pub fn keyed(cfg: &Cfg, row: &Value) -> bool {
    if row["base_env"].as_str().is_some_and(|e| (cfg.key)(e).is_none()) {
        return false;
    }
    let a = &row["auth"];
    let has = |k: &str| a[k].as_str().is_some_and(|e| (cfg.key)(e).is_some());
    match s(a, "t") {
        "none" => true,
        "oauth" => has("access_env") || (has("refresh_env") && has("client_id_env")),
        // `optional`: the key raises a limit but is not needed (the adapter works anonymously); sent only when set
        _ => has("env") || a["optional"] == json!(true),
    }
}

/// The rows with `keyed`. Never a key; `env` is the variable's name, so that an error can say what to set.
pub fn providers(cfg: &Cfg) -> Value {
    Value::Array(
        table()
            .iter()
            .map(|r| {
                let env = r["auth"]["env"].as_str().or(r["auth"]["refresh_env"].as_str()).unwrap_or("");
                json!({
                    "name": r["name"], "kind": r["kind"], "keyed": keyed(cfg, r), "keyless": s(&r["auth"], "t") == "none", "local": r["local"].as_bool().unwrap_or(false),
                    "paid": r["paid"].as_bool().unwrap_or(false), "free_only": r["free_only"].as_bool().unwrap_or(false),
                    "prefer": r.get("prefer").cloned().unwrap_or(json!([])), "models": r.get("models").cloned().unwrap_or(json!([])),
                    "image": r.get("image"), "stt": r.get("stt"), "tts": r.get("tts"), "signup": s(r, "signup"), "env": env,
                })
            })
            .collect(),
    )
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64e(b: &[u8]) -> String {
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() { o.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char) } else { o.push('=') }
        }
    }
    o
}

fn b64d(t: &str) -> Result<Vec<u8>, String> {
    let (mut o, mut acc, mut bits) = (Vec::with_capacity(t.len() / 4 * 3), 0u32, 0);
    for c in t.bytes().filter(|c| *c != b'=' && !c.is_ascii_whitespace()) {
        let v = B64.iter().position(|x| *x == c).ok_or("bad base64 in a form part")? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            o.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(o)
}

fn enc(v: &str) -> String {
    v.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// A value inside a double-quoted curl config string.
fn q(v: &str) -> String {
    let mut o = String::from("\"");
    for c in v.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn path_ok(p: &str) -> bool {
    p.starts_with('/') && !p.starts_with("//") && !p.split('/').any(|x| x == "..") && !p.bytes().any(|b| b < 0x21 || b == b'?' || b == b'#' || b == b'\\' || b == 0x7f)
}

/// A path listed in the row's `read_post` (a POST that only reads); `*` is one path segment.
fn read_post(row: &Value, path: &str) -> bool {
    let segs: Vec<&str> = path.split('/').collect();
    row["read_post"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|g| {
        let pat: Vec<&str> = g.split('/').collect();
        pat.len() == segs.len() && pat.iter().zip(&segs).all(|(p, x)| *p == "*" && !x.is_empty() || p == x)
    })
}

fn tokens() -> &'static Mutex<HashMap<String, (String, Instant)>> {
    static T: OnceLock<Mutex<HashMap<String, (String, Instant)>>> = OnceLock::new();
    T.get_or_init(Default::default)
}

struct Tmp(PathBuf);
impl Tmp {
    fn new() -> Result<Tmp, String> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(std::env::temp_dir).join("mxp-omni");
        let _ = std::fs::create_dir_all(&base);
        let _ = std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700));
        let d = base.join(format!("{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir(&d).map_err(|e| format!("temp dir: {e}"))?;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
        Ok(Tmp(d))
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

/// One curl call; `config` is the whole request (it holds the keys) and goes to curl's stdin.
async fn curl(config: String, tmp: &Tmp) -> Result<Answer, String> {
    let hdr = tmp.0.join("h");
    let cfg = format!("{config}dump-header = {}\nwrite-out = \"\\n%{{http_code}}\"\n", q(&hdr.to_string_lossy()));
    let mut ch = Command::new("curl")
        .args(["-q", "-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("could not start curl: {e}"))?;
    let mut si = ch.stdin.take().ok_or("curl stdin")?;
    let w = tokio::spawn(async move {
        let _ = si.write_all(cfg.as_bytes()).await;
    });
    let o = ch.wait_with_output().await.map_err(|e| format!("curl: {e}"))?;
    let _ = w.await;
    if o.stdout.len() > MAX_BODY {
        return Err("answer larger than 32 MiB".into());
    }
    let out = o.stdout;
    let cut = out.len().checked_sub(4).filter(|i| out[*i] == b'\n').ok_or_else(|| {
        let e = String::from_utf8_lossy(&o.stderr);
        format!("no answer: {}", e.trim().lines().last().unwrap_or("curl failed"))
    })?;
    let status: u16 = String::from_utf8_lossy(&out[cut + 1..]).trim().parse().unwrap_or(0);
    // the dump holds one block per response (redirects, 100-continue); the last block is the answer
    let dump = std::fs::read_to_string(&hdr).unwrap_or_default();
    let last = dump.replace("\r\n", "\n");
    let last = last.trim_end().rsplit("\n\n").next().unwrap_or("").to_string();
    let headers = last.lines().filter_map(|l| l.split_once(':').map(|(a, b)| (a.trim().to_lowercase(), b.trim().to_string()))).collect();
    Ok(Answer { status, headers, body: out[..cut].to_vec() })
}

/// The base URL of a row: its `base`, or the address in the variable `base_env` (the host's config, never the script's).
/// The real one is checked against the row's `hosts` even when tests send everything to a fake server.
fn base_of(cfg: &Cfg, row: &Value) -> Result<String, String> {
    let real = match row["base_env"].as_str() {
        Some(e) => {
            let v = (cfg.key)(e).ok_or_else(|| format!("{}: no address (set {e})", s(row, "name")))?;
            let v = v.trim().trim_end_matches('/').to_string();
            if host_of(&v).is_none() || v.contains(['?', '#']) {
                return Err(format!("{}: {e} is not an http(s) URL without a query", s(row, "name")));
            }
            v
        }
        None => s(row, "base").trim_end_matches('/').to_string(),
    };
    hosts_ok(cfg, row, &real)?;
    Ok(match &cfg.fake {
        Some(f) => format!("{}/{}", f.trim_end_matches('/'), s(row, "name")),
        None => real,
    })
}

/// The access token of an `oauth` row: the ready-made one from the environment, else a refresh (kept in memory until it expires).
async fn bearer(cfg: &Cfg, row: &Value, secrets: &mut Vec<String>) -> Result<String, String> {
    let a = &row["auth"];
    if let Some(t) = a["access_env"].as_str().and_then(|e| (cfg.key)(e)) {
        secrets.push(t.clone());
        return Ok(t);
    }
    let ck = format!("{}|{}", cfg.fake.as_deref().unwrap_or(""), s(row, "name"));
    if let Some((t, exp)) = tokens().lock().unwrap().get(&ck) {
        if *exp > Instant::now() {
            secrets.push(t.clone());
            return Ok(t.clone());
        }
    }
    let get = |k: &str| a[k].as_str().and_then(|e| (cfg.key)(e));
    let (id, refresh) = (get("client_id_env").ok_or("no client id")?, get("refresh_env").ok_or("no refresh token")?);
    secrets.push(refresh.clone());
    hosts_ok(cfg, row, s(a, "token_url"))?;
    let url = match &cfg.fake {
        Some(f) => format!("{}/{}/token", f.trim_end_matches('/'), s(row, "name")),
        None => s(a, "token_url").to_string(),
    };
    let mut c = format!("silent\nshow-error\ngloboff\nproto = \"=http,https\"\nmax-time = 30\nconnect-timeout = 15\nurl = {}\nrequest = \"POST\"\n", q(&url));
    let mut fields = vec![("client_id", id), ("refresh_token", refresh), ("grant_type", "refresh_token".to_string())];
    if let Some(sec) = get("client_secret_env") {
        secrets.push(sec.clone());
        fields.push(("client_secret", sec));
    }
    if let Some(sc) = a["scope"].as_str() {
        fields.push(("scope", sc.to_string()));
    }
    for (k, v) in fields {
        c.push_str(&format!("data = {}\n", q(&format!("{k}={}", enc(&v)))));
    }
    let tmp = Tmp::new()?;
    let r = curl(c, &tmp).await?;
    let j: Value = serde_json::from_slice(&r.body).unwrap_or_default();
    let Some(tok) = j["access_token"].as_str().filter(|_| r.status / 100 == 2) else {
        return Err(format!("{}: token endpoint answered {}", s(row, "name"), r.status));
    };
    let ttl = j["expires_in"].as_u64().unwrap_or(3600).saturating_sub(60).max(30);
    tokens().lock().unwrap().insert(ck, (tok.to_string(), Instant::now() + Duration::from_secs(ttl)));
    secrets.push(tok.to_string());
    Ok(tok.to_string())
}

fn scrub(mut t: String, secrets: &[String]) -> String {
    for k in secrets.iter().filter(|k| k.len() >= 8) {
        t = t.replace(k.as_str(), "[key]");
    }
    t
}

pub async fn http(cfg: &Cfg, req: &Value) -> Result<Value, String> {
    // `adapter` names a row of an adapter manifest, `provider` one of the model-provider table
    let (name, row) = match req["adapter"].as_str() {
        Some(n) => (n, crate::adapters::rows().iter().find(|r| s(r, "name") == n).ok_or_else(|| format!("unknown adapter {n:?}"))?),
        None => {
            let n = s(req, "provider");
            (n, table().iter().find(|r| s(r, "name") == n).ok_or_else(|| format!("unknown provider {n:?}"))?)
        }
    };
    // the dashboard switch (src/switch.rs): an adapter that is off sends nothing, also when another adapter imports it
    if req["adapter"].is_string() && crate::switch::off().contains(name) {
        return Err(format!("adapter {name} is switched off in the dashboard"));
    }
    let (path, method) = (s(req, "path"), req["method"].as_str().unwrap_or("GET").to_uppercase());
    if !path_ok(path) {
        return Err(format!("bad path {path:?} (starts with one /, no .., no ? or #: use `query`)"));
    }
    if !METHODS.contains(&method.as_str()) {
        return Err(format!("method {method} is not allowed"));
    }
    if !keyed(cfg, row) {
        let a = &row["auth"];
        let env = a["env"].as_str().or(a["refresh_env"].as_str()).or(row["base_env"].as_str()).unwrap_or("?");
        return Err(format!("{name}: no key (set {env})"));
    }
    if row["guard"].as_bool() == Some(true) && !matches!(method.as_str(), "GET" | "HEAD") && req["confirm"] != json!(true) && !read_post(row, path) {
        return Err(format!("{name}: {method} {path} changes something and needs confirm=true"));
    }
    let mut secrets: Vec<String> = Vec::new();
    let a = &row["auth"];
    let mut query: Vec<(String, String)> = Vec::new();
    if let Some(o) = req["query"].as_object() {
        for (k, v) in o {
            for x in v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]) {
                query.push((k.clone(), x.as_str().map(String::from).unwrap_or_else(|| x.to_string())));
            }
        }
    }
    let mut heads: Vec<(String, String)> = row["headers"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect();
    if let Some(o) = req["headers"].as_object() {
        for (k, v) in o {
            let v = v.as_str().unwrap_or("");
            if !HEADERS.contains(&k.to_lowercase().as_str()) || v.bytes().any(|b| b < 0x20 || b == b'"' || b == b'\\' || b == 0x7f) {
                return Err(format!("header {k:?} is not allowed (or has a bad value)"));
            }
            heads.retain(|(x, _)| !x.eq_ignore_ascii_case(k));
            heads.push((k.clone(), v.to_string()));
        }
    }
    let key = |k: &str| a[k].as_str().and_then(|e| (cfg.key)(e));
    match s(a, "t") {
        "bearer" => { if let Some(k) = key("env") { heads.push(("Authorization".into(), format!("Bearer {k}"))); secrets.push(k); } }
        "header" => { if let Some(k) = key("env") { heads.push((s(a, "name").into(), k.clone())); secrets.push(k); } }
        "query" => { if let Some(k) = key("env") { query.push((s(a, "name").into(), k.clone())); secrets.push(k); } }
        "basic" => { let k = key("env").unwrap(); heads.push(("Authorization".into(), format!("Basic {}", b64e(k.as_bytes())))); secrets.push(b64e(k.as_bytes())); secrets.push(k); }
        "oauth" => { let t = bearer(cfg, row, &mut secrets).await?; heads.push(("Authorization".into(), format!("Bearer {t}"))); }
        _ => {}
    }
    let mut url = format!("{}{path}", base_of(cfg, row)?);
    if !query.is_empty() {
        url.push('?');
        url.push_str(&query.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect::<Vec<_>>().join("&"));
    }
    let tmp = Tmp::new()?;
    let timeout = req["timeout_s"].as_u64().unwrap_or(60).clamp(1, 300);
    let mut c = format!("silent\nshow-error\ngloboff\nproto = \"=http,https\"\nmax-time = {timeout}\nconnect-timeout = 15\nmax-filesize = {MAX_BODY}\nurl = {}\n", q(&url));
    c.push_str(&format!("request = {}\n", q(&method)));
    if let Some(form) = req["form"].as_array() {
        for (i, p) in form.iter().enumerate() {
            let n = s(p, "name");
            if n.is_empty() || n.bytes().any(|b| !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-')) {
                return Err("bad form part name".into());
            }
            if let Some(b) = p["b64"].as_str() {
                let f = tmp.0.join(format!("f{i}"));
                std::fs::write(&f, b64d(b)?).map_err(|e| e.to_string())?;
                let fname: String = s(p, "filename").chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' }).collect();
                let fname = if fname.is_empty() { "file".into() } else { fname };
                c.push_str(&format!("form = {}\n", q(&format!("{n}=@{};filename={fname}", f.display()))));
            } else {
                c.push_str(&format!("form-string = {}\n", q(&format!("{n}={}", s(p, "value")))));
            }
        }
    } else if !req["json"].is_null() || req["body"].is_string() {
        let body = if req["body"].is_string() { s(req, "body").to_string() } else { req["json"].to_string() };
        if body.len() > MAX_BODY {
            return Err("body larger than 32 MiB".into());
        }
        let f = tmp.0.join("body");
        std::fs::write(&f, body).map_err(|e| e.to_string())?;
        c.push_str(&format!("data-binary = {}\n", q(&format!("@{}", f.display()))));
        if !heads.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
            heads.push(("Content-Type".into(), "application/json".into()));
        }
    }
    for (k, v) in &heads {
        c.push_str(&format!("header = {}\n", q(&format!("{k}: {v}"))));
    }
    let r = curl(c, &tmp).await.map_err(|e| scrub(format!("{name}: {e}"), &secrets))?;
    let headers: serde_json::Map<String, Value> = r.headers.into_iter().map(|(k, v)| (k, Value::String(scrub(v, &secrets)))).collect();
    let ok = (200..300).contains(&r.status);
    let mut out = json!({"status": r.status, "ok": ok, "headers": headers});
    let lossy = |b: &[u8]| scrub(String::from_utf8_lossy(&b[..b.len().min(4 << 20)]).into_owned(), &secrets);
    if req["binary"] == json!(true) && ok {
        out["text"] = json!("");
        out["b64"] = json!(b64e(&r.body));
    } else {
        out["text"] = json!(lossy(&r.body));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    type Log = Arc<Mutex<Vec<String>>>;

    /// A fake HTTP server: answers by path, records "METHOD path\nheaders\n\nbody" of every request.
    async fn fake(routes: fn(&str, &str) -> (u16, String, Vec<u8>)) -> (String, Log) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let log: Log = Arc::default();
        let lg = log.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { break };
                let lg = lg.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 8192];
                    loop {
                        let n = s.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        let text = String::from_utf8_lossy(&buf).to_string();
                        if let Some(i) = text.find("\r\n\r\n") {
                            let want: usize = text[..i].lines().find_map(|h| h.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse().ok())).unwrap_or(0);
                            if buf.len() >= i + 4 + want {
                                break;
                            }
                        }
                    }
                    let text = String::from_utf8_lossy(&buf).to_string();
                    let first = text.lines().next().unwrap_or("").to_string();
                    let (method, path) = (first.split(' ').next().unwrap_or("").to_string(), first.split(' ').nth(1).unwrap_or("").to_string());
                    lg.lock().unwrap().push(text.clone());
                    let (code, ctype, body) = routes(&method, &path);
                    let body = if body == b"ECHO" { text.into_bytes() } else { body };
                    let head = format!("HTTP/1.1 {code} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = s.write_all(head.as_bytes()).await;
                    let _ = s.write_all(&body).await;
                });
            }
        });
        (url, log)
    }

    fn cfg(url: &str, keys: &[(&str, &str)]) -> Cfg {
        let m: HashMap<String, String> = keys.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        Cfg { fake: Some(url.to_string()), key: Box::new(move |k| m.get(k).cloned()) }
    }

    /// Built at run time: a secret-shaped literal in the source trips push protection.
fn k() -> String {
    ["fake", "key", "0123456789abcdef"].join("-")
}
fn tok() -> String {
    ["fake", "access", "0123456789"].join("-")
}
fn rtok() -> String {
    ["fake", "refresh", "0123456789"].join("-")
}
fn csec() -> String {
    ["fake", "secret", "0123456789"].join("-")
}

    #[tokio::test]
    async fn key_is_sent_and_scrubbed_from_the_answer() {
        let (url, log) = fake(|_, _| (200, "text/plain".into(), b"ECHO".to_vec())).await;
        let c = cfg(&url, &[("GROQ_API_KEY", &k())]);
        let r = http(&c, &json!({"provider": "groq", "path": "/models"})).await.unwrap();
        assert!(log.lock().unwrap()[0].contains(&format!("Bearer {}", k())), "the request carries the key");
        let all = r.to_string();
        assert!(!all.contains(&k()), "the key is not in the answer: {all}");
        assert!(all.contains("[key]"));
        assert_eq!(r["status"], 200);
        assert_eq!(r["ok"], true);
    }

    #[tokio::test]
    async fn guarded_adapter_refuses_writes_without_confirm() {
        let (url, log) = fake(|_, _| (200, "application/json".into(), b"{}".to_vec())).await;
        let c = cfg(&url, &[("HCLOUD_TOKEN", &k()), ("NOTION_API_KEY", &k())]);
        let e = http(&c, &json!({"adapter": "hetzner", "method": "POST", "path": "/servers", "json": {}})).await.unwrap_err();
        assert!(e.contains("confirm"), "{e}");
        let e = http(&c, &json!({"adapter": "hetzner", "method": "DELETE", "path": "/servers/1"})).await.unwrap_err();
        assert!(e.contains("confirm"), "{e}");
        assert!(log.lock().unwrap().is_empty(), "nothing reached the server");
        // a POST that only reads is listed in the table
        http(&c, &json!({"adapter": "notion", "method": "POST", "path": "/search", "json": {"query": "x"}})).await.unwrap();
        http(&c, &json!({"adapter": "hetzner", "method": "POST", "path": "/servers", "json": {}, "confirm": true})).await.unwrap();
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn bad_requests_never_leave() {
        let (url, log) = fake(|_, _| (200, "text/plain".into(), b"ok".to_vec())).await;
        let c = cfg(&url, &[("GROQ_API_KEY", &k())]);
        for (req, want) in [
            (json!({"provider": "groq", "path": "/a/../b"}), "path"),
            (json!({"provider": "groq", "path": "/a?x=1"}), "path"),
            (json!({"provider": "groq", "path": "//evil.test/x"}), "path"),
            (json!({"provider": "groq", "path": "x"}), "path"),
            (json!({"provider": "nope", "path": "/x"}), "unknown provider"),
            (json!({"adapter": "nope", "path": "/x"}), "unknown adapter"),
            // the services that became adapters are no longer rows of the provider table, and the other way round
            (json!({"provider": "gmail", "path": "/x"}), "unknown provider"),
            (json!({"provider": "hetzner", "path": "/x"}), "unknown provider"),
            (json!({"adapter": "groq", "path": "/x"}), "unknown adapter"),
            (json!({"adapter": "obsidian", "path": "/x"}), "unknown adapter"),
            (json!({"provider": "cerebras", "path": "/x"}), "no key"),
            (json!({"provider": "groq", "path": "/x", "method": "TRACE"}), "method"),
            (json!({"provider": "groq", "path": "/x", "headers": {"Authorization": "Bearer other"}}), "header"),
            (json!({"provider": "groq", "path": "/x", "headers": {"Content-Type": "a\"\nb"}}), "header"),
        ] {
            let e = http(&c, &req).await.unwrap_err();
            assert!(e.contains(want), "{req}: {e}");
        }
        assert!(log.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn oauth_refreshes_once_and_the_token_is_not_returned() {
        let (url, log) = fake(|_, p| if p.ends_with("/token") { (200, "application/json".into(), format!(r#"{{"access_token":"{}","expires_in":3600}}"#, tok()).into_bytes()) } else { (200, "text/plain".into(), b"ECHO".to_vec()) }).await;
        let c = cfg(&url, &[("GOOGLE_CLIENT_ID", "cid"), ("GOOGLE_CLIENT_SECRET", &csec()), ("GOOGLE_REFRESH_TOKEN", &rtok())]);
        let r1 = http(&c, &json!({"adapter": "gmail", "path": "/messages"})).await.unwrap();
        let r2 = http(&c, &json!({"adapter": "gmail", "path": "/messages"})).await.unwrap();
        let l = log.lock().unwrap();
        assert_eq!(l.iter().filter(|x| x.contains("/gmail/token")).count(), 1, "one refresh");
        assert!(l.iter().any(|x| x.contains(&format!("Bearer {}", tok()))));
        assert!(l.iter().any(|x| x.contains(&format!("refresh_token={}", rtok()))), "refresh token goes to the token endpoint");
        for r in [r1, r2] {
            let s = r.to_string();
            assert!(!s.contains(&tok()) && !s.contains(&rtok()), "{s}");
        }
    }

    #[tokio::test]
    async fn binary_answers_and_multipart_uploads() {
        let (url, log) = fake(|_, p| if p.ends_with("/audio/speech") { (200, "audio/wav".into(), vec![b'R', b'I', b'F', b'F', 0, 255, 1]) } else { (200, "application/json".into(), br#"{"text":"hi"}"#.to_vec()) }).await;
        let c = cfg(&url, &[("GROQ_API_KEY", &k())]);
        let r = http(&c, &json!({"provider": "groq", "method": "POST", "path": "/audio/speech", "json": {"input": "x"}, "binary": true})).await.unwrap();
        assert_eq!(r["b64"], "UklGRgD/AQ==");
        assert_eq!(r["headers"]["content-type"], "audio/wav");
        http(&c, &json!({"provider": "groq", "method": "POST", "path": "/audio/transcriptions", "form": [{"name": "model", "value": "w"}, {"name": "file", "b64": "AQID", "filename": "a b.mp3"}]})).await.unwrap();
        let l = log.lock().unwrap();
        let up = l.last().unwrap();
        assert!(up.contains("multipart/form-data") && up.contains("name=\"model\"") && up.contains("filename=\"a_b.mp3\""), "{up}");
    }

    #[tokio::test]
    async fn an_adapter_with_an_address_variable_is_off_until_it_is_set_and_checks_the_address() {
        let (url, log) = fake(|_, _| (200, "application/json".into(), b"{\"results\":[]}".to_vec())).await;
        let off = cfg(&url, &[]);
        let e = http(&off, &json!({"adapter": "searxng", "path": "/search"})).await.unwrap_err();
        assert!(e.contains("SEARXNG_URL"), "{e}");
        assert!(log.lock().unwrap().is_empty(), "nothing was sent");
        for bad in ["ftp://box.test", "http://user:pw@box.test", "http://box.test/x?a=1", "box.test", "http://"] {
            let c = cfg(&url, &[("SEARXNG_URL", bad)]);
            let e = http(&c, &json!({"adapter": "searxng", "path": "/search"})).await.unwrap_err();
            assert!(e.contains("not an http(s) URL"), "{bad}: {e}");
        }
        let c = cfg(&url, &[("SEARXNG_URL", "http://127.0.0.1:8888/")]);
        let r = http(&c, &json!({"adapter": "searxng", "path": "/search", "query": {"q": "x", "format": "json"}})).await.unwrap();
        assert_eq!(r["status"], 200);
        let l = log.lock().unwrap();
        assert!(l[0].starts_with("GET /searxng/search?") && l[0].contains("q=x") && l[0].contains("format=json"), "{}", l[0]);
        assert!(!l[0].to_lowercase().contains("authorization"), "an adapter with no auth sends no key");
    }

    #[test]
    fn hosts_are_checked_for_adapters_and_not_for_providers() {
        let c = cfg("http://127.0.0.1:1", &[("BOX_URL", "https://box.test:8443/")]);
        let row = json!({"name": "x", "hosts": ["api.x.test", "$BOX_URL"]});
        assert!(hosts_ok(&c, &row, "https://api.x.test/v1").is_ok());
        assert!(hosts_ok(&c, &row, "https://box.test:8443").is_ok());
        for bad in ["https://api.x.test.evil.test/", "https://evil.test/", "https://box.test/", "https://api.x.test@evil.test/", "ftp://api.x.test/", "api.x.test"] {
            assert!(hosts_ok(&c, &row, bad).is_err(), "{bad}");
        }
        assert!(hosts_ok(&c, &json!({"name": "groq"}), "https://anything.test").is_ok(), "provider rows carry no list");
        assert_eq!(host_of("https://a.test:1/x?y"), Some("a.test:1"));
        assert_eq!(host_of("http://a@b/"), None);
        // every real adapter manifest keeps its base and token host inside its list (the manifest test checks the same in validate)
        let none = cfg("http://127.0.0.1:1", &[("SEARXNG_URL", "https://s.test")]);
        for r in crate::adapters::rows() {
            if let Some(b) = r["base"].as_str() {
                assert!(hosts_ok(&none, r, b).is_ok(), "{}", r["name"]);
            }
        }
    }

    #[tokio::test]
    async fn adapter_keys_are_scrubbed_and_never_in_the_list() {
        let (url, log) = fake(|_, _| (200, "text/plain".into(), b"ECHO".to_vec())).await;
        let c = cfg(&url, &[("CODERABBIT_API_KEY", &k())]);
        let r = http(&c, &json!({"adapter": "coderabbit", "path": "/v1/users"})).await.unwrap();
        assert!(log.lock().unwrap()[0].contains(&format!("x-coderabbitai-api-key: {}", k())));
        assert!(!r.to_string().contains(&k()) && r.to_string().contains("[key]"));
        // coderabbit is guarded: a POST needs confirm even though the adapter only reads
        let e = http(&c, &json!({"adapter": "coderabbit", "method": "POST", "path": "/v1/users"})).await.unwrap_err();
        assert!(e.contains("confirm"), "{e}");
        // jev: a POST that only reads is listed in read_post
        let cj = cfg(&url, &[("TYPESAFE_API_KEY", &k())]);
        http(&cj, &json!({"adapter": "jev", "method": "POST", "path": "/v1/systemone", "json": {}})).await.unwrap();
        let e = http(&cj, &json!({"adapter": "jev", "method": "POST", "path": "/v1/other", "json": {}})).await.unwrap_err();
        assert!(e.contains("confirm"), "{e}");
    }

    #[tokio::test]
    async fn deepwiki_posts_to_mcp_with_the_mcp_headers_and_nothing_else() {
        let (url, log) = fake(|_, _| (200, "text/event-stream".into(), b"data: {}\n\n".to_vec())).await;
        let c = cfg(&url, &[]);
        let h = json!({"accept": "application/json, text/event-stream", "mcp-protocol-version": "2025-11-25", "mcp-session-id": "abc-123"});
        let r = http(&c, &json!({"adapter": "deepwiki", "method": "POST", "path": "/mcp", "json": {"a": 1}, "headers": h})).await.unwrap();
        assert_eq!(r["headers"]["content-type"], "text/event-stream");
        assert!(r["text"].as_str().unwrap().contains("data:"));
        let sent = log.lock().unwrap()[0].to_lowercase();
        assert!(sent.starts_with("post /deepwiki/mcp") && sent.contains("mcp-session-id: abc-123") && sent.contains("mcp-protocol-version: 2025-11-25"), "{sent}");
        let e = http(&c, &json!({"adapter": "deepwiki", "method": "POST", "path": "/other", "json": {}})).await.unwrap_err();
        assert!(e.contains("confirm"), "{e}");
        let e = http(&c, &json!({"adapter": "deepwiki", "method": "POST", "path": "/mcp", "json": {}, "headers": {"mcp-session-id": "a\nb"}})).await.unwrap_err();
        assert!(e.contains("header"), "{e}");
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_optional_key_is_sent_when_set_and_not_needed_when_not() {
        let (url, log) = fake(|_, _| (200, "text/plain".into(), b"echo".to_vec())).await;
        // context7: no key set, the call goes out anonymously (no Authorization header at all)
        let anon = cfg(&url, &[]);
        assert!(keyed(&anon, crate::adapters::rows().iter().find(|r| r["name"] == "context7").unwrap()));
        http(&anon, &json!({"adapter": "context7", "path": "/v2/libs/search", "query": {"libraryName": "ms", "query": "x"}})).await.unwrap();
        let sent = log.lock().unwrap()[0].to_lowercase();
        assert!(sent.starts_with("get /context7/v2/libs/search?") && !sent.contains("authorization") && sent.contains("x-context7-source: mxp"), "{sent}");
        // with a key: Bearer, and the answer is scrubbed
        let c = cfg(&url, &[("CONTEXT7_API_KEY", &k())]);
        let r = http(&c, &json!({"adapter": "context7", "path": "/v2/context", "query": {"libraryId": "/a/b", "query": "x"}})).await.unwrap();
        assert!(log.lock().unwrap()[1].to_lowercase().contains(&format!("authorization: bearer {}", k())), "{}", log.lock().unwrap()[1]);
        assert!(!r.to_string().contains(&k()));
        // only GET: the adapter is guarded, a POST needs confirm; a host other than context7.com is not reachable
        let e = http(&anon, &json!({"adapter": "context7", "method": "POST", "path": "/v2/context", "json": {}})).await.unwrap_err();
        assert!(e.contains("confirm"), "{e}");
        // a provider or adapter that is NOT optional still needs its key
        let e = http(&anon, &json!({"adapter": "coderabbit", "path": "/v1/users"})).await.unwrap_err();
        assert!(e.contains("no key"), "{e}");
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[test]
    fn mentioned_covers_omni_and_adapters() {
        assert!(mentioned("await omni.llm.ask()") && mentioned("adapters.gmail.search()") && !mentioned("console.log(1)"));
        assert!(wants_omni("omni.api()") && !wants_omni("adapters.list()"));
    }

    #[test]
    fn keyfile_must_be_private_and_parses_export_and_quotes() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("omni-keys-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("keys.env");
        std::fs::write(&f, "# c\nexport A_KEY='one'\nB_KEY=\"two\"\nEMPTY=\nbad line\n").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        let e = load_keyfile(&f).unwrap_err();
        assert!(e.contains("chmod 600") && !e.contains("one"), "{e}");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        let m = load_keyfile(&f).unwrap();
        assert_eq!((m["A_KEY"].as_str(), m["B_KEY"].as_str(), m.contains_key("EMPTY")), ("one", "two", false));
        assert!(load_keyfile(&d.join("missing")).unwrap().is_empty());
    }

    #[test]
    fn provider_list_says_keyed_and_never_holds_a_key() {
        let c = cfg("http://127.0.0.1:1", &[("GROQ_API_KEY", &k())]);
        let v = providers(&c);
        let rows = v.as_array().unwrap();
        let by = |n: &str| rows.iter().find(|r| r["name"] == n).unwrap().clone();
        assert_eq!(by("groq")["keyed"], true);
        assert_eq!(by("cerebras")["keyed"], false);
        assert_eq!(by("pollinations")["keyed"], true);
        assert_eq!(by("pollinations")["keyless"], true);
        assert_eq!(by("groq")["env"], "GROQ_API_KEY");
        assert!(rows.len() > 200, "{}", rows.len());
        assert!(!v.to_string().contains(&k()));
    }
}
