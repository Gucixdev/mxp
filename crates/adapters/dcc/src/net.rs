//! HTTP to a dcc-mcp gateway or a single host adapter, and where the token comes from.
//! The default is loopback only. Another host is reached only when it is named in `DCC_BRIDGE_HOSTS` and served over
//! https. The token is sent only to such a host, never followed through a redirect (redirects are off).

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::time::Duration;

use crate::text::register_secret;

pub struct Resp {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

pub const UA: &str = concat!("mxp-dcc/", env!("CARGO_PKG_VERSION"));
const MAX_BODY: u64 = 8_000_000;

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

/// Checks that a base URL may be used. Loopback over http or https; any other host only when listed in
/// `DCC_BRIDGE_HOSTS` (comma separated `host` or `host:port`) and over https.
pub fn check_base(url: &str) -> Result<String, String> {
    let url = url.trim().trim_end_matches('/');
    let (scheme, hp, host) = split_url(url).ok_or_else(|| format!("bad url {url:?}; use http://127.0.0.1:9765"))?;
    if url.split_once("://").map(|x| x.1.contains('@')).unwrap_or(false) {
        return Err("a url with user:password is refused; use DCC_MCP_API_KEY".into());
    }
    if scheme != "http" && scheme != "https" {
        return Err(format!("only http and https, not {scheme}"));
    }
    if is_loopback(host) {
        return Ok(url.to_string());
    }
    let listed = std::env::var("DCC_BRIDGE_HOSTS").unwrap_or_default().split(',').map(str::trim).any(|h| !h.is_empty() && (h == hp || h == host));
    if !listed {
        return Err(format!("{host} is not loopback and not in DCC_BRIDGE_HOSTS; refused"));
    }
    if scheme != "https" {
        return Err(format!("{host} must be reached over https"));
    }
    Ok(url.to_string())
}

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).timeout_global(Some(Duration::from_secs(secs))).build().into()
}

/// `GET` (no body) or `POST` (JSON body) with `Accept: application/json` and the token, if there is one.
pub fn send(method: &str, url: &str, json: Option<&str>, secs: u64) -> Result<Resp, String> {
    check_base(url.split_once("/v1/").map(|x| x.0).unwrap_or(url))?;
    let ag = agent(secs);
    let tok = token();
    macro_rules! common {
        ($b:expr) => {{
            let mut b = $b.header("User-Agent", UA).header("Accept", "application/json");
            if let Some(t) = &tok {
                b = b.header("Authorization", format!("Bearer {t}"));
            }
            b
        }};
    }
    let mut resp = if method == "POST" { common!(ag.post(url)).header("Content-Type", "application/json").send(json.unwrap_or("{}")) } else { common!(ag.get(url)).call() }.map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().with_config().limit(MAX_BODY).read_to_vec().map_err(|e| {
        let s = e.to_string();
        if s.to_lowercase().contains("limit") { "response is bigger than 8 MB".to_string() } else { s }
    })?;
    Ok(Resp { status, body })
}

// ---- token ----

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

/// Value of `name` from `~/.secrets`, only if that is a plain file of this user with mode 0600.
fn secrets_value(name: &str) -> Option<String> {
    let p = std::path::PathBuf::from(std::env::var_os("HOME")?).join(".secrets");
    let md = std::fs::symlink_metadata(&p).ok()?;
    let me = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX);
    if !md.is_file() || md.uid() != me || md.mode() & 0o777 != 0o600 {
        return None;
    }
    parse_secrets(&std::fs::read_to_string(&p).ok()?).remove(name).filter(|v| !v.is_empty())
}

/// The gateway token: `DCC_MCP_API_KEY` (the name dcc-mcp uses), then `~/.secrets`. Loopback gateways need none.
pub fn token() -> Option<String> {
    let t = match std::env::var("DCC_MCP_API_KEY") {
        Ok(v) if !v.trim().is_empty() => Some(v.trim().to_string()),
        _ => secrets_value("DCC_MCP_API_KEY"),
    }?;
    register_secret(&t);
    Some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::ENV_LOCK;

    #[test]
    fn splits_urls() {
        assert_eq!(split_url("http://127.0.0.1:9765/v1/x"), Some(("http", "127.0.0.1:9765", "127.0.0.1")));
        assert_eq!(split_url("https://u:p@h.example:8443/x"), Some(("https", "h.example:8443", "h.example")));
        assert!(split_url("nonsense").is_none());
    }

    #[test]
    fn loopback_is_allowed_other_hosts_need_a_listing_and_https() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { std::env::remove_var("DCC_BRIDGE_HOSTS") };
        assert!(check_base("http://127.0.0.1:9765").is_ok());
        assert!(check_base("http://localhost:9765/").is_ok());
        assert!(check_base("https://studio.example.com").unwrap_err().contains("not loopback"));
        unsafe { std::env::set_var("DCC_BRIDGE_HOSTS", "studio.example.com") };
        assert!(check_base("https://studio.example.com").is_ok());
        assert!(check_base("http://studio.example.com").unwrap_err().contains("https"));
        assert!(check_base("https://a:b@studio.example.com").is_err());
        unsafe { std::env::remove_var("DCC_BRIDGE_HOSTS") };
    }

    #[test]
    fn parses_secrets_file() {
        let m = parse_secrets("# c\nexport DCC_MCP_API_KEY=\"abc\"\nX='d'\n");
        assert_eq!((m["DCC_MCP_API_KEY"].as_str(), m["X"].as_str()), ("abc", "d"));
    }
}
