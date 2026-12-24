//! One child MCP server over stdio: lazy start, state machine, per-call deadline, heartbeat, idle stop.
//!
//! States: cold (not running) -> starting -> ready (busy while a call is in flight);
//! hung (a call or heartbeat got no answer, the process was killed); dead (exited by itself).
//! A hung/dead/cold child is started again by the next call.

use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json, value::RawValue};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{broadcast, mpsc, oneshot};

use crate::config::{ServerCfg, Tier};

/// Port and token of this gateway's REST API. A trusted child gets them as MXP_REST and MXP_TOKEN,
/// so that codemode can reach the other servers' tools for the code it runs. Untrusted children get nothing.
/// The token a child gets is `token.name`: the gateway knows which server a call comes from (see `chain`).
pub static REST: Mutex<Option<(u16, String)>> = Mutex::new(None);

pub const MODERN: &str = "2026-07-28";
pub const LEGACY: &str = "2025-06-18";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Cold,
    Starting,
    Ready,
    Hung,
    Dead,
}

#[derive(Debug, Clone)]
pub enum CallErr {
    /// Could not start the process or finish the handshake.
    Start(String),
    /// No answer within the deadline; the process was killed.
    Timeout(Duration),
    /// The process went away while the call was in flight.
    Gone(String),
    /// The child answered with a JSON-RPC error.
    Rpc(String),
}
impl std::fmt::Display for CallErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallErr::Start(e) => write!(f, "start failed: {e}"),
            CallErr::Timeout(d) => write!(f, "no answer within {} s, process killed, next call starts it again", d.as_secs()),
            CallErr::Gone(e) => write!(f, "process went away: {e}"),
            CallErr::Rpc(e) => write!(f, "{e}"),
        }
    }
}

type Reply = Result<Box<RawValue>, CallErr>;
type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>>;

struct Live {
    pid: u32,
    epoch: u64,
    tx: mpsc::UnboundedSender<String>,
    pending: Pending,
    next: AtomicU64,
    modern: AtomicBool,
    kill: Mutex<Option<oneshot::Sender<()>>>,
    stderr: Arc<Mutex<VecDeque<String>>>,
    started: Instant,
}
impl Live {
    fn kill(&self) {
        if let Some(k) = self.kill.lock().unwrap().take() {
            let _ = k.send(());
        }
    }
}

#[derive(Default)]
struct Meta {
    state: Option<State>,
    last_used: Option<Instant>,
    last_beat: Option<Instant>,
    spawn_ms: Option<u64>,
    calls: u64,
    errors: u64,
    restarts: u64,
    last_call_ms: Option<u64>,
    last_error: Option<String>,
    inflight: HashMap<u64, (String, Instant)>,
    stderr_tail: Vec<String>,
}

#[derive(Serialize, Clone)]
pub struct Snap {
    pub name: String,
    pub state: &'static str,
    pub tier: Tier,
    pub about: String,
    pub pid: Option<u32>,
    pub protocol: Option<&'static str>,
    pub uptime_s: Option<u64>,
    pub idle_s: Option<u64>,
    pub idle_limit_s: u64,
    pub spawn_ms: Option<u64>,
    pub calls: u64,
    pub errors: u64,
    pub restarts: u64,
    pub last_call_ms: Option<u64>,
    pub last_error: Option<String>,
    pub inflight: Vec<Value>,
    pub stderr_tail: Vec<String>,
}

pub struct Child {
    pub cfg: ServerCfg,
    wrap: Vec<String>,
    meta: Mutex<Meta>,
    live: Mutex<Option<Arc<Live>>>,
    spawn_lock: tokio::sync::Mutex<()>,
    events: broadcast::Sender<String>,
    epoch: AtomicU64,
    call_seq: AtomicU64,
}

#[derive(Deserialize)]
struct Incoming {
    id: Option<Value>,
    method: Option<String>,
    result: Option<Box<RawValue>>,
    error: Option<ErrObj>,
}
#[derive(Deserialize)]
struct ErrObj {
    code: i64,
    message: String,
}

fn now_s() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Child {
    pub fn new(cfg: ServerCfg, tier_wrap: Vec<String>, events: broadcast::Sender<String>) -> Arc<Self> {
        let wrap = if cfg.wrap.is_empty() { tier_wrap } else { cfg.wrap.clone() };
        let c = Arc::new(Self {
            cfg,
            wrap,
            meta: Mutex::new(Meta { state: Some(State::Cold), ..Default::default() }),
            live: Mutex::new(None),
            spawn_lock: tokio::sync::Mutex::new(()),
            events,
            epoch: AtomicU64::new(0),
            call_seq: AtomicU64::new(0),
        });
        c
    }

    fn emit(&self, state: &str, detail: &str) {
        let _ = self.events.send(json!({"ts": now_s(), "server": self.cfg.name, "state": state, "detail": detail}).to_string());
    }

    fn set_state(&self, s: State, detail: &str) {
        self.meta.lock().unwrap().state = Some(s);
        self.emit(&format!("{s:?}").to_lowercase(), detail);
    }

    pub fn state(&self) -> State {
        self.meta.lock().unwrap().state.unwrap_or(State::Cold)
    }

    pub fn snapshot(&self) -> Snap {
        let live = self.live.lock().unwrap().clone();
        let m = self.meta.lock().unwrap();
        let st = m.state.unwrap_or(State::Cold);
        let shown = if st == State::Ready && !m.inflight.is_empty() { "busy" } else { state_name(st) };
        let tail = live.as_ref().map(|l| l.stderr.lock().unwrap().iter().cloned().collect()).unwrap_or_else(|| m.stderr_tail.clone());
        Snap {
            name: self.cfg.name.clone(),
            state: shown,
            tier: self.cfg.tier,
            about: self.cfg.about.clone(),
            pid: live.as_ref().map(|l| l.pid),
            protocol: live.as_ref().map(|l| if l.modern.load(Ordering::Relaxed) { MODERN } else { LEGACY }),
            uptime_s: live.as_ref().map(|l| l.started.elapsed().as_secs()),
            idle_s: m.last_used.map(|t| t.elapsed().as_secs()).filter(|_| live.is_some()),
            idle_limit_s: self.cfg.idle_s,
            spawn_ms: m.spawn_ms,
            calls: m.calls,
            errors: m.errors,
            restarts: m.restarts,
            last_call_ms: m.last_call_ms,
            last_error: m.last_error.clone(),
            inflight: m.inflight.values().map(|(t, s)| json!({"tool": t, "running_s": s.elapsed().as_secs()})).collect(),
            stderr_tail: tail,
        }
    }

    // ---- start ----

    fn command(&self, wrap: &[String]) -> Command {
        let c = &self.cfg;
        let mut cmd;
        if !wrap.is_empty() {
            // an external isolation layer: it gets the real command as its trailing argv
            cmd = Command::new(&wrap[0]);
            cmd.args(&wrap[1..]).arg(&c.command).args(&c.args).envs(&c.env);
            if let Some(d) = &c.cwd {
                cmd.current_dir(d);
            }
        } else if c.tier == Tier::Untrusted {
            cmd = Command::new("bwrap");
            let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
            cmd.args(["--ro-bind", "/", "/", "--tmpfs", &home, "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp"]);
            cmd.args(["--unshare-pid", "--unshare-ipc", "--unshare-uts", "--die-with-parent", "--clearenv"]);
            if !c.net {
                cmd.arg("--unshare-net");
            }
            for p in &c.ro {
                cmd.arg("--ro-bind").arg(p).arg(p);
            }
            for p in &c.rw {
                cmd.arg("--bind").arg(p).arg(p);
            }
            let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
            cmd.args(["--setenv", "PATH", &path, "--setenv", "HOME", &home, "--setenv", "LANG", "C.UTF-8"]);
            for (k, v) in &c.env {
                cmd.args(["--setenv", k, v]);
            }
            if let Some(d) = &c.cwd {
                cmd.arg("--chdir").arg(d);
            }
            cmd.arg("--").arg(&c.command).args(&c.args);
        } else {
            cmd = Command::new(&c.command);
            cmd.args(&c.args).envs(&c.env);
            if let Some((port, token)) = REST.lock().unwrap().as_ref() {
                cmd.env("MXP_REST", format!("127.0.0.1:{port}")).env("MXP_TOKEN", format!("{token}.{}", self.cfg.name));
            }
            if let Some(d) = &c.cwd {
                cmd.current_dir(d);
            }
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        cmd
    }

    fn spawn_process(self: &Arc<Self>) -> Result<Arc<Live>, CallErr> {
        let mut ch = self.command(&self.wrap).spawn().map_err(|e| CallErr::Start(format!("{}: {e}", self.cfg.command)))?;
        let epoch = self.epoch.fetch_add(1, Ordering::SeqCst) + 1;
        let pid = ch.id().unwrap_or(0);
        let (mut stdin, stdout, stderr) = (ch.stdin.take().unwrap(), ch.stdout.take().unwrap(), ch.stderr.take().unwrap());
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let (ktx, krx) = oneshot::channel::<()>();
        let pending: Pending = Arc::default();
        let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
        let live = Arc::new(Live {
            pid,
            epoch,
            tx: tx.clone(),
            pending: pending.clone(),
            next: AtomicU64::new(1),
            modern: AtomicBool::new(false),
            kill: Mutex::new(Some(ktx)),
            stderr: tail.clone(),
            started: Instant::now(),
        });

        tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.write_all(b"\n").await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
        });

        let me = self.clone();
        let reply_tx = tx;
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(m) = serde_json::from_str::<Incoming>(&line) else { continue };
                match (m.method, m.id) {
                    // a request from the child (sampling, roots...): not supported through the gateway
                    (Some(_), Some(id)) => {
                        let _ = reply_tx.send(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"not supported by mxp gateway"}}).to_string());
                    }
                    (Some(method), None) => {
                        if method == "notifications/tools/list_changed" {
                            me.emit("tools_changed", "");
                        }
                    }
                    (None, Some(id)) => {
                        let Some(id) = id.as_u64() else { continue };
                        let Some(tx) = pending.lock().unwrap().remove(&id) else { continue };
                        let r = match (m.result, m.error) {
                            (Some(r), _) => Ok(r),
                            (None, Some(e)) => Err(CallErr::Rpc(format!("{} (code {})", e.message, e.code))),
                            (None, None) => Err(CallErr::Rpc("empty reply".into())),
                        };
                        let _ = tx.send(r);
                    }
                    _ => {}
                }
            }
        });

        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let mut t = tail.lock().unwrap();
                if t.len() >= 20 {
                    t.pop_front();
                }
                t.push_back(l.chars().take(300).collect());
            }
        });

        let me = self.clone();
        let l2 = live.clone();
        tokio::spawn(async move {
            let mut krx = krx;
            let status = tokio::select! {
                s = ch.wait() => s.map(|s| s.to_string()).unwrap_or_else(|e| e.to_string()),
                _ = &mut krx => { let _ = ch.kill().await; let _ = ch.wait().await; "killed".into() }
            };
            // fail every call still waiting
            let waiting: Vec<_> = l2.pending.lock().unwrap().drain().collect();
            for (_, w) in waiting {
                let _ = w.send(Err(CallErr::Gone(status.clone())));
            }
            me.on_exit(&l2, &status);
        });
        Ok(live)
    }

    fn on_exit(&self, live: &Arc<Live>, status: &str) {
        let mut cur = self.live.lock().unwrap();
        if cur.as_ref().is_some_and(|c| c.epoch == live.epoch) {
            *cur = None;
            let mut m = self.meta.lock().unwrap();
            m.stderr_tail = live.stderr.lock().unwrap().iter().cloned().collect();
            if matches!(m.state, Some(State::Ready) | Some(State::Starting)) {
                m.state = Some(State::Dead);
                m.last_error = Some(format!("exited: {status}"));
                drop(m);
                drop(cur);
                self.emit("dead", status);
            }
        }
    }

    async fn rpc_on(&self, live: &Live, method: &str, mut params: Value, dur: Duration) -> Reply {
        if live.modern.load(Ordering::Relaxed) {
            if let Some(o) = params.as_object_mut() {
                o.insert(
                    "_meta".into(),
                    json!({"io.modelcontextprotocol/protocolVersion": MODERN,
                           "io.modelcontextprotocol/clientCapabilities": {},
                           "io.modelcontextprotocol/clientInfo": {"name": "mxp", "version": env!("CARGO_PKG_VERSION")}}),
                );
            }
        }
        let id = live.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        live.pending.lock().unwrap().insert(id, tx);
        let msg = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string();
        if live.tx.send(msg).is_err() {
            live.pending.lock().unwrap().remove(&id);
            return Err(CallErr::Gone("stdin closed".into()));
        }
        match tokio::time::timeout(dur, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(CallErr::Gone("reply channel dropped".into())),
            Err(_) => {
                live.pending.lock().unwrap().remove(&id);
                Err(CallErr::Timeout(dur))
            }
        }
    }

    async fn handshake(&self, live: &Live) -> Result<(), CallErr> {
        let probe = Duration::from_secs(self.cfg.start_timeout_s.clamp(1, 5));
        // 2026-07-28 servers answer server/discover; older ones answer with an error or not at all
        live.modern.store(true, Ordering::Relaxed);
        let modern = match self.rpc_on(live, "server/discover", json!({}), probe).await {
            Ok(r) => serde_json::from_str::<Value>(r.get()).ok().and_then(|v| v.get("supportedVersions").cloned()).map(|v| v.to_string().contains(MODERN)).unwrap_or(false),
            Err(_) => false,
        };
        live.modern.store(modern, Ordering::Relaxed);
        if modern {
            return Ok(());
        }
        let init = json!({"protocolVersion": LEGACY, "capabilities": {}, "clientInfo": {"name": "mxp", "version": env!("CARGO_PKG_VERSION")}});
        self.rpc_on(live, "initialize", init, Duration::from_secs(self.cfg.start_timeout_s.max(1))).await.map_err(|e| CallErr::Start(format!("initialize: {e}")))?;
        let _ = live.tx.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string());
        Ok(())
    }

    async fn live(self: &Arc<Self>) -> Result<Arc<Live>, CallErr> {
        if let Some(l) = self.live.lock().unwrap().clone() {
            return Ok(l);
        }
        let _g = self.spawn_lock.lock().await;
        if let Some(l) = self.live.lock().unwrap().clone() {
            return Ok(l);
        }
        let t0 = Instant::now();
        let was = self.state();
        if matches!(was, State::Hung | State::Dead) {
            self.meta.lock().unwrap().restarts += 1;
        }
        self.set_state(State::Starting, "");
        let live = match self.spawn_process() {
            Ok(l) => l,
            Err(e) => return Err(self.fail_start(e)),
        };
        *self.live.lock().unwrap() = Some(live.clone());
        let hs = tokio::time::timeout(Duration::from_secs(self.cfg.start_timeout_s.max(1) + 5), self.handshake(&live)).await;
        match hs {
            Ok(Ok(())) => {
                let ms = t0.elapsed().as_millis() as u64;
                {
                    let mut m = self.meta.lock().unwrap();
                    m.spawn_ms = Some(ms);
                    m.last_used = Some(Instant::now());
                    m.last_beat = Some(Instant::now());
                }
                self.set_state(State::Ready, &format!("started in {ms} ms, protocol {}", if live.modern.load(Ordering::Relaxed) { MODERN } else { LEGACY }));
                Ok(live)
            }
            other => {
                let e = match other {
                    Ok(Err(e)) => e,
                    _ => CallErr::Start("handshake timed out".into()),
                };
                live.kill();
                *self.live.lock().unwrap() = None;
                Err(self.fail_start(e))
            }
        }
    }

    fn fail_start(&self, e: CallErr) -> CallErr {
        let mut m = self.meta.lock().unwrap();
        m.errors += 1;
        m.last_error = Some(e.to_string());
        m.state = Some(State::Dead);
        drop(m);
        self.emit("dead", &e.to_string());
        e
    }

    /// Kill the process and set the resting state (cold after idle/stop, hung after no answer).
    pub fn stop(&self, to: State, why: &str) {
        let live = self.live.lock().unwrap().take();
        if let Some(l) = live {
            self.meta.lock().unwrap().stderr_tail = l.stderr.lock().unwrap().iter().cloned().collect();
            l.kill();
        }
        self.set_state(to, why);
    }

    // ---- calls ----

    async fn request(self: &Arc<Self>, method: &str, params: Value, dur: Duration, label: &str) -> Result<Box<RawValue>, CallErr> {
        let live = self.live().await?;
        let seq = self.call_seq.fetch_add(1, Ordering::Relaxed);
        {
            let mut m = self.meta.lock().unwrap();
            m.inflight.insert(seq, (label.to_string(), Instant::now()));
        }
        let t0 = Instant::now();
        let r = self.rpc_on(&live, method, params, dur).await;
        let ms = t0.elapsed().as_millis() as u64;
        {
            let mut m = self.meta.lock().unwrap();
            m.inflight.remove(&seq);
            m.last_used = Some(Instant::now());
            m.calls += 1;
            m.last_call_ms = Some(ms);
            if let Err(e) = &r {
                m.errors += 1;
                m.last_error = Some(e.to_string());
            }
        }
        if let Err(CallErr::Timeout(_)) = &r {
            // only the process that was asked: a newer one must not be killed by an old call
            if self.live.lock().unwrap().as_ref().is_some_and(|c| c.epoch == live.epoch) {
                self.stop(State::Hung, &format!("{label}: no answer in {} s", dur.as_secs()));
            }
        }
        r
    }

    pub async fn call_tool(self: &Arc<Self>, tool: &str, args: Value, dur: Duration) -> Result<Box<RawValue>, CallErr> {
        self.request("tools/call", json!({"name": tool, "arguments": args}), dur, tool).await
    }

    pub async fn list_tools(self: &Arc<Self>) -> Result<Vec<Value>, CallErr> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..50 {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let r = self.request("tools/list", params, Duration::from_secs(self.cfg.call_timeout_s.max(5)), "tools/list").await?;
            let v: Value = serde_json::from_str(r.get()).map_err(|e| CallErr::Rpc(format!("bad tools/list: {e}")))?;
            if let Some(a) = v.get("tools").and_then(|t| t.as_array()) {
                out.extend(a.iter().cloned());
            }
            cursor = v.get("nextCursor").and_then(|c| c.as_str()).map(String::from);
            if cursor.is_none() {
                break;
            }
        }
        Ok(out)
    }

    /// Watchdog step, called every second by the hub: stop when idle, ask idle children if they still answer.
    pub async fn tick(self: &Arc<Self>, beat_every: Duration, beat_timeout: Duration) {
        let (live, idle, since_beat, busy) = {
            let m = self.meta.lock().unwrap();
            (self.live.lock().unwrap().clone(), m.last_used.map(|t| t.elapsed()), m.last_beat.map(|t| t.elapsed()), !m.inflight.is_empty())
        };
        let Some(live) = live else { return };
        if self.state() != State::Ready || busy {
            return;
        }
        if self.cfg.idle_s > 0 && idle.is_some_and(|i| i > Duration::from_secs(self.cfg.idle_s)) {
            self.stop(State::Cold, &format!("idle for {} s", self.cfg.idle_s));
            return;
        }
        if since_beat.is_some_and(|b| b > beat_every) {
            self.meta.lock().unwrap().last_beat = Some(Instant::now());
            let method = if live.modern.load(Ordering::Relaxed) { "server/discover" } else { "ping" };
            // any reply, even an error, proves the read loop of the child is alive
            match self.rpc_on(&live, method, json!({}), beat_timeout).await {
                Err(CallErr::Timeout(_)) => {
                    if self.live.lock().unwrap().as_ref().is_some_and(|c| c.epoch == live.epoch) {
                        self.stop(State::Hung, &format!("no heartbeat answer in {} s", beat_timeout.as_secs()));
                    }
                }
                _ => {}
            }
        }
    }
}

fn state_name(s: State) -> &'static str {
    match s {
        State::Cold => "cold",
        State::Starting => "starting",
        State::Ready => "ready",
        State::Hung => "hung",
        State::Dead => "dead",
    }
}
