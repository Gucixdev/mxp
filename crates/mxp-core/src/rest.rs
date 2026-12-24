//! Local REST face: status, search, describe, call, stop, and an event stream. Loopback only.
//!
//! Guards: the Host header must be this server's own loopback address (blocks DNS rebinding), a request with a
//! foreign Origin is refused (blocks other web pages), and every /v1 route needs the token from `rest.json`.
//! The dashboard at `/` gets the token embedded; a page of another origin cannot read it (no CORS headers).

use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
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
}

fn random_token() -> String {
    use std::io::Read;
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
        let q_token = req.uri().query().and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=")));
        let h_token = h.get("x-mxp-token").and_then(|v| v.to_str().ok());
        if h_token.or(q_token).and_then(|p| presented(p, &app.token)).is_none() {
            return (StatusCode::UNAUTHORIZED, "token needed (see rest.json in the state dir)").into_response();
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
    if given == token {
        return Some(None);
    }
    let name = given.strip_prefix(token)?.strip_prefix('.')?;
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

/// The session a gateway speaks for, from its headers; a request without them (the dashboard) has none.
fn who(h: &HeaderMap) -> Option<Who> {
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(Who::clean).unwrap_or_default();
    let id = get("x-mxp-session");
    (!id.is_empty()).then(|| Who { id, client: get("x-mxp-client"), project: get("x-mxp-project") })
}

async fn call(State(a): State<App>, h: HeaderMap, Json(b): Json<CallBody>) -> Response {
    let args = if b.args.is_null() { json!({}) } else { b.args };
    let via = h.get("x-mxp-token").and_then(|v| v.to_str().ok()).and_then(|p| presented(p, &a.token)).flatten();
    match a.hub.call_via(via, who(&h).as_ref(), &b.tool, args, b.timeout_s).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::BAD_GATEWAY, e),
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
    Json(a.hub.sessions_json())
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

async fn dashboard(State(a): State<App>, _h: HeaderMap) -> Html<String> {
    Html(DASH.replace("__TOKEN__", &a.token))
}

/// Bind the first free port from the configured one, write `rest.json`, serve in the background.
pub async fn serve(hub: Arc<Hub>) -> Option<u16> {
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
    let app = App { hub: hub.clone(), token: Arc::new(random_token()), port };
    *crate::child::REST.lock().unwrap() = Some((port, app.token.to_string()));
    let router = Router::new()
        .route("/", get(dashboard))
        .route("/v1/status", get(status))
        .route("/v1/status.txt", get(status_txt))
        .route("/v1/doctor", get(doctor))
        .route("/v1/calls", get(calls))
        .route("/v1/sessions", get(sessions))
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
        .with_state(app.clone());
    let info = json!({"pid": std::process::id(), "port": port, "token": *app.token}).to_string();
    let path = hub.dir.join("rest.json");
    let _ = std::fs::create_dir_all(&hub.dir);
    if std::fs::write(&path, info).is_ok() {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Some(port)
}

const DASH: &str = include_str!("dashboard.html");

#[cfg(test)]
mod tests {
    use super::presented;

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
}
