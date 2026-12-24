//! omniapi, host side: the keys and the HTTP calls of the TypeScript library in `omniapi/`.
//!
//! The sandbox asks over the bridge (`omni.http`, `omni.providers`); this side holds the provider table, reads the keys
//! (environment, then `~/.secrets`, then `~/.config/openapi/keys.env`; a file others can read is refused), puts them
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
    ("mail.ts", include_str!("../omniapi/mail.ts")),
    ("notes.ts", include_str!("../omniapi/notes.ts")),
    ("media.ts", include_str!("../omniapi/media.ts")),
    ("hosting.ts", include_str!("../omniapi/hosting.ts")),
    ("api.ts", include_str!("../omniapi/api.ts")),
];

pub fn write_lib(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (n, t) in LIB {
        std::fs::write(dir.join(n), t)?;
    }
    Ok(())
}

/// Does this code use the library? (a loose test: a false yes only writes seven small files)
pub fn mentioned(code: &str) -> bool {
    code.contains("omni")
}

/// The host's own config, made once: environment variables and key files are read when asked, never put into a run.
pub fn cfg() -> &'static Cfg {
    static C: OnceLock<Cfg> = OnceLock::new();
    C.get_or_init(Cfg::from_env)
}

/// The bridge ops `omni.http` and `omni.providers`.
pub async fn op(op: &str, req: &Value) -> Result<Value, String> {
    match op {
        "omni.http" => http(cfg(), &req["req"]).await,
        "omni.providers" => Ok(providers(cfg())),
        x => Err(format!("unknown op {x:?}")),
    }
}

const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];
/// Request headers a script may set; everything else (Authorization, Cookie, Host, x-api-key) comes from the table or is refused.
const HEADERS: &[&str] = &["content-type", "accept", "prefer", "notion-version", "anthropic-version"];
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
            key: Box::new(move |k| {
                if let Some(v) = std::env::var(k).ok().filter(|v| !v.is_empty()) {
                    return Some(v);
                }
                files.iter().find_map(|f| load_keyfile(f).ok().and_then(|m| m.get(k).cloned()))
            }),
        }
    }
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

/// Is there what the row needs to authenticate (or does it need nothing)?
fn keyed(cfg: &Cfg, row: &Value) -> bool {
    let a = &row["auth"];
    let has = |k: &str| a[k].as_str().is_some_and(|e| (cfg.key)(e).is_some());
    match s(a, "t") {
        "none" => true,
        "oauth" => has("access_env") || (has("refresh_env") && has("client_id_env")),
        _ => has("env"),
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

fn base_of(cfg: &Cfg, row: &Value) -> String {
    match &cfg.fake {
        Some(f) => format!("{}/{}", f.trim_end_matches('/'), s(row, "name")),
        None => s(row, "base").trim_end_matches('/').to_string(),
    }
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
    let name = s(req, "provider");
    let row = table().iter().find(|r| s(r, "name") == name).ok_or_else(|| format!("unknown provider {name:?}"))?;
    let (path, method) = (s(req, "path"), req["method"].as_str().unwrap_or("GET").to_uppercase());
    if !path_ok(path) {
        return Err(format!("bad path {path:?} (starts with one /, no .., no ? or #: use `query`)"));
    }
    if !METHODS.contains(&method.as_str()) {
        return Err(format!("method {method} is not allowed"));
    }
    if !keyed(cfg, row) {
        let a = &row["auth"];
        let env = a["env"].as_str().or(a["refresh_env"].as_str()).unwrap_or("?");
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
        "bearer" => { let k = key("env").unwrap(); heads.push(("Authorization".into(), format!("Bearer {k}"))); secrets.push(k); }
        "header" => { let k = key("env").unwrap(); heads.push((s(a, "name").into(), k.clone())); secrets.push(k); }
        "query" => { let k = key("env").unwrap(); query.push((s(a, "name").into(), k.clone())); secrets.push(k); }
        "basic" => { let k = key("env").unwrap(); heads.push(("Authorization".into(), format!("Basic {}", b64e(k.as_bytes())))); secrets.push(b64e(k.as_bytes())); secrets.push(k); }
        "oauth" => { let t = bearer(cfg, row, &mut secrets).await?; heads.push(("Authorization".into(), format!("Bearer {t}"))); }
        _ => {}
    }
    let mut url = format!("{}{path}", base_of(cfg, row));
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
    async fn guarded_provider_refuses_writes_without_confirm() {
        let (url, log) = fake(|_, _| (200, "application/json".into(), b"{}".to_vec())).await;
        let c = cfg(&url, &[("HCLOUD_TOKEN", &k()), ("NOTION_API_KEY", &k())]);
        let e = http(&c, &json!({"provider": "hetzner", "method": "POST", "path": "/servers", "json": {}})).await.unwrap_err();
        assert!(e.contains("confirm"), "{e}");
        let e = http(&c, &json!({"provider": "hetzner", "method": "DELETE", "path": "/servers/1"})).await.unwrap_err();
        assert!(e.contains("confirm"), "{e}");
        assert!(log.lock().unwrap().is_empty(), "nothing reached the server");
        // a POST that only reads is listed in the table
        http(&c, &json!({"provider": "notion", "method": "POST", "path": "/search", "json": {"query": "x"}})).await.unwrap();
        http(&c, &json!({"provider": "hetzner", "method": "POST", "path": "/servers", "json": {}, "confirm": true})).await.unwrap();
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
        let r1 = http(&c, &json!({"provider": "gmail", "path": "/messages"})).await.unwrap();
        let r2 = http(&c, &json!({"provider": "gmail", "path": "/messages"})).await.unwrap();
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
