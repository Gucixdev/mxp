//! HTTP to the forges and where tokens come from. A token is sent only to the host it belongs to: redirects to another
//! host (release assets, log downloads) are followed without it, and only over https (loopback http is for tests).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::sync::Mutex;
use std::time::Duration;

use crate::text::register_secret;

pub struct Resp {
    pub status: u16,
    pub body: Vec<u8>,
    /// The few headers that matter, names in lower case: paging and rate limit.
    pub headers: Vec<(String, String)>,
}

impl Resp {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn header(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(h, _)| h == k).map(|(_, v)| v.as_str())
    }
}

const KEEP: [&str; 8] = ["x-total", "x-next-page", "x-ratelimit-remaining", "x-ratelimit-limit", "x-ratelimit-resource", "ratelimit-remaining", "ratelimit-limit", "link"];

/// Requests sent and the last rate limit seen since `spend_reset`: part of the answer of every forge read.
static SPENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static RATE: Mutex<Option<(String, String)>> = Mutex::new(None);

pub fn spend_reset() {
    SPENT.store(0, std::sync::atomic::Ordering::Relaxed);
    *RATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn rate_seen() -> bool {
    RATE.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// `3 requests, rate limit 57 of 60 left`, or just the count when the forge sent no limit.
pub fn spend_note() -> String {
    let n = SPENT.load(std::sync::atomic::Ordering::Relaxed);
    let r = RATE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match r {
        Some((left, of)) => format!("{n} request{}, rate limit {left} of {of} left", if n == 1 { "" } else { "s" }),
        None => format!("{n} request{}", if n == 1 { "" } else { "s" }),
    }
}

pub struct Req<'a> {
    pub method: &'a str,
    pub url: String,
    pub auth: Option<(&'static str, String)>,
    pub accept: &'a str,
    pub json: Option<String>,
    pub max: usize,
}

pub const UA: &str = concat!("mxp-gitforge/", env!("CARGO_PKG_VERSION"));

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).timeout_global(Some(Duration::from_secs(secs))).build().into()
}

/// `(scheme, host:port, host)` of an absolute http(s) URL.
pub fn split_url(u: &str) -> Option<(&str, &str, &str)> {
    let (scheme, rest) = u.split_once("://")?;
    let hp = rest.split(['/', '?', '#']).next()?;
    let hp = hp.rsplit('@').next()?;
    let host = if let Some(r) = hp.strip_prefix('[') { r.split(']').next()? } else { hp.split(':').next()? };
    (!host.is_empty()).then_some((scheme, hp, host))
}

pub fn is_loopback(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// Sends the request, following up to five redirects. Auth goes only to the first host.
fn fetch(r: &Req, secs: u64) -> Result<ureq::http::Response<ureq::Body>, String> {
    let first = split_url(&r.url).ok_or_else(|| format!("bad url {}", r.url))?;
    let first_hp = first.1.to_string();
    let loop_ok = is_loopback(first.2);
    let mut url = r.url.clone();
    let mut auth = r.auth.clone();
    let ag = agent(secs);
    for hop in 0..6 {
        let (scheme, hp, host) = split_url(&url).ok_or_else(|| format!("bad url {url}"))?;
        if scheme != "https" && !(scheme == "http" && is_loopback(host) && loop_ok) {
            return Err(format!("refusing a non-https url ({scheme}://{hp})"));
        }
        if hp != first_hp {
            auth = None;
        }
        macro_rules! common {
            ($b:expr) => {{
                let mut b = $b.header("User-Agent", UA).header("Accept", r.accept);
                if let Some((k, v)) = &auth {
                    b = b.header(*k, v.as_str());
                }
                b
            }};
        }
        let resp = if hop == 0 && r.method == "POST" {
            let b = common!(ag.post(&url)).header("Content-Type", "application/json");
            b.send(r.json.clone().unwrap_or_default().as_str())
        } else {
            common!(ag.get(&url)).call()
        }
        .map_err(|e| e.to_string())?;
        let st = resp.status().as_u16();
        if matches!(st, 301 | 302 | 303 | 307 | 308) && r.method == "GET" {
            let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).ok_or("redirect without location")?.to_string();
            url = if loc.starts_with("http://") || loc.starts_with("https://") {
                loc
            } else if loc.starts_with('/') {
                format!("{scheme}://{hp}{loc}")
            } else {
                return Err("relative redirect not followed".into());
            };
            continue;
        }
        return Ok(resp);
    }
    Err("too many redirects".into())
}

pub fn send(r: &Req) -> Result<Resp, String> {
    let mut resp = fetch(r, 30)?;
    let status = resp.status().as_u16();
    let headers: Vec<(String, String)> = resp.headers().iter().filter(|(k, _)| KEEP.contains(&k.as_str())).filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string()))).collect();
    SPENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let get = |a: &str, b: &str| {
        let f = |k: &str| headers.iter().find(|(h, _)| h == k).map(|(_, v)| v.clone());
        f(a).zip(f(b))
    };
    // GitHub's search has its own small bucket (10 a minute); the 60 an hour of the core API is what a caller wants to see
    let search = headers.iter().any(|(k, v)| k == "x-ratelimit-resource" && v == "search");
    if let Some(x) = get("x-ratelimit-remaining", "x-ratelimit-limit").or_else(|| get("ratelimit-remaining", "ratelimit-limit")).filter(|_| !search) {
        *RATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(x);
    }
    let body = resp.body_mut().with_config().limit(r.max as u64).read_to_vec().map_err(|e| {
        let s = e.to_string();
        if s.to_lowercase().contains("limit") { format!("response is bigger than {} MB", r.max / 1_000_000) } else { s }
    })?;
    Ok(Resp { status, body, headers })
}

/// Streams a download into a new file (never overwrites). Returns the bytes written.
pub fn download(r: &Req, dest: &std::path::Path) -> Result<(u16, u64), String> {
    let resp = fetch(r, 300)?;
    let status = resp.status().as_u16();
    if status >= 400 {
        return Ok((status, 0));
    }
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let mut rd = resp.into_body().into_reader().take(r.max as u64 + 1);
    let n = std::io::copy(&mut rd, &mut f).map_err(|e| e.to_string())?;
    f.flush().map_err(|e| e.to_string())?;
    if n > r.max as u64 {
        return Err(format!("download is bigger than {} MB; partial file left at {}", r.max / 1_000_000, dest.display()));
    }
    Ok((status, n))
}

// ---- tokens ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    GitHub,
    GitLab,
}

pub struct Token {
    pub value: String,
    pub source: String,
}

/// `[export] NAME=value` lines; quotes and comments handled.
pub fn parse_secrets(text: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for l in text.lines() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let l = l.strip_prefix("export ").unwrap_or(l).trim();
        if let Some((k, v)) = l.split_once('=') {
            let v = v.trim();
            let v = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')).or_else(|| v.strip_prefix('\'').and_then(|x| x.strip_suffix('\''))).unwrap_or(v);
            m.insert(k.trim().to_string(), v.to_string());
        }
    }
    m
}

/// Contents of `~/.secrets` if it is a plain file owned by this user with mode 0600; `Err` says why not.
fn secrets_file() -> Result<Option<HashMap<String, String>>, String> {
    let Some(home) = std::env::var_os("HOME") else { return Ok(None) };
    let p = std::path::PathBuf::from(home).join(".secrets");
    let Ok(md) = std::fs::symlink_metadata(&p) else { return Ok(None) };
    let me = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX);
    if !md.is_file() || md.uid() != me {
        return Err("~/.secrets is not a plain file of yours; ignored".into());
    }
    let mode = md.mode() & 0o777;
    if mode != 0o600 {
        return Err(format!("~/.secrets has mode {mode:o}, not 600; ignored (chmod 600 ~/.secrets)"));
    }
    Ok(std::fs::read_to_string(&p).ok().map(|t| parse_secrets(&t)))
}

fn names(k: Kind) -> &'static [&'static str] {
    match k {
        Kind::GitHub => &["GITHUB_TOKEN", "GH_TOKEN"],
        Kind::GitLab => &["GITLAB_TOKEN"],
    }
}

fn cli_token(k: Kind, host: &str) -> Option<String> {
    if std::env::var_os("FORGE_NO_CLI").is_some() {
        return None;
    }
    let host = host.split(':').next().unwrap_or(host);
    let (bin, args): (&str, Vec<&str>) = match k {
        Kind::GitHub => ("gh", vec!["auth", "token", "--hostname", host]),
        Kind::GitLab => ("glab", vec!["config", "get", "token", "--host", host]),
    };
    let mut c = std::process::Command::new(bin).args(&args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().ok()?;
    let start = std::time::Instant::now();
    let st = loop {
        match c.try_wait().ok()? {
            Some(s) => break s,
            None if start.elapsed() > Duration::from_secs(5) => {
                let _ = c.kill();
                let _ = c.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    if !st.success() {
        return None;
    }
    let mut s = String::new();
    c.stdout.take()?.take(4096).read_to_string(&mut s).ok()?;
    let t = s.trim();
    (t.len() >= 8 && t.len() < 400 && !t.contains(char::is_whitespace)).then(|| t.to_string())
}

static CACHE: Mutex<Option<HashMap<String, Option<(String, String)>>>> = Mutex::new(None);

/// Finds a token for this provider and host: environment, then `~/.secrets`, then the `gh`/`glab` credential.
/// The second value explains why there is none (for error messages); it never contains a secret.
pub fn token(k: Kind, host: &str) -> (Option<Token>, Option<String>) {
    let key = format!("{k:?}|{host}");
    if let Some((v, src)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&key)).cloned().flatten() {
        return (Some(Token { value: v, source: src }), None);
    }
    let mut why = None;
    let mut found: Option<(String, String)> = None;
    for n in names(k) {
        match std::env::var(n) {
            Ok(v) if !v.trim().is_empty() => {
                found = Some((v.trim().to_string(), format!("env {n}")));
                break;
            }
            _ => {}
        }
    }
    if found.is_none() {
        match secrets_file() {
            Ok(Some(m)) => {
                for n in names(k) {
                    if let Some(v) = m.get(*n).filter(|v| !v.is_empty()) {
                        found = Some((v.clone(), format!("~/.secrets {n}")));
                        break;
                    }
                }
            }
            Ok(None) => {}
            Err(e) => why = Some(e),
        }
    }
    if found.is_none() {
        found = cli_token(k, host).map(|v| (v, if k == Kind::GitHub { "gh credential".into() } else { "glab credential".into() }));
    }
    match found {
        Some((v, src)) => {
            register_secret(&v);
            CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key, Some((v.clone(), src.clone())));
            (Some(Token { value: v, source: src }), None)
        }
        None => (None, why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn splits_urls() {
        assert_eq!(split_url("https://api.github.com/repos/x"), Some(("https", "api.github.com", "api.github.com")));
        assert_eq!(split_url("http://127.0.0.1:8080/a?b"), Some(("http", "127.0.0.1:8080", "127.0.0.1")));
        assert_eq!(split_url("https://user:pw@host.example:8443/x"), Some(("https", "host.example:8443", "host.example")));
        assert!(split_url("nonsense").is_none());
    }

    #[test]
    fn parses_secrets_file() {
        let m = parse_secrets("# c\nexport GITHUB_TOKEN=\"abc\"\nGITLAB_TOKEN='def'\n\nOTHER = x y\n");
        assert_eq!(m["GITHUB_TOKEN"], "abc");
        assert_eq!(m["GITLAB_TOKEN"], "def");
        assert_eq!(m["OTHER"], "x y");
    }

    #[test]
    fn secrets_file_needs_mode_600() {
        let _g = crate::text::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = std::env::temp_dir().join(format!("forge-home-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let f = home.join(".secrets");
        std::fs::write(&f, format!("GITLAB_TOKEN={}{}\n", "glpat-", "fakefakefakefake1234")).unwrap();
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::set_var("FORGE_NO_CLI", "1");
            std::env::remove_var("GITLAB_TOKEN");
        }
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        let (t, why) = token(Kind::GitLab, "gitlab.example.com");
        assert!(t.is_none() && why.unwrap().contains("mode 644"));
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        let (t, _) = token(Kind::GitLab, "gitlab.example.com");
        assert_eq!(t.unwrap().source, "~/.secrets GITLAB_TOKEN");
    }
}
