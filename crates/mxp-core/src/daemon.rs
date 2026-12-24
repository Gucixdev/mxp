//! One memory: a single background `mxp --serve` holds the hub (servers, call log, events, dashboard). The stdio
//! gateway of every client session only forwards its four tools to it over the loopback REST API, so a call made
//! from any session shows in the one dashboard and a server is started once, not once per session.
//! The client is a few lines of HTTP/1.1 over a TcpStream: the daemon answers on loopback with a known length.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[derive(Clone)]
pub struct Link {
    port: u16,
    token: String,
    /// Header lines that say which session speaks (set by a gateway, empty for other clients).
    pub extra: String,
}

pub enum Fail {
    /// Nothing was sent: the daemon is not there.
    Connect(String),
    /// The request went out; whether it ran is unknown, so it is never repeated.
    Io(String),
}

fn info(dir: &Path) -> Option<(u32, u16, String)> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("rest.json")).ok()?).ok()?;
    Some((v["pid"].as_u64()? as u32, u16::try_from(v["port"].as_u64()?).ok()?, v["token"].as_str()?.to_string()))
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// The pid and port `rest.json` names, if that process still exists. The token in the file is not read out.
pub fn live_rest(dir: &Path) -> Option<(u32, u16)> {
    info(dir).filter(|(pid, _, _)| alive(*pid)).map(|(pid, port, _)| (pid, port))
}

/// Every hub of this state folder is told by one small file, `hub-<pid>.port` (the port, no token), so a dashboard can
/// name the others. Files of processes that are gone are dropped here.
pub fn announce(dir: &Path, port: u16) {
    let _ = std::fs::create_dir_all(dir);
    for (pid, _) in listed(dir) {
        if !alive(pid) {
            let _ = std::fs::remove_file(dir.join(format!("hub-{pid}.port")));
        }
    }
    let _ = std::fs::write(dir.join(format!("hub-{}.port", std::process::id())), port.to_string());
}

fn listed(dir: &Path) -> Vec<(u32, u16)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let pid = name.strip_prefix("hub-")?.strip_suffix(".port")?.parse::<u32>().ok()?;
            let port = std::fs::read_to_string(e.path()).ok()?.trim().parse::<u16>().ok()?;
            Some((pid, port))
        })
        .collect()
}

/// Other live hubs on this state folder (pid, port) besides `own`: the one `rest.json` names and the announced ones.
pub fn other_daemons(dir: &Path, own: u32) -> Vec<(u32, u16)> {
    let mut v: Vec<(u32, u16)> = live_rest(dir).into_iter().chain(listed(dir).into_iter().filter(|(p, _)| alive(*p))).filter(|(p, _)| *p != own).collect();
    v.sort_by_key(|(p, port)| (*port, *p));
    v.dedup();
    v
}

pub fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn unchunk(b: &[u8]) -> Vec<u8> {
    let (mut out, mut i) = (Vec::new(), 0);
    while let Some(p) = b[i..].windows(2).position(|w| w == b"\r\n") {
        let size = std::str::from_utf8(&b[i..i + p]).ok().and_then(|s| usize::from_str_radix(s.split(';').next().unwrap_or("").trim(), 16).ok()).unwrap_or(0);
        i += p + 2;
        if size == 0 || i + size > b.len() {
            break;
        }
        out.extend_from_slice(&b[i..i + size]);
        i += size + 2;
    }
    out
}

impl Link {
    /// The daemon of this state dir, if one answers (a 503 from readyz means a server is hung, the daemon is up).
    pub async fn open(dir: &Path) -> Option<Link> {
        let (pid, port, token) = info(dir)?;
        if !Path::new(&format!("/proc/{pid}")).exists() {
            return None;
        }
        let l = Link { port, token, extra: String::new() };
        matches!(l.request("GET", "/v1/readyz", None).await, Ok((200 | 503, _))).then_some(l)
    }

    /// `open`, and if nobody answers, start `mxp --serve` and wait for it (a second starter loses the lock and exits).
    pub async fn ensure(dir: &Path, config: Option<&Path>) -> Option<Link> {
        if let Some(l) = Link::open(dir).await {
            return Some(l);
        }
        spawn(dir, config)?;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if let Some(l) = Link::open(dir).await {
                return Some(l);
            }
        }
        None
    }

    pub async fn request(&self, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), Fail> {
        self.request_as(method, path, body, "").await
    }

    /// `request` with more header lines (whole lines ending in CRLF), e.g. `agent_line`.
    pub async fn request_as(&self, method: &str, path: &str, body: Option<&str>, more: &str) -> Result<(u16, String), Fail> {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).await.map_err(|e| Fail::Connect(e.to_string()))?;
        let body = body.unwrap_or("");
        let req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nx-mxp-token: {}\r\n{}{more}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", self.port, self.token, self.extra, body.len());
        s.write_all(req.as_bytes()).await.map_err(|e| Fail::Io(e.to_string()))?;
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.map_err(|e| Fail::Io(e.to_string()))?;
        let cut = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| Fail::Io("no answer from the mxp daemon".into()))?;
        let head = String::from_utf8_lossy(&raw[..cut]).to_string();
        let code = head.split(' ').nth(1).and_then(|c| c.parse().ok()).ok_or_else(|| Fail::Io(format!("bad answer from the mxp daemon: {}", head.lines().next().unwrap_or(""))))?;
        let rest = &raw[cut + 4..];
        let bytes = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") { unchunk(rest) } else { rest.to_vec() };
        Ok((code, String::from_utf8_lossy(&bytes).into_owned()))
    }
}

fn spawn(dir: &Path, config: Option<&Path>) -> Option<()> {
    use std::os::unix::process::CommandExt;
    std::fs::create_dir_all(dir).ok()?;
    let exe = std::env::current_exe().ok()?;
    let exe = exe.to_string_lossy();
    // after the binary was replaced on disk the link reads "... (deleted)"; the new file sits at the same path
    let exe = PathBuf::from(exe.strip_suffix(" (deleted)").unwrap_or(&exe));
    let log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("daemon.log")).ok()?;
    let mut c = std::process::Command::new(exe);
    c.arg("--serve");
    if let Some(p) = config {
        c.arg(p);
    }
    // its own process group: it must outlive the session that happened to start it
    c.stdin(Stdio::null()).stdout(log.try_clone().ok()?).stderr(log).process_group(0).spawn().ok().map(drop)
}

/// The daemon takes this lock before it serves anything, so two starters never run two hubs. Keep the file alive.
pub fn lock_daemon(dir: &Path) -> Option<std::fs::File> {
    let _ = std::fs::create_dir_all(dir);
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("serve.lock")).ok()?;
    f.try_lock().ok()?;
    let _ = std::fs::write(dir.join("daemon.pid"), std::process::id().to_string());
    Some(f)
}

/// Header lines naming this session: a random UUID drawn now (a process id is reused and says nothing across restarts),
/// the process id for debugging, the program that started it (its parent's name, e.g. `claude`) and the folder it works
/// in. Names only, nothing from the conversation. If `/dev/urandom` cannot be read the session is `p<pid>-<nanos>`: a
/// session label does not fail closed, only the agent ids do.
fn identity() -> String {
    let w = identity_who();
    format!("x-mxp-session: {}\r\nx-mxp-pid: {}\r\nx-mxp-client: {}\r\nx-mxp-project: {}\r\n", w.id, w.pid, w.client, w.project)
}

/// This process as a caller: what a gateway that keeps its hub in-process reports for its own calls.
pub fn local_who() -> &'static crate::activity::Who {
    static W: std::sync::OnceLock<crate::activity::Who> = std::sync::OnceLock::new();
    W.get_or_init(identity_who)
}

fn identity_who() -> crate::activity::Who {
    let ppid = std::fs::read_to_string("/proc/self/stat").ok().and_then(|s| s.rsplit_once(')').and_then(|(_, r)| r.split_whitespace().nth(1).map(String::from))).unwrap_or_default();
    let client = std::fs::read_to_string(format!("/proc/{ppid}/comm")).unwrap_or_default();
    let project = std::env::current_dir().ok().and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
    let c = crate::activity::Who::clean;
    let pid = std::process::id();
    let session = crate::agents::uuid_v4().unwrap_or_else(|| format!("p{pid}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
    crate::activity::Who { id: c(&session), client: c(client.trim()), project: c(&project), pid: pid.to_string(), ..Default::default() }
}

/// The header line for an agent id a call carries, or nothing. The value is cut to plain visible ASCII (40 characters),
/// so a value from a model cannot add a header line; whether it is a registered id is the daemon's business.
pub fn agent_line(agent: Option<&str>) -> String {
    let a = agent.map(crate::activity::Who::clean).unwrap_or_default();
    if a.is_empty() { String::new() } else { format!("x-mxp-agent: {a}\r\n") }
}

/// What a gateway holds when it is a client of the daemon.
pub struct Remote {
    dir: PathBuf,
    config: Option<PathBuf>,
    link: tokio::sync::Mutex<Link>,
}

impl Remote {
    pub fn new(dir: PathBuf, config: Option<PathBuf>, mut link: Link) -> Self {
        link.extra = identity();
        Self { dir, config, link: tokio::sync::Mutex::new(link) }
    }

    /// One request; if the daemon is gone (connect refused) it is started again and the request goes out once more.
    pub async fn req(&self, method: &str, path: &str, body: Option<&str>) -> Result<(u16, String), String> {
        self.req_as(method, path, body, None).await
    }

    /// `req` on behalf of an agent id the caller states (sent as `x-mxp-agent`).
    pub async fn req_as(&self, method: &str, path: &str, body: Option<&str>, agent: Option<&str>) -> Result<(u16, String), String> {
        let more = agent_line(agent);
        let l = self.link.lock().await.clone();
        match l.request_as(method, path, body, &more).await {
            Ok(r) => Ok(r),
            Err(Fail::Io(e)) => Err(e),
            Err(Fail::Connect(_)) => {
                let n = Link::ensure(&self.dir, self.config.as_deref()).await.ok_or("the mxp daemon is gone and did not start again (see daemon.log in the state dir)")?;
                let mut n = n;
                n.extra = l.extra.clone();
                *self.link.lock().await = n.clone();
                n.request_as(method, path, body, &more).await.map_err(|e| match e {
                    Fail::Connect(e) | Fail::Io(e) => e,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encoding_keeps_unreserved_and_escapes_the_rest() {
        assert_eq!(enc("blender render-1.x~"), "blender%20render-1.x~");
        assert_eq!(enc("a&b=c/ł"), "a%26b%3Dc%2F%C5%82");
    }

    #[test]
    fn chunked_bodies_are_joined() {
        assert_eq!(unchunk(b"5\r\nhello\r\n6;x=1\r\n world\r\n0\r\n\r\n"), b"hello world");
        assert_eq!(unchunk(b"0\r\n\r\n"), b"");
    }

    #[test]
    fn rest_json_is_read_only_when_whole() {
        let d = std::env::temp_dir().join(format!("mxp-daemon-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(info(&d).is_none());
        std::fs::write(d.join("rest.json"), r#"{"pid":7,"port":9192,"token":"ab"}"#).unwrap();
        assert_eq!(info(&d), Some((7, 9192, "ab".into())));
        std::fs::write(d.join("rest.json"), r#"{"pid":7,"port":99999,"token":"ab"}"#).unwrap();
        assert!(info(&d).is_none());
    }

    fn header(id: &str, name: &str) -> String {
        let p = format!("{name}: ");
        id.lines().find_map(|l| l.strip_prefix(p.as_str())).unwrap_or("").to_string()
    }

    #[test]
    fn a_gateway_session_is_a_random_uuid_and_the_pid_stays_for_debugging() {
        let (a, b) = (identity(), identity());
        let (sa, sb) = (header(&a, "x-mxp-session"), header(&b, "x-mxp-session"));
        assert_eq!(sa.len(), 36, "{a}");
        assert!(crate::agents::valid_uuid(&sa) && crate::agents::valid_uuid(&sb));
        assert_ne!(sa, sb, "every gateway start draws its own");
        assert_eq!(header(&a, "x-mxp-pid"), std::process::id().to_string());
    }

    #[test]
    fn the_agent_header_is_one_clean_line() {
        assert_eq!(agent_line(None), "");
        assert_eq!(agent_line(Some("  ")), "");
        assert_eq!(agent_line(Some("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa")), "x-mxp-agent: aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa\r\n");
        let s = agent_line(Some("x\r\nx-mxp-token: stolen\r\n\r\nGET /"));
        assert_eq!(s.matches("\r\n").count(), 1, "a value cannot add a header line: {s:?}");
    }

    #[test]
    fn the_daemon_lock_is_taken_once() {
        let d = std::env::temp_dir().join(format!("mxp-lock-{}", std::process::id()));
        let a = lock_daemon(&d);
        assert!(a.is_some());
        assert!(lock_daemon(&d).is_none(), "a second daemon must not start");
        drop(a);
        assert!(lock_daemon(&d).is_some());
    }
}
