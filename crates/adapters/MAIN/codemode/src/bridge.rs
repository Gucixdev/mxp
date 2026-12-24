//! The bridge: code in the sandbox reaches the gateway's other tools through a Unix socket.
//!
//! The sandbox never sees the REST token or a network; it only gets one socket. Each line on it is a JSON
//! request, `{"op":"call","tool":"server.tool","args":{...}}` (or `describe`), and each answer is one line,
//! `{"ok":true,"value":...}` or `{"ok":false,"error":"..."}`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpStream, UnixListener, UnixStream};

/// Calls one run may make through the bridge.
pub const MAX_CALLS: usize = 200;
/// Tools the sandbox may not call: `run` would start a sandbox with a network, which is a way out of this one.
const DENIED: &[&str] = &["codemode.run", "codemode.tool"];

/// The gateway's REST API, from the environment that mxp gives to a trusted child.
pub struct Gateway {
    addr: String,
    token: String,
}

impl Gateway {
    pub fn from_env() -> Option<Arc<Gateway>> {
        Some(Arc::new(Gateway { addr: std::env::var("MXP_REST").ok()?, token: std::env::var("MXP_TOKEN").ok()? }))
    }

    /// One HTTP/1.0 request (so the answer is not chunked and ends at EOF).
    async fn http(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let req = format!(
            "{method} {path} HTTP/1.0\r\nHost: {}\r\nx-mxp-token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            self.addr,
            self.token,
            body.len()
        );
        let work = async {
            let mut s = TcpStream::connect(&self.addr).await.map_err(|e| format!("gateway {}: {e}", self.addr))?;
            s.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
            let mut buf = Vec::new();
            s.read_to_end(&mut buf).await.map_err(|e| e.to_string())?;
            Ok::<_, String>(buf)
        };
        let buf = tokio::time::timeout(Duration::from_secs(660), work).await.map_err(|_| "gateway did not answer".to_string())??;
        let text = String::from_utf8_lossy(&buf);
        let (head, rest) = text.split_once("\r\n\r\n").ok_or("gateway sent no answer")?;
        let code: u16 = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let v: Value = serde_json::from_str(rest).unwrap_or_else(|_| Value::String(rest.to_string()));
        if code / 100 == 2 {
            Ok(v)
        } else {
            Err(v.get("error").and_then(Value::as_str).map(String::from).unwrap_or_else(|| format!("gateway answered {code}: {rest}")))
        }
    }

    /// The result of a tool: its structured content if it has one, else its text. A tool that failed is an `Err`.
    pub async fn call(&self, tool: &str, args: Value) -> Result<Value, String> {
        let r = self.http("POST", "/v1/call", Some(&json!({"tool": tool, "args": args}))).await?;
        let text = r["content"].as_array().map(|a| a.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
        if r["isError"].as_bool() == Some(true) {
            return Err(if text.is_empty() { format!("{tool} failed") } else { text });
        }
        Ok(match r.get("structuredContent") {
            Some(s) if !s.is_null() => s.clone(),
            _ => Value::String(text),
        })
    }

    pub async fn describe(&self, tool: &str) -> Result<Value, String> {
        if !tool.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
            return Err(format!("not a tool name: {tool:?}"));
        }
        self.http("GET", &format!("/v1/describe?tool={tool}"), None).await
    }

    pub async fn catalog(&self) -> Result<Value, String> {
        self.http("GET", "/v1/catalog", None).await
    }
}

/// A socket that lives as long as one run, in a folder that the sandbox gets (main.ts and tools.d.ts go there too).
pub struct Bridge {
    pub dir: PathBuf,
    task: tokio::task::JoinHandle<()>,
}

static SEQ: AtomicUsize = AtomicUsize::new(0);

impl Bridge {

    /// `allow_own`: the code may call `own.NAME` (an own tool of codemode); an own tool's bridge says no, so that tools cannot loop.
    pub fn start(gw: Option<Arc<Gateway>>, allow_own: bool) -> std::io::Result<Bridge> {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(std::env::temp_dir).join("mxp-bridge");
        std::fs::create_dir_all(&base)?;
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700))?;
        let dir = base.join(format!("{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&dir)?;
        let listener = UnixListener::bind(dir.join("s"))?;
        let calls = Arc::new(AtomicUsize::new(0));
        let task = tokio::spawn(async move {
            while let Ok((c, _)) = listener.accept().await {
                tokio::spawn(serve(c, gw.clone(), calls.clone(), allow_own));
            }
        });
        Ok(Bridge { dir, task })
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn serve(c: UnixStream, gw: Option<Arc<Gateway>>, calls: Arc<AtomicUsize>, allow_own: bool) {
    let (r, mut w) = c.into_split();
    let mut lines = BufReader::new(r).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let ans = match answer(&line, &gw, &calls, allow_own).await {
            Ok(v) => json!({"ok": true, "value": v}),
            Err(e) => json!({"ok": false, "error": e}),
        };
        if w.write_all(format!("{ans}\n").as_bytes()).await.is_err() {
            break;
        }
    }
}

async fn answer(line: &str, gwa: &Option<Arc<Gateway>>, calls: &AtomicUsize, allow_own: bool) -> Result<Value, String> {
    let req: Value = serde_json::from_str(line).map_err(|e| format!("bad request: {e}"))?;
    // omniapi needs no gateway: the keys stay on this side, the sandbox only gets the answer
    if let Some(o) = req["op"].as_str().filter(|o| o.starts_with("omni.")) {
        if calls.fetch_add(1, Ordering::Relaxed) >= MAX_CALLS {
            return Err(format!("more than {MAX_CALLS} tool calls in one run"));
        }
        return crate::omni::op(o, &req).await;
    }
    let gw = gwa.as_deref().ok_or("no gateway: codemode was not started by mxp (MXP_REST is not set)")?;
    let tool = req["tool"].as_str().unwrap_or("");
    if let Some(n) = tool.strip_prefix("own.") {
        if !allow_own {
            return Err("an own tool cannot call another own tool".into());
        }
        if calls.fetch_add(1, Ordering::Relaxed) >= MAX_CALLS {
            return Err(format!("more than {MAX_CALLS} tool calls in one run"));
        }
        return crate::store::run(n, req.get("args").cloned().unwrap_or(json!({})), gwa.clone(), true).await;
    }
    if DENIED.contains(&tool) {
        return Err(format!("{tool} cannot be called from inside the sandbox"));
    }
    if calls.fetch_add(1, Ordering::Relaxed) >= MAX_CALLS {
        return Err(format!("more than {MAX_CALLS} tool calls in one run"));
    }
    match req["op"].as_str() {
        Some("call") => gw.call(tool, req.get("args").cloned().unwrap_or(json!({}))).await,
        Some("describe") => gw.describe(tool).await,
        x => Err(format!("unknown op {x:?}")),
    }
}
