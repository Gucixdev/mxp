//! Local REST face: status, search, describe, call, stop, and an event stream. Loopback only.
//!
//! Guards: the Host header must be this server's own loopback address (blocks DNS rebinding), a request with a
//! foreign Origin is refused (blocks other web pages), and every /v1 route needs a credential, one of two:
//! - the long-lived token from `rest.json` in the `x-mxp-token` header: gateways and trusted children. It is never
//!   written into the dashboard page, a cookie, a URL or a log.
//! - the dashboard's session: `GET /` starts a random 128-bit session, sets it as an HttpOnly, SameSite=Strict cookie
//!   for 12 h and puts a second random value (CSRF) into the page. A read needs the cookie; a write (anything but GET,
//!   HEAD, OPTIONS) also needs the CSRF value in `x-mxp-csrf` and an Origin equal to this server's own address.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_stream::wrappers::BroadcastStream;

use crate::activity::Who;
use crate::hub::Hub;

#[derive(Clone)]
struct App {
    hub: Arc<Hub>,
    token: Arc<String>,
    port: u16,
    sessions: Arc<Sessions>,
}

impl App {
    fn new(hub: Arc<Hub>, token: String, port: u16) -> Self {
        Self { hub, token: Arc::new(token), port, sessions: Arc::new(Sessions::new(SESSION_TTL)) }
    }
}

const COOKIE: &str = "mxp_session";
const SESSION_TTL: Duration = Duration::from_secs(12 * 3600);
/// Page loads kept alive at once; the oldest goes first, so a loop of `GET /` cannot grow the table.
const MAX_SESSIONS: usize = 64;

/// Compare without stopping at the first difference. The length is not secret (it is fixed).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// 128 random bits as 32 hex characters from the kernel; None when it cannot be read (nothing weaker is used).
fn random_hex() -> Option<String> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).ok()?;
    Some(b.iter().map(|x| format!("{x:02x}")).collect())
}

struct Session {
    id: String,
    csrf: String,
    born: Instant,
}

/// What the dashboard holds instead of the token: one entry per page load, in memory only, gone at a restart.
struct Sessions {
    ttl: Duration,
    list: Mutex<Vec<Session>>,
}

impl Sessions {
    fn new(ttl: Duration) -> Self {
        Self { ttl, list: Mutex::new(Vec::new()) }
    }

    /// Start a session: `(cookie value, CSRF value)`.
    fn open(&self) -> Option<(String, String)> {
        let (id, csrf) = (random_hex()?, random_hex()?);
        let mut l = self.list.lock().unwrap();
        l.retain(|s| s.born.elapsed() < self.ttl);
        while l.len() >= MAX_SESSIONS {
            l.remove(0);
        }
        l.push(Session { id: id.clone(), csrf: csrf.clone(), born: Instant::now() });
        Some((id, csrf))
    }

    /// The CSRF value of the live session with this cookie value. Every entry is compared, none is skipped.
    fn csrf_of(&self, id: &str) -> Option<String> {
        let l = self.list.lock().unwrap();
        let mut found = None;
        for s in l.iter() {
            if ct_eq(s.id.as_bytes(), id.as_bytes()) && s.born.elapsed() < self.ttl {
                found = Some(s.csrf.clone());
            }
        }
        found
    }
}

/// The value of our cookie in the request, if there is one.
fn cookie_value(h: &HeaderMap) -> Option<&str> {
    let all = h.get(header::COOKIE)?.to_str().ok()?;
    all.split(';').find_map(|kv| kv.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

/// A method that changes something: it needs the CSRF value and a same-origin Origin when it comes with a cookie.
fn writes(m: &Method) -> bool {
    !matches!(*m, Method::GET | Method::HEAD | Method::OPTIONS)
}

fn random_token() -> String {
    use std::io::Read;
    if let Some(t) = random_hex() {
        return t;
    }
    let mut b = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        b = t.to_le_bytes();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

async fn guard(State(app): State<App>, req: Request, next: Next) -> Response {
    let h = req.headers();
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let ok_host = host == format!("127.0.0.1:{}", app.port) || host == format!("localhost:{}", app.port);
    if !ok_host {
        return (StatusCode::FORBIDDEN, "bad host").into_response();
    }
    if let Some(o) = h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if o != format!("http://{host}") {
            return (StatusCode::FORBIDDEN, "foreign origin").into_response();
        }
    }
    if req.uri().path().starts_with("/v1") {
        if let Some(t) = h.get("x-mxp-token") {
            if t.to_str().ok().and_then(|p| presented(p, &app.token)).is_none() {
                return (StatusCode::UNAUTHORIZED, "wrong token").into_response();
            }
        } else {
            let Some(csrf) = cookie_value(h).and_then(|c| app.sessions.csrf_of(c)) else {
                return (StatusCode::UNAUTHORIZED, "token needed (see rest.json in the state dir), or the dashboard session cookie").into_response();
            };
            if writes(req.method()) {
                let same_origin = h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) == Some(format!("http://{host}").as_str());
                let given = h.get("x-mxp-csrf").and_then(|v| v.to_str().ok()).unwrap_or("");
                if !same_origin || !ct_eq(given.as_bytes(), csrf.as_bytes()) {
                    return (StatusCode::FORBIDDEN, "csrf: a write needs the page's x-mxp-csrf value and the same origin").into_response();
                }
            }
        }
    }
    next.run(req).await
}

#[derive(Deserialize)]
struct SearchQ {
    q: Option<String>,
    server: Option<String>,
    limit: Option<usize>,
}
#[derive(Deserialize)]
struct DescribeQ {
    tool: String,
}
#[derive(Deserialize)]
struct CallBody {
    tool: String,
    #[serde(default)]
    args: Value,
    timeout_s: Option<u64>,
}

/// `Some(None)`: the token itself (dashboard, client gateway); `Some(Some(server))`: `token.server`, a trusted child
/// speaking for itself; `None`: not ours.
fn presented<'a>(given: &'a str, token: &str) -> Option<Option<&'a str>> {
    let (g, t) = (given.as_bytes(), token.as_bytes());
    if g.len() < t.len() || !ct_eq(&g[..t.len()], t) {
        return None;
    }
    // the first t.len() bytes equal the token, so the cut is on a character boundary
    let rest = &given[t.len()..];
    if rest.is_empty() {
        return Some(None);
    }
    let name = rest.strip_prefix('.')?;
    (!name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')).then_some(Some(name))
}

fn err(code: StatusCode, m: String) -> Response {
    (code, Json(json!({"error": m}))).into_response()
}

async fn status(State(a): State<App>) -> Json<Value> {
    Json(a.hub.status())
}

async fn status_txt(State(a): State<App>) -> String {
    a.hub.status_text()
}

async fn search(State(a): State<App>, Query(q): Query<SearchQ>) -> Json<Value> {
    let r = a.hub.search(q.q.as_deref().unwrap_or(""), q.server.as_deref(), q.limit.unwrap_or(20)).await;
    Json(json!({"total_tools": r.total_tools, "notes": r.notes,
                "hits": r.hits.iter().map(|h| json!({"tool": h.tool, "about": h.about, "state": h.state})).collect::<Vec<_>>()}))
}

async fn describe(State(a): State<App>, Query(q): Query<DescribeQ>) -> Response {
    match a.hub.describe(&q.tool).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::NOT_FOUND, e),
    }
}

/// The caller a request speaks for, from its headers: the gateway's session, process id, client and project, and the
/// agent id the call carries. A request without any of them (the dashboard) has none. The agent id is only what the
/// caller wrote; the daemon looks it up by its exact value and never by the session.
fn who(h: &HeaderMap) -> Option<Who> {
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(Who::clean).unwrap_or_default();
    let w = Who { id: get("x-mxp-session"), client: get("x-mxp-client"), project: get("x-mxp-project"), pid: get("x-mxp-pid"), agent: get("x-mxp-agent"), agent_state: String::new() };
    (!w.id.is_empty() || !w.agent.is_empty()).then_some(w)
}

async fn call(State(a): State<App>, h: HeaderMap, Json(b): Json<CallBody>) -> Response {
    let args = if b.args.is_null() { json!({}) } else { b.args };
    let via = h.get("x-mxp-token").and_then(|v| v.to_str().ok()).and_then(|p| presented(p, &a.token)).flatten();
    let mut caller = who(&h);
    // The gate is for what comes in with the token and speaks for itself: a gateway, a script. The dashboard (cookie)
    // is a person at a page, and a trusted child (`token.name`) is inside a call that was gated already.
    if h.contains_key("x-mxp-token") && via.is_none() {
        caller = match a.hub.gate(caller.as_ref(), &b.tool) {
            Ok(c) => c,
            Err(e) => return err(StatusCode::FORBIDDEN, e),
        };
    }
    // A cookie session (no token header) is the person at the page: the block list is not for them.
    let r = if h.contains_key("x-mxp-token") { a.hub.call_via(via, caller.as_ref(), &b.tool, args, b.timeout_s).await } else { a.hub.call_user(caller.as_ref(), &b.tool, args, b.timeout_s).await };
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) if crate::rules::is_refusal(&e) => err(StatusCode::FORBIDDEN, e),
        Err(e) => err(StatusCode::BAD_GATEWAY, e),
    }
}

/// The block list is the user's. Only a request that came with the dashboard's cookie session (and, because it writes,
/// the CSRF value: `guard` checks that) may change it. Any request with a token header is turned away, the bare token
/// and `token.name` of a trusted child alike, even when a cookie is sent too. No tool of any server calls these.
fn user_only(h: &HeaderMap) -> Option<Response> {
    h.contains_key("x-mxp-token").then(|| err(StatusCode::FORBIDDEN, "the block list is changed by the user in the dashboard only; a token, a script or a tool cannot".into()))
}

/// The first characters of the dashboard session that made a change, for the audit.
fn by(h: &HeaderMap) -> String {
    cookie_value(h).unwrap_or("").chars().take(8).collect()
}

fn rules_err(e: String) -> Response {
    let code = if e.contains("no such") {
        StatusCode::NOT_FOUND
    } else if e.contains("unreadable") {
        StatusCode::CONFLICT
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    };
    err(code, e)
}

async fn rules_get(State(a): State<App>) -> Json<Value> {
    Json(a.hub.rules_json())
}

async fn rules_add(State(a): State<App>, h: HeaderMap, Json(b): Json<crate::rules::RuleIn>) -> Response {
    if let Some(r) = user_only(&h) {
        return r;
    }
    match a.hub.rules_add(&by(&h), b) {
        Ok(r) => Json(json!({"rule": r})).into_response(),
        Err(e) => rules_err(e),
    }
}

async fn rules_delete(State(a): State<App>, h: HeaderMap, Path(id): Path<String>) -> Response {
    if let Some(r) = user_only(&h) {
        return r;
    }
    match a.hub.rules_delete(&by(&h), &id) {
        Ok(r) => Json(json!({"deleted": r})).into_response(),
        Err(e) => rules_err(e),
    }
}

#[derive(Deserialize, Default)]
struct ApproveBody {
    mode: Option<String>,
}

async fn rules_approve(State(a): State<App>, h: HeaderMap, Path(id): Path<String>, body: Option<Json<ApproveBody>>) -> Response {
    if let Some(r) = user_only(&h) {
        return r;
    }
    let mode = body.and_then(|b| b.0.mode).unwrap_or_else(|| "once".into());
    match a.hub.rules_approve(&by(&h), &id, &mode) {
        Ok(r) => Json(json!({"allowed": r})).into_response(),
        Err(e) => rules_err(e),
    }
}

async fn rules_dismiss(State(a): State<App>, h: HeaderMap, Path(id): Path<String>) -> Response {
    if let Some(r) = user_only(&h) {
        return r;
    }
    match a.hub.rules_dismiss(&by(&h), &id) {
        Ok(()) => Json(json!({"dismissed": id})).into_response(),
        Err(e) => rules_err(e),
    }
}

async fn rules_reset(State(a): State<App>, h: HeaderMap) -> Response {
    if let Some(r) = user_only(&h) {
        return r;
    }
    match a.hub.rules_reset(&by(&h)) {
        Ok(()) => Json(json!({"reset": true})).into_response(),
        Err(e) => rules_err(e),
    }
}

async fn agents(State(a): State<App>) -> Json<Value> {
    Json(a.hub.agents_json())
}

#[derive(Deserialize, Default)]
struct AgentBody {
    task: Option<String>,
    client: Option<String>,
    session: Option<String>,
}

/// Register an agent. Session and client default to the headers of the request, as they do for the tool.
async fn agent_register(State(a): State<App>, h: HeaderMap, Json(b): Json<AgentBody>) -> Response {
    let w = who(&h).unwrap_or_default();
    let pick = |given: Option<String>, own: &str| given.filter(|g| !g.trim().is_empty()).unwrap_or_else(|| own.to_string());
    match a.hub.agents.register(&pick(b.session, &w.id), &pick(b.client, &w.client), b.task.as_deref().unwrap_or(""), crate::stats::now()) {
        Ok(ag) => Json(json!({"agent": ag})).into_response(),
        Err(e) => err(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

async fn agent_end(State(a): State<App>, Path(uuid): Path<String>) -> Response {
    match a.hub.agents.end(&uuid, crate::stats::now()) {
        Some(ag) => Json(json!({"ended": ag})).into_response(),
        None => err(StatusCode::NOT_FOUND, "no agent is registered under that uuid (it may have expired)".into()),
    }
}

async fn doctor(State(a): State<App>) -> Response {
    let (ok, lines) = a.hub.doctor();
    Json(json!({"ok": ok, "checks": lines})).into_response()
}

/// 200 when no server is hung or dead, else 503 (for a supervisor or a health check).
async fn readyz(State(a): State<App>) -> Response {
    let bad: Vec<String> = a.hub.status()["servers"].as_array().into_iter().flatten().filter(|s| matches!(s["state"].as_str(), Some("hung" | "dead"))).filter_map(|s| s["name"].as_str().map(String::from)).collect();
    let code = if bad.is_empty() { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
    (code, Json(json!({"ready": bad.is_empty(), "not_ready": bad}))).into_response()
}

#[derive(serde::Deserialize, Default)]
struct AuditQ {
    after: Option<i64>,
    before: Option<i64>,
    limit: Option<usize>,
    session: Option<String>,
    q: Option<String>,
    failed: Option<bool>,
}

async fn audit(State(a): State<App>, axum::extract::Query(q): axum::extract::Query<AuditQ>) -> Json<Value> {
    Json(a.hub.audit_page(q.after.unwrap_or(-1), q.before.unwrap_or(i64::MAX), q.limit.unwrap_or(100).clamp(1, 500), q.session.as_deref().unwrap_or(""), q.q.as_deref().unwrap_or(""), q.failed.unwrap_or(false)))
}

async fn sessions(State(a): State<App>) -> Json<Value> {
    Json(a.hub.sessions_view(a.port))
}

async fn calls(State(a): State<App>) -> Json<Value> {
    Json(a.hub.recent_calls(200))
}

async fn reload(State(a): State<App>) -> Response {
    match a.hub.reload() {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::UNPROCESSABLE_ENTITY, e),
    }
}

async fn widgets(State(a): State<App>) -> Json<Value> {
    Json(a.hub.widgets_json())
}

async fn widget_js(State(a): State<App>, Path(name): Path<String>) -> Response {
    match a.hub.widget_source(&name) {
        Ok(src) => ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], src).into_response(),
        Err(e) => err(StatusCode::NOT_FOUND, e),
    }
}

async fn heatmap(State(a): State<App>) -> Json<Value> {
    Json(a.hub.stats.heatmap())
}

async fn catalog(State(a): State<App>) -> Json<Value> {
    Json(a.hub.catalog_json())
}

/// Start the server now and read its tool list.
async fn start(State(a): State<App>, Path(name): Path<String>) -> Response {
    match a.hub.index(&name).await {
        Ok(n) => Json(json!({"started": name, "tools": n})).into_response(),
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("{name}: {e}")),
    }
}

async fn stop(State(a): State<App>, Path(name): Path<String>) -> Response {
    match a.hub.stop_server(&name) {
        Ok(()) => Json(json!({"stopped": name})).into_response(),
        Err(e) => err(StatusCode::NOT_FOUND, e),
    }
}

async fn events(State(a): State<App>) -> Sse<impl futures_util::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let s = BroadcastStream::new(a.hub.events.subscribe()).filter_map(|m| async move { m.ok().map(|d| Ok(Event::default().data(d))) });
    Sse::new(s).keep_alive(KeepAlive::default())
}

/// The page. It carries a CSRF value and sets the session cookie; the long-lived token is not in it.
async fn dashboard(State(a): State<App>) -> Response {
    let Some((id, csrf)) = a.sessions.open() else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "no random source for a session").into_response();
    };
    let cookie = format!("{COOKIE}={id}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}", a.sessions.ttl.as_secs());
    let page = Html(DASH.replace("__CSRF__", &csrf));
    ([(header::SET_COOKIE, cookie), (header::CACHE_CONTROL, "no-store".into()), (header::X_FRAME_OPTIONS, "DENY".into())], page).into_response()
}

fn router(app: App) -> Router {
    Router::new()
        .route("/", get(dashboard))
        .route("/v1/status", get(status))
        .route("/v1/status.txt", get(status_txt))
        .route("/v1/doctor", get(doctor))
        .route("/v1/calls", get(calls))
        .route("/v1/sessions", get(sessions))
        .route("/v1/agents", get(agents).post(agent_register))
        .route("/v1/agents/{uuid}/end", post(agent_end))
        .route("/v1/rules", get(rules_get).post(rules_add))
        .route("/v1/rules/{id}", delete(rules_delete))
        .route("/v1/rules/reset", post(rules_reset))
        .route("/v1/rules/pending/{id}/approve", post(rules_approve))
        .route("/v1/rules/pending/{id}/dismiss", post(rules_dismiss))
        .route("/v1/audit", get(audit))
        .route("/v1/heatmap", get(heatmap))
        .route("/v1/catalog", get(catalog))
        .route("/v1/widgets", get(widgets))
        .route("/v1/reload", post(reload))
        .route("/v1/widgets/{name}", get(widget_js))
        .route("/v1/servers/{name}/start", post(start))
        .route("/v1/readyz", get(readyz))
        .route("/v1/search", get(search))
        .route("/v1/describe", get(describe))
        .route("/v1/call", post(call))
        .route("/v1/servers/{name}/stop", post(stop))
        .route("/v1/events", get(events))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

/// Bind the first free port from the configured one, write `rest.json`, serve in the background.
pub async fn serve(hub: Arc<Hub>) -> Option<u16> {
    serve_as(hub, true).await
}

/// `serve`; `daemon` is true for the process that holds the daemon lock.
pub async fn serve_as(hub: Arc<Hub>, daemon: bool) -> Option<u16> {
    let listen = hub.cfg().rest.listen.clone();
    if listen == "off" {
        return None;
    }
    let (host, base) = listen.rsplit_once(':').and_then(|(h, p)| p.parse::<u16>().ok().map(|p| (h.to_string(), p)))?;
    if host != "127.0.0.1" && host != "localhost" {
        eprintln!("mxp: REST only binds to loopback, not {host}");
        return None;
    }
    let mut bound = None;
    for p in base..base.saturating_add(10) {
        if let Ok(l) = tokio::net::TcpListener::bind(("127.0.0.1", p)).await {
            bound = Some((l, p));
            break;
        }
    }
    let (listener, port) = bound?;
    *hub.rest_port.lock().unwrap() = Some(port);
    let app = App::new(hub.clone(), random_token(), port);
    *crate::child::REST.lock().unwrap() = Some((port, app.token.to_string()));
    let router = router(app.clone());
    let info = json!({"pid": std::process::id(), "port": port, "token": *app.token}).to_string();
    let path = hub.dir.join("rest.json");
    let _ = std::fs::create_dir_all(&hub.dir);
    // Only the daemon (it holds the lock) publishes itself over a live one: a hub kept in a client process must not
    // become the address every other client reads.
    let other = crate::daemon::live_rest(&hub.dir).filter(|(pid, _)| *pid != std::process::id());
    if let (false, Some((pid, p))) = (daemon, other) {
        eprintln!("mxp: the daemon (pid {pid}, port {p}) keeps rest.json; this hub on port {port} is not published");
    } else if std::fs::write(&path, info).is_ok() {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    crate::daemon::announce(&hub.dir, port);
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Some(port)
}

const DASH: &str = include_str!("dashboard.html");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn a_token_alone_a_named_child_and_a_stranger() {
        assert_eq!(presented("abc", "abc"), Some(None));
        assert_eq!(presented("abc.codemode", "abc"), Some(Some("codemode")));
        assert_eq!(presented("abc.", "abc"), None);
        assert_eq!(presented("abcd", "abc"), None);
        assert_eq!(presented("abc.a b", "abc"), None);
        assert_eq!(presented("xyz.codemode", "abc"), None);
        assert_eq!(presented("", "abc"), None);
    }

    #[test]
    fn comparison_and_cookie_parsing() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
        assert!(ct_eq(b"", b""));
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, "a=1; mxp_session=xyz; b=2".parse().unwrap());
        assert_eq!(cookie_value(&h), Some("xyz"));
        h.insert(header::COOKIE, "xmxp_session=xyz; mxp_sessionx=1".parse().unwrap());
        assert_eq!(cookie_value(&h), None);
        assert!(writes(&Method::POST) && writes(&Method::PUT) && writes(&Method::DELETE) && writes(&Method::PATCH));
        assert!(!writes(&Method::GET) && !writes(&Method::HEAD) && !writes(&Method::OPTIONS));
        assert_eq!(random_hex().map(|x| x.len()), Some(32));
        assert_ne!(random_hex(), random_hex());
    }

    #[test]
    fn sessions_expire_are_capped_and_independent() {
        let s = Sessions::new(Duration::from_secs(3600));
        let (a, ca) = s.open().unwrap();
        let (b, cb) = s.open().unwrap();
        assert_eq!(s.csrf_of(&a), Some(ca));
        assert_eq!(s.csrf_of(&b), Some(cb));
        assert_eq!(s.csrf_of("nope"), None);
        assert_eq!(s.csrf_of(""), None);
        let gone = Sessions::new(Duration::ZERO);
        let (id, _) = gone.open().unwrap();
        assert_eq!(gone.csrf_of(&id), None, "a session past its time is dead");
        let cap = Sessions::new(Duration::from_secs(3600));
        let first = cap.open().unwrap().0;
        for _ in 0..MAX_SESSIONS + 5 {
            cap.open().unwrap();
        }
        assert_eq!(cap.list.lock().unwrap().len(), MAX_SESSIONS, "the table does not grow with page loads");
        assert_eq!(cap.csrf_of(&first), None, "the oldest went first");
    }

    /// The long-lived token of the test daemon, built at run time.
    fn token() -> String {
        "0123456789abcdef".repeat(2)
    }

    /// A daemon on a free loopback port with an empty config and its own state dir; returns the port.
    async fn up() -> u16 {
        up_with(Config::default()).await
    }

    async fn up_with(cfg: Config) -> u16 {
        up_dir(cfg, std::env::temp_dir().join(format!("mxp-rest-{}-{}", std::process::id(), random_token()))).await
    }

    async fn up_dir(cfg: Config, dir: std::path::PathBuf) -> u16 {
        let hub = Hub::new(cfg, dir);
        let l = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = l.local_addr().unwrap().port();
        let app = App::new(hub, token(), port);
        tokio::spawn(async move {
            let _ = axum::serve(l, router(app)).await;
        });
        port
    }

    struct Reply {
        code: u16,
        head: String,
        body: String,
    }
    impl Reply {
        fn header(&self, name: &str) -> Vec<String> {
            let p = format!("{}:", name.to_ascii_lowercase());
            self.head.lines().filter(|l| l.to_ascii_lowercase().starts_with(&p)).map(|l| l[p.len()..].trim().to_string()).collect()
        }
        /// `name=value` of the cookie this reply sets.
        fn cookie(&self) -> String {
            self.header("set-cookie").first().and_then(|c| c.split(';').next()).unwrap_or("").to_string()
        }
        /// The CSRF value the page carries (`const C="..."`).
        fn csrf(&self) -> String {
            let m = "const C=\"";
            let i = self.body.find(m).map(|i| i + m.len()).unwrap_or(0);
            self.body[i..].split('"').next().unwrap_or("").to_string()
        }
    }

    /// One HTTP/1.1 request on the wire; `extra` is whole header lines ending in CRLF.
    async fn http(port: u16, method: &str, path: &str, host: &str, extra: &str) -> Reply {
        http_body(port, method, path, host, extra, "").await
    }

    async fn http_body(port: u16, method: &str, path: &str, host: &str, extra: &str, body: &str) -> Reply {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let host = host.replace("PORT", &port.to_string());
        let req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\n{extra}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        s.write_all(req.as_bytes()).await.unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).await.unwrap();
        let raw = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
        let code = head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        Reply { code, head: head.to_string(), body: body.to_string() }
    }

    const HOST: &str = "127.0.0.1:PORT";

    fn origin(port: u16) -> String {
        format!("Origin: http://127.0.0.1:{port}\r\n")
    }

    /// A page load: the session cookie and the CSRF value that belong together.
    async fn load(port: u16) -> (String, String) {
        let r = http(port, "GET", "/", HOST, "").await;
        assert_eq!(r.code, 200);
        (r.cookie(), r.csrf())
    }

    #[tokio::test]
    async fn the_page_never_contains_the_long_lived_token() {
        let port = up().await;
        let r = http(port, "GET", "/", HOST, "").await;
        assert_eq!(r.code, 200);
        assert!(!r.body.contains(&token()), "the token is in the page");
        assert!(!r.body.contains("__TOKEN__"), "the placeholder is still there");
        assert!(!r.body.contains("x-mxp-token"), "the page must not speak the gateway header");
        assert!(!r.head.contains(&token()), "the token is in a header");
        assert_eq!(r.csrf().len(), 32, "the page carries a 128-bit CSRF value");
        assert_eq!(r.header("cache-control"), vec!["no-store"]);
        assert_eq!(r.header("x-frame-options"), vec!["DENY"]);
    }

    #[tokio::test]
    async fn the_cookie_is_random_http_only_strict_and_expires() {
        let port = up().await;
        let r = http(port, "GET", "/", HOST, "").await;
        let all = r.header("set-cookie");
        assert_eq!(all.len(), 1, "{all:?}");
        let c = &all[0];
        let (nv, flags) = c.split_once(';').unwrap();
        let (name, value) = nv.split_once('=').unwrap();
        assert_eq!(name, "mxp_session");
        assert_eq!(value.len(), 32, "128 bits as hex");
        assert!(value.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(value, token());
        for f in ["HttpOnly", "SameSite=Strict", "Path=/", "Max-Age=43200"] {
            assert!(flags.split(';').any(|x| x.trim() == f), "{f} missing in {c}");
        }
        let again = http(port, "GET", "/", HOST, "").await;
        assert_ne!(again.cookie(), r.cookie(), "every page load starts a new session");
        assert_ne!(again.csrf(), r.csrf());
        assert_ne!(r.csrf(), value, "the CSRF value is not the cookie value");
    }

    #[tokio::test]
    async fn a_cookie_reads_but_a_stranger_does_not() {
        let port = up().await;
        let (cookie, _) = load(port).await;
        assert_eq!(http(port, "GET", "/v1/status", HOST, &format!("Cookie: {cookie}\r\n")).await.code, 200);
        assert_eq!(http(port, "GET", "/v1/status", HOST, "").await.code, 401, "no credential");
        assert_eq!(http(port, "GET", "/v1/status", HOST, "Cookie: mxp_session=00000000000000000000000000000000\r\n").await.code, 401, "unknown cookie");
        assert_eq!(http(port, "GET", "/v1/status", HOST, "Cookie: other=1; mxp_session=\r\n").await.code, 401, "empty cookie");
    }

    #[tokio::test]
    async fn a_cookie_with_the_wrong_host_is_refused() {
        let port = up().await;
        let (cookie, _) = load(port).await;
        let c = format!("Cookie: {cookie}\r\n");
        for h in ["evil.example:PORT", "evil.example", "127.0.0.1:1", "127.0.0.1", "localhost:2"] {
            let r = http(port, "GET", "/v1/status", h, &c).await;
            assert_eq!(r.code, 403, "Host {h}");
            let r = http(port, "GET", "/", h, &c).await;
            assert_eq!(r.code, 403, "page with Host {h}");
        }
        assert_eq!(http(port, "GET", "/v1/status", "localhost:PORT", &c).await.code, 200, "localhost is the same machine");
    }

    #[tokio::test]
    async fn a_write_needs_the_csrf_header_and_the_same_origin() {
        let port = up().await;
        let (cookie, csrf) = load(port).await;
        let (other_cookie, other_csrf) = load(port).await;
        let path = "/v1/servers/nosuch/stop";
        let c = format!("Cookie: {cookie}\r\n");
        let o = origin(port);
        let r = http(port, "POST", path, HOST, &format!("{c}{o}")).await;
        assert_eq!(r.code, 403, "no CSRF header: {}", r.body);
        let r = http(port, "POST", path, HOST, &format!("{c}{o}x-mxp-csrf: {}\r\n", "0".repeat(32))).await;
        assert_eq!(r.code, 403, "wrong CSRF value");
        let r = http(port, "POST", path, HOST, &format!("{c}{o}x-mxp-csrf: {other_csrf}\r\n")).await;
        assert_eq!(r.code, 403, "the CSRF value of another session");
        let r = http(port, "POST", path, HOST, &format!("{c}x-mxp-csrf: {csrf}\r\n")).await;
        assert_eq!(r.code, 403, "no Origin on a write");
        let r = http(port, "POST", path, HOST, &format!("{c}Origin: https://evil.example\r\nx-mxp-csrf: {csrf}\r\n")).await;
        assert_eq!(r.code, 403, "foreign Origin");
        let r = http(port, "POST", path, HOST, &format!("{c}Origin: http://localhost:{port}\r\nx-mxp-csrf: {csrf}\r\n")).await;
        assert_eq!(r.code, 403, "Origin of another host name than the Host header");
        let r = http(port, "POST", path, HOST, &format!("{c}{o}x-mxp-csrf: {csrf}\r\n")).await;
        assert_eq!(r.code, 404, "all three right: past the guard, no such server: {}", r.body);
        let r = http(port, "POST", path, HOST, &format!("Cookie: {other_cookie}\r\n{o}x-mxp-csrf: {other_csrf}\r\n")).await;
        assert_eq!(r.code, 404, "a second page load is a second session");
    }

    #[tokio::test]
    async fn the_gateway_token_header_still_works_and_the_url_form_does_not() {
        let port = up().await;
        let t = token();
        assert_eq!(http(port, "GET", "/v1/status", HOST, &format!("x-mxp-token: {t}\r\n")).await.code, 200);
        let r = http(port, "POST", "/v1/servers/nosuch/stop", HOST, &format!("x-mxp-token: {t}\r\n")).await;
        assert_eq!(r.code, 404, "a gateway sends no Origin and no CSRF value: {}", r.body);
        let r = http(port, "POST", "/v1/servers/nosuch/stop", HOST, &format!("x-mxp-token: {t}.codemode\r\n")).await;
        assert_eq!(r.code, 404, "a trusted child");
        assert_eq!(http(port, "GET", "/v1/status", HOST, "x-mxp-token: nope\r\n").await.code, 401);
        assert_eq!(http(port, "GET", &format!("/v1/status?token={t}"), HOST, "").await.code, 401, "a token in the URL ends up in logs");
        let (cookie, _) = load(port).await;
        let r = http(port, "GET", "/v1/status", HOST, &format!("Cookie: {cookie}\r\nx-mxp-token: nope\r\n")).await;
        assert_eq!(r.code, 401, "a wrong token is not rescued by a cookie");
        assert_eq!(http(port, "GET", "/v1/status", "evil.example", &format!("x-mxp-token: {t}\r\n")).await.code, 403, "Host is checked for the token too");
    }

    #[test]
    fn who_reads_session_client_project_pid_and_agent() {
        let mut h = HeaderMap::new();
        assert_eq!(who(&h), None);
        h.insert("x-mxp-session", "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".parse().unwrap());
        h.insert("x-mxp-client", "codex".parse().unwrap());
        h.insert("x-mxp-pid", "4242".parse().unwrap());
        h.insert("x-mxp-agent", "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".parse().unwrap());
        let w = who(&h).unwrap();
        assert_eq!((w.id.len(), w.client.as_str(), w.pid.as_str(), w.agent.as_str()), (36, "codex", "4242", "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"));
        let mut only = HeaderMap::new();
        only.insert("x-mxp-agent", "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".parse().unwrap());
        assert_eq!(who(&only).map(|w| w.agent), Some("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".to_string()), "an id without a session is still a caller");
    }

    fn gate_cfg(mode: crate::config::AgentMode) -> Config {
        let mut c = Config::default();
        c.gate.agents = mode;
        c
    }

    #[tokio::test]
    async fn agents_are_registered_listed_and_ended_over_rest() {
        let port = up().await;
        let t = format!("x-mxp-token: {}\r\n", token());
        assert_eq!(http(port, "GET", "/v1/agents", HOST, "").await.code, 401, "a credential is needed");
        let r = http(port, "GET", "/v1/agents", HOST, &t).await;
        assert_eq!(r.code, 200);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!((v["mode"].as_str(), v["agents"].as_array().map(|a| a.len())), (Some("log"), Some(0)), "{v}");
        let sess = "x-mxp-session: s-reg\r\nx-mxp-client: codex\r\n";
        let r = http_body(port, "POST", "/v1/agents", HOST, &format!("{t}{sess}"), r#"{"task":"review the diff"}"#).await;
        assert_eq!(r.code, 200, "{}", r.body);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        let id = v["agent"]["uuid"].as_str().unwrap().to_string();
        assert_eq!((v["agent"]["client"].as_str(), v["agent"]["session"].as_str(), v["agent"]["task"].as_str()), (Some("codex"), Some("s-reg"), Some("review the diff")));
        assert_eq!(http_body(port, "POST", "/v1/agents", HOST, &t, "{}").await.code, 422, "a task name is required");
        let r = http(port, "GET", "/v1/agents", HOST, &t).await;
        assert!(r.body.contains(&id));
        let r = http(port, "POST", &format!("/v1/agents/{id}/end"), HOST, &t).await;
        assert_eq!(r.code, 200, "{}", r.body);
        assert_eq!(http(port, "POST", "/v1/agents/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/end", HOST, &t).await.code, 404);
        let r = http(port, "GET", "/v1/agents", HOST, &t).await;
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert!(v["agents"][0]["ended"].is_number(), "{v}");
    }

    #[tokio::test]
    async fn require_refuses_over_rest_and_a_live_id_passes_the_gate() {
        let port = up_with(gate_cfg(crate::config::AgentMode::Require)).await;
        let t = format!("x-mxp-token: {}\r\n", token());
        let call = r#"{"tool":"nosuch.tool","args":{}}"#;
        let r = http_body(port, "POST", "/v1/call", HOST, &format!("{t}x-mxp-session: s1\r\n"), call).await;
        assert_eq!(r.code, 403, "{}", r.body);
        assert!(r.body.contains("mxp.agents") && r.body.contains("register"), "the refusal says how to register: {}", r.body);
        assert_eq!(http_body(port, "POST", "/v1/call", HOST, &t, call).await.code, 403, "no session header, no id: refused too");
        let r = http_body(port, "POST", "/v1/call", HOST, &format!("{t}x-mxp-session: s1\r\nx-mxp-agent: aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa\r\n"), call).await;
        assert_eq!(r.code, 403, "an unknown id: {}", r.body);
        let r = http_body(port, "POST", "/v1/call", HOST, &format!("{t}x-mxp-session: s1\r\n"), r#"{"tool":"mxp.agents","args":{"action":"register","task":"t"}}"#).await;
        assert_eq!(r.code, 200, "registering needs no id: {}", r.body);
        let said: Value = serde_json::from_str(r.body.trim()).unwrap();
        let id = serde_json::from_str::<Value>(said["content"][0]["text"].as_str().unwrap()).unwrap()["agent"]["uuid"].as_str().unwrap().to_string();
        let h = format!("{t}x-mxp-session: s1\r\nx-mxp-agent: {id}\r\n");
        let r = http_body(port, "POST", "/v1/call", HOST, &h, call).await;
        assert_eq!(r.code, 502, "past the gate, then no such server: {}", r.body);
        let r = http_body(port, "POST", "/v1/call", HOST, &h, r#"{"tool":"mxp.agents","args":{"action":"list"}}"#).await;
        assert_eq!(r.code, 200);
        let r = http(port, "GET", "/v1/calls", HOST, &t).await;
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!((v[0]["agent"].as_str(), v[0]["agent_state"].as_str()), (Some(id.as_str()), Some("live")), "the activity view carries the id: {v}");
        let r = http(port, "GET", "/v1/audit", HOST, &t).await;
        assert!(r.body.contains(&id), "and the audit");
        let r = http(port, "GET", "/v1/status.txt", HOST, &t).await;
        assert!(r.body.contains(&id), "and status: {}", r.body);
        // the dashboard (cookie, no token) is not a gateway: it is not turned away
        let (cookie, csrf) = load(port).await;
        let r = http_body(port, "POST", "/v1/call", HOST, &format!("Cookie: {cookie}\r\n{}x-mxp-csrf: {csrf}\r\n", origin(port)), call).await;
        assert_eq!(r.code, 502, "the page's own calls pass: {}", r.body);
    }

    #[tokio::test]
    async fn the_page_has_an_agent_column() {
        let port = up().await;
        let r = http(port, "GET", "/", HOST, "").await;
        assert!(r.body.contains("<th>agent"), "the activity list shows the agent");
        assert!(!r.body.contains(&token()));
    }

    // ---- the block list over REST ----

    /// A write as the person at the dashboard makes it: the cookie, the CSRF value and the page's own origin.
    fn page_headers(port: u16, cookie: &str, csrf: &str) -> String {
        format!("Cookie: {cookie}\r\n{}x-mxp-csrf: {csrf}\r\n", origin(port))
    }

    fn body_json(r: &Reply) -> Value {
        serde_json::from_str(&r.body).unwrap_or_else(|_| panic!("not JSON: {}", r.body))
    }

    async fn rules_of(port: u16) -> Value {
        let r = http(port, "GET", "/v1/rules", HOST, &format!("x-mxp-token: {}\r\n", token())).await;
        assert_eq!(r.code, 200, "{}", r.body);
        body_json(&r)
    }

    #[tokio::test]
    async fn only_the_dashboard_session_writes_rules_a_token_or_a_script_never_does() {
        let port = up().await;
        let (cookie, csrf) = load(port).await;
        let page = page_headers(port, &cookie, &csrf);
        let add = r#"{"effect":"deny","target":{"server":"forge"},"note":"n"}"#;
        let r = http_body(port, "POST", "/v1/rules", HOST, &page, add).await;
        assert_eq!(r.code, 200, "{}", r.body);
        let id = body_json(&r)["rule"]["id"].as_str().unwrap().to_string();
        assert_eq!(rules_of(port).await["rules"].as_array().unwrap().len(), 1);
        let t = token();
        let others = [
            ("the bare token (a gateway, the model's own shell)", format!("x-mxp-token: {t}\r\n")),
            ("a trusted child, the codemode bridge", format!("x-mxp-token: {t}.codemode\r\n")),
            ("a token and the page's cookie together", format!("x-mxp-token: {t}\r\n{page}")),
            ("a child and the page's cookie together", format!("x-mxp-token: {t}.codemode\r\n{page}")),
        ];
        let writes: [(&str, String, &str); 5] = [
            ("POST", "/v1/rules".into(), add),
            ("DELETE", format!("/v1/rules/{id}"), ""),
            ("POST", "/v1/rules/pending/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/approve".into(), r#"{"mode":"once"}"#),
            ("POST", "/v1/rules/pending/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/dismiss".into(), ""),
            ("POST", "/v1/rules/reset".into(), ""),
        ];
        for (who, h) in &others {
            for (m, path, body) in &writes {
                let r = http_body(port, m, path, HOST, h, body).await;
                assert_eq!(r.code, 403, "{who}: {m} {path} -> {} {}", r.code, r.body);
            }
        }
        for (m, path, body) in &writes {
            assert_eq!(http_body(port, m, path, HOST, "", body).await.code, 401, "no credential: {m} {path}");
            assert_eq!(http_body(port, m, path, HOST, &format!("Cookie: {cookie}\r\n{}", origin(port)), body).await.code, 403, "a cookie without the CSRF value: {m} {path}");
        }
        let after = rules_of(port).await;
        assert_eq!((after["rules"].as_array().unwrap().len(), after["rules"][0]["id"].as_str()), (1, Some(id.as_str())), "nothing changed: {after}");
        assert_eq!(http(port, "GET", "/v1/rules", HOST, &format!("x-mxp-token: {t}.codemode\r\n")).await.code, 200, "reading is open to a token");
        assert_eq!(http(port, "GET", "/v1/rules", HOST, "").await.code, 401);
        assert_eq!(http_body(port, "DELETE", &format!("/v1/rules/{id}"), HOST, &page, "").await.code, 200, "the user can delete");
        assert!(rules_of(port).await["rules"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_rule_is_enforced_for_a_token_call_and_not_for_the_dashboard() {
        let port = up().await;
        let (cookie, csrf) = load(port).await;
        let page = page_headers(port, &cookie, &csrf);
        let t = format!("x-mxp-token: {}\r\n", token());
        let call = r#"{"tool":"forge.change","args":{"action":"push","force":true}}"#;
        assert_eq!(http_body(port, "POST", "/v1/call", HOST, &t, call).await.code, 502, "no rule yet: past the block list, no such server");
        let add = r#"{"effect":"deny","target":{"tool":"forge.change","arg_match":{"force":true}},"note":"no force"}"#;
        let r = http_body(port, "POST", "/v1/rules", HOST, &page, add).await;
        let id = body_json(&r)["rule"]["id"].as_str().unwrap().to_string();
        let sess = format!("{t}x-mxp-session: s-1\r\nx-mxp-project: mxp\r\n");
        for (what, h) in [("the gateway", sess.clone()), ("a script via the bridge", format!("x-mxp-token: {}.codemode\r\n", token()))] {
            let r = http_body(port, "POST", "/v1/call", HOST, &h, call).await;
            assert_eq!(r.code, 403, "{what}: {}", r.body);
            assert!(r.body.contains(&id) && r.body.contains("no force"), "{what}: the refusal names the rule: {}", r.body);
        }
        let plain = r#"{"tool":"forge.change","args":{"action":"push","force":false}}"#;
        assert_eq!(http_body(port, "POST", "/v1/call", HOST, &sess, plain).await.code, 502, "another call of the same tool goes on");
        assert_eq!(http_body(port, "POST", "/v1/call", HOST, &page, call).await.code, 502, "the person at the dashboard is not held to it");
    }

    #[tokio::test]
    async fn an_ask_rule_waits_for_the_user_and_allows_one_call() {
        let port = up().await;
        let (cookie, csrf) = load(port).await;
        let page = page_headers(port, &cookie, &csrf);
        let sess = format!("x-mxp-token: {}\r\nx-mxp-session: s-1\r\n", token());
        http_body(port, "POST", "/v1/rules", HOST, &page, r#"{"effect":"ask","target":{"server":"forge"}}"#).await;
        let call = r#"{"tool":"forge.repo","args":{"a":1}}"#;
        let r = http_body(port, "POST", "/v1/call", HOST, &sess, call).await;
        assert_eq!(r.code, 403, "{}", r.body);
        assert!(r.body.contains("needs approval"), "{}", r.body);
        let list = rules_of(port).await;
        let pid = list["pending"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(list["pending"][0]["session"], "s-1");
        let path = format!("/v1/rules/pending/{pid}/approve");
        assert_eq!(http_body(port, "POST", &path, HOST, &page, r#"{"mode":"forever"}"#).await.code, 422);
        let r = http_body(port, "POST", &path, HOST, &page, r#"{"mode":"once"}"#).await;
        assert_eq!(r.code, 200, "{}", r.body);
        assert_eq!(http_body(port, "POST", "/v1/call", HOST, &sess, call).await.code, 502, "allowed once");
        assert_eq!(http_body(port, "POST", "/v1/call", HOST, &sess, call).await.code, 403, "and asked again");
        let list = rules_of(port).await;
        let pid = list["pending"][0]["id"].as_str().unwrap().to_string();
        let r = http_body(port, "POST", &format!("/v1/rules/pending/{pid}/dismiss"), HOST, &page, "").await;
        assert_eq!(r.code, 200);
        assert!(rules_of(port).await["pending"].as_array().unwrap().is_empty());
        assert_eq!(http_body(port, "POST", &format!("/v1/rules/pending/{pid}/dismiss"), HOST, &page, "").await.code, 404);
    }

    #[tokio::test]
    async fn a_bad_rule_over_rest_is_a_422_with_the_reason() {
        let port = up().await;
        let (cookie, csrf) = load(port).await;
        let page = page_headers(port, &cookie, &csrf);
        for body in [r#"{"effect":"deny","target":{}}"#, r#"{"effect":"deny","target":{"bash_pattern":"("}}"#, r#"{"target":{"server":"x"}}"#, r#"{"effect":"deny","target":{"server":"x"},"id":"mine"}"#, "{"] {
            let r = http_body(port, "POST", "/v1/rules", HOST, &page, body).await;
            assert!(matches!(r.code, 400 | 422), "{body} -> {} {}", r.code, r.body);
        }
        assert_eq!(http_body(port, "DELETE", "/v1/rules/nosuch", HOST, &page, "").await.code, 404);
        assert!(rules_of(port).await["rules"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_page_has_a_rules_tab_that_builds_its_rows_without_innerhtml_on_data() {
        let port = up().await;
        let r = http(port, "GET", "/", HOST, "").await;
        for need in ["id=\"rules\"", "/v1/rules", "pending", "allow once", "allow session", "min-height:44px", "@media(max-width:480px)"] {
            assert!(r.body.contains(need), "the page lacks {need:?}");
        }
        let js = &r.body[r.body.find("// rules tab").expect("the rules code is marked")..];
        let js = &js[..js.find("// end rules tab").expect("and ends")];
        assert!(!js.contains("innerHTML"), "rows come from textContent, not from markup built out of data");
        assert!(!r.body.contains(&token()));
    }

    async fn sessions_of(port: u16) -> Value {
        let r = http(port, "GET", "/v1/sessions", HOST, &format!("x-mxp-token: {}\r\n", token())).await;
        assert_eq!(r.code, 200, "{}", r.body);
        serde_json::from_str(&r.body).unwrap()
    }

    fn temp_state(n: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mxp-sess-{n}-{}-{}", std::process::id(), random_token()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    async fn free_port() -> u16 {
        tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap().local_addr().unwrap().port()
    }

    #[tokio::test]
    async fn a_call_with_session_headers_is_a_session_of_the_daemon_that_served_it() {
        let (one, two) = (up().await, up().await);
        let h = format!("x-mxp-token: {}\r\nx-mxp-session: aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa\r\nx-mxp-client: codex\r\nx-mxp-project: demo\r\nx-mxp-pid: 4242\r\n", token());
        let r = http_body(one, "POST", "/v1/call", HOST, &h, r#"{"tool":"mxp.rules","args":{}}"#).await;
        assert_eq!(r.code, 200, "{}", r.body);
        let v = sessions_of(one).await;
        let list = v.get("sessions").unwrap_or(&v).as_array().unwrap().clone();
        assert_eq!(list.len(), 1, "{v}");
        let s = &list[0];
        assert_eq!((s["client"].as_str(), s["project"].as_str(), s["pid"].as_str(), s["calls"].as_u64()), (Some("codex"), Some("demo"), Some("4242"), Some(1)), "{s}");
        let v = sessions_of(two).await;
        assert_eq!(v.get("sessions").unwrap_or(&v).as_array().map(|a| a.len()), Some(0), "a second daemon keeps its own memory: {v}");
    }

    #[tokio::test]
    async fn an_empty_sessions_answer_says_why() {
        let v = sessions_of(up().await).await;
        assert_eq!(v["sessions"].as_array().map(|a| a.len()), Some(0), "{v}");
        let reason = v["reason"].as_str().unwrap_or("");
        assert!(reason.contains("no client"), "an empty list carries a reason: {v}");
        assert_eq!(v["other_daemons"], json!([]), "{v}");
    }

    #[tokio::test]
    async fn sessions_name_the_other_daemons_of_the_state_folder_and_never_a_token() {
        let dir = temp_state("other");
        let secret = format!("tok{}", "q".repeat(20));
        std::fs::write(dir.join("rest.json"), format!(r#"{{"pid":1,"port":45678,"token":"{secret}"}}"#)).unwrap();
        std::fs::write(dir.join("hub-4294967295.port"), "45679").unwrap();
        let port = up_dir(Config::default(), dir).await;
        let r = http(port, "GET", "/v1/sessions", HOST, &format!("x-mxp-token: {}\r\n", token())).await;
        assert!(!r.body.contains(&secret), "a token left the daemon: {}", r.body);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        let ports: Vec<u64> = v["other_daemons"].as_array().unwrap().iter().filter_map(|d| d["port"].as_u64()).collect();
        assert_eq!(ports, vec![45678], "the live one is named, the dead pid is not: {v}");
        assert!(v["reason"].as_str().unwrap_or("").contains("45678"), "{v}");
    }

    #[tokio::test]
    async fn a_hub_that_is_not_the_daemon_leaves_a_live_daemons_rest_json_alone() {
        let dir = temp_state("own");
        let first = r#"{"pid":1,"port":45678,"token":"keep"}"#;
        std::fs::write(dir.join("rest.json"), first).unwrap();
        let mut cfg = Config::default();
        cfg.rest.listen = format!("127.0.0.1:{}", free_port().await);
        let port = serve_as(Hub::new(cfg, dir.clone()), false).await.unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("rest.json")).unwrap(), first, "another daemon's rest.json was overwritten");
        let mine = std::fs::read_to_string(dir.join(format!("hub-{}.port", std::process::id()))).unwrap_or_default();
        assert_eq!(mine.trim(), port.to_string(), "every hub says where it listens, without a token");
    }

    #[tokio::test]
    async fn the_daemon_replaces_the_rest_json_of_a_dead_one() {
        let dir = temp_state("dead");
        std::fs::write(dir.join("rest.json"), r#"{"pid":4294967295,"port":45678,"token":"old"}"#).unwrap();
        let mut cfg = Config::default();
        cfg.rest.listen = format!("127.0.0.1:{}", free_port().await);
        let port = serve_as(Hub::new(cfg, dir.clone()), true).await.unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("rest.json")).unwrap()).unwrap();
        assert_eq!((v["pid"].as_u64(), v["port"].as_u64()), (Some(u64::from(std::process::id())), Some(u64::from(port))), "{v}");
    }

    #[tokio::test]
    async fn the_sessions_section_explains_an_empty_list_and_links_the_other_daemons() {
        let r = http(up().await, "GET", "/", HOST, "").await;
        for need in ["r.other_daemons", "no client connected to this daemon; other daemons: ", "r.reason"] {
            assert!(r.body.contains(need), "the page lacks {need:?}");
        }
    }
}
