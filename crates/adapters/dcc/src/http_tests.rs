//! Every tool against a fake gateway on 127.0.0.1. No real DCC host, no real gateway and no network are used.

use serde_json::{Value, json};

use crate::fake::{self, Fake, Rq, Rs, TOKEN, ok, status};
use crate::text::ENV_LOCK;

const BLENDER: &str = "3f9a1c2e-0000-4000-8000-000000000001";
const MAYA: &str = "7b0d44aa-0000-4000-8000-000000000002";

fn call(tool: &str, v: Value) -> (String, bool) {
    crate::call(tool, v.as_object().unwrap())
}

fn good(tool: &str, v: Value) -> String {
    let (t, e) = call(tool, v);
    assert!(!e, "{t}");
    t
}

fn bad(tool: &str, v: Value) -> String {
    let (t, e) = call(tool, v);
    assert!(e, "expected an error, got: {t}");
    t
}

fn body(rq: &Rq) -> Value {
    serde_json::from_slice(&rq.body).unwrap_or(Value::Null)
}

fn instances() -> String {
    json!({"total": 3, "instances": [
        {"instance_id": BLENDER, "instance_short": "3f9a1c2e", "dcc_type": "blender", "version": "5.2.6", "scene": "/work/crate.blend",
         "mcp_url": "http://127.0.0.1:41233/mcp", "transport": {"ready": true, "status": "available"}, "dispatch_ready": true,
         "capabilities": {"tool_count": 14, "loaded_skills": ["blender-scene"]}, "lifecycle": {"pid": 4242, "instance_type": "gui"}},
        {"instance_id": MAYA, "instance_short": "7b0d44aa", "dcc_type": "maya", "version": "2025", "scene": null,
         "mcp_url": "http://127.0.0.1:41240/mcp", "transport": {"ready": false, "status": "booting"}, "dispatch_ready": null,
         "capabilities": {"tool_count": 0}, "lifecycle": {"pid": 5151, "instance_type": "standalone"}},
        {"instance_id": "00000000-0000-4000-8000-0000000000ff", "dcc_type": "__gateway__", "mcp_url": "http://127.0.0.1:9765/mcp"}
    ]})
    .to_string()
}

fn gateway(rq: &Rq) -> Rs {
    let p = rq.path.as_str();
    let b = body(rq);
    match (rq.method.as_str(), p) {
        ("GET", "/v1/instances") => ok(&instances()),
        ("GET", "/v1/context") => ok(r#"{"scene":null,"version":"5.2.6 LTS","dcc":"blender","documents":[],"loaded_skill_count":2,"action_count":434}"#),
        ("POST", "/v1/search") => {
            if b["query"] == "nothing" {
                return ok(r#"{"total":0,"hits":[]}"#);
            }
            ok(&json!({"search_id": "s1", "total": 3, "hits": [
                {"rank": 1, "slug": "blender.3f9a1c2e.blender_scene__list_objects", "skill": "blender-scene", "action": "blender_scene__list_objects", "dcc": "blender", "loaded": true, "summary": "List file objects with optional scene membership"},
                {"rank": 2, "slug": "blender.3f9a1c2e.blender_scripting__execute_python", "skill": "blender-scripting", "action": "execute_python", "dcc": "blender", "loaded": true, "summary": "Execute a Python code snippet inside Blender"},
                {"rank": 3, "slug": "blender.3f9a1c2e.blender_render__render_frame", "skill": "blender-render", "action": "render_frame", "dcc": "blender", "loaded": false,
                 "next_step": {"action": "load_skill", "arguments": {"skill_name": "blender-render", "dcc_type": "blender", "instance_id": BLENDER}}}
            ]}).to_string())
        }
        ("POST", "/v1/describe") => {
            let slug = b["tool_slug"].as_str().unwrap_or("");
            if slug.ends_with("list_objects") {
                ok(r#"{"record":{"slug":"x"},"tool":{"name":"list_objects","description":"List file objects with optional scene membership","input_schema":{"type":"object","required":["scene"],"properties":{"scene":{"type":"string","description":"scene name"},"limit":{"type":["integer","null"],"description":"max rows"},"kind":{"type":"string","enum":["mesh","light","camera"]}}},"annotations":{"readOnlyHint":true,"destructiveHint":false}}}"#)
            } else if slug.ends_with("execute_python") {
                ok(r#"{"tool":{"name":"execute_python","description":"Execute a Python code snippet","input_schema":{"type":"object","required":["code"],"properties":{"code":{"type":"string"}}},"annotations":{"readOnlyHint":false,"destructiveHint":false}}}"#)
            } else if slug.ends_with("runit") {
                ok(r#"{"entry":{},"description":"Run a thing","input_schema":{"type":"object","properties":{}},"annotations":{"readOnlyHint":false,"destructiveHint":false},"metadata":{"dcc":{"risk":"host_script_execution"}}}"#)
            } else if slug.ends_with("delete_object") {
                ok(r#"{"tool":{"name":"delete_object","description":"Delete an object","input_schema":{"type":"object","properties":{"name":{"type":"string"}}},"annotations":{"readOnlyHint":false,"destructiveHint":true}}}"#)
            } else if slug.ends_with("create_cube") || slug.ends_with("render_frame") {
                ok(r#"{"tool":{"name":"create_cube","description":"Add a cube","input_schema":{"type":"object","properties":{"size":{"type":"number"}}},"annotations":{"readOnlyHint":false,"destructiveHint":false}}}"#)
            } else {
                status(404, r#"{"kind":"unknown-slug","message":"no action registered for slug 'x'","hint":"call /v1/search to list available tools","candidates":["blender.3f9a1c2e.blender_scene__list_objects"]}"#)
            }
        }
        ("POST", "/v1/call") => {
            let slug = b["tool_slug"].as_str().unwrap_or("");
            if slug.ends_with("list_objects") {
                ok(r#"{"slug":"s","output":{"objects":["Cube","Camera"],"count":2},"request_id":"r1"}"#)
            } else if slug.ends_with("create_cube") {
                ok(r#"{"slug":"s","output":"created Cube.001","request_id":"r2"}"#)
            } else if slug.ends_with("sleepy") {
                Rs { status: 202, headers: vec![("Content-Type".into(), "application/json".into())], body: br#"{"slug":"s","output":{"job_id":"j-9","status":"pending"},"request_id":"r3"}"#.to_vec() }
            } else if slug.ends_with("render_frame") {
                status(409, r#"{"kind":"skill-not-loaded","message":"skill 'blender-render' owning action 'x' is not loaded","hint":"load it first"}"#)
            } else if slug.ends_with("echo_secret") {
                status(500, &format!(r#"{{"kind":"backend-error","message":"failed with Authorization: Bearer {TOKEN} and http://u:pw@h/x"}}"#))  // publish-check: ok (fake credentials)
            } else {
                ok(r#"{"slug":"s","output":{"ran":true},"request_id":"r4"}"#)
            }
        }
        ("POST", "/v1/load_skill") => ok(r#"{"loaded":true,"skill_name":"blender-render","tools":["render_frame","render_animation"]}"#),
        ("POST", "/v1/unload_skill") => ok(r#"{"unloaded":true}"#),
        _ => status(404, r#"{"kind":"bad-request","message":"no route"}"#),
    }
}

fn start() -> Fake {
    let f = Fake::start(gateway);
    fake::env(&f.url);
    f
}

#[test]
fn sessions_lists_hosts_hides_the_gateway_row_and_filters() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = start();
    let t = good("sessions", json!({}));
    assert!(t.contains("blender") && t.contains("5.2.6") && t.contains("crate.blend") && t.contains("maya") && t.contains("booting"), "{t}");
    assert!(t.contains(BLENDER), "full id is needed for load: {t}");
    assert!(!t.contains("__gateway__"), "{t}");
    assert!(t.contains("next: find"), "{t}");
    let only = good("sessions", json!({"dcc": "maya"}));
    assert!(only.contains("maya") && !only.contains("blender"), "{only}");
    let r = &f.requests()[0];
    assert_eq!((r.method.as_str(), r.path.as_str()), ("GET", "/v1/instances"));
    assert_eq!(r.header("accept"), Some("application/json"), "the gateway answers TOON unless JSON is asked for");
    assert!(r.header("authorization").is_none(), "no token set, no header");
}

#[test]
fn sessions_falls_back_to_the_registry_file_when_the_gateway_is_down() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    fake::env("http://127.0.0.1:1");
    let reg = std::path::PathBuf::from(std::env::var("DCC_MCP_REGISTRY_DIR").unwrap());
    std::fs::create_dir_all(&reg).unwrap();
    let me = std::process::id();
    let rows = json!([
        {"dcc_type": "blender", "instance_id": BLENDER, "host": "127.0.0.1", "port": 41233, "version": "5.2.6", "scene": "/work/a.blend", "pid": me},
        {"dcc_type": "houdini", "instance_id": MAYA, "host": "127.0.0.1", "port": 41999, "pid": u32::MAX},
        {"dcc_type": "__gateway__", "instance_id": "00000000-0000-4000-8000-0000000000ff", "host": "127.0.0.1", "port": 9765, "pid": me}
    ]);
    std::fs::write(reg.join("services.json"), rows.to_string()).unwrap();
    let t = good("sessions", json!({}));
    assert!(t.contains("gateway not reachable") && t.contains("blender") && t.contains("41233"), "{t}");
    assert!(!t.contains("houdini"), "a row whose process is gone is not live: {t}");
    assert!(!t.contains("__gateway__"), "{t}");
}

#[test]
fn find_shows_hits_how_to_load_and_what_to_do_next() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = start();
    let t = good("find", json!({"q": "render a frame", "dcc": "blender", "n": 5}));
    assert!(t.contains("blender.3f9a1c2e.blender_scene__list_objects"), "{t}");
    assert!(t.contains("List file objects"), "summary is shown: {t}");
    assert!(t.contains("unloaded") && t.contains("action=load") && t.contains("skill=blender-render") && t.contains(BLENDER), "{t}");
    assert!(t.contains("next: call action=describe slug=blender.3f9a1c2e.blender_scene__list_objects"), "{t}");
    let r = f.requests().into_iter().find(|r| r.path == "/v1/search").unwrap();
    let b = body(&r);
    assert_eq!((b["query"].as_str(), b["limit"].as_u64(), b["dcc_type"].as_str()), (Some("render a frame"), Some(5), Some("blender")));
    assert_eq!(b["response_format"], "json");
    assert_eq!(b["loaded_only"], false, "unloaded skills must show up, or the tool is never found");
}

#[test]
fn find_with_no_hit_says_what_to_try() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _f = start();
    let t = good("find", json!({"q": "nothing"}));
    assert!(t.contains("no tool") && t.contains("sessions"), "{t}");
    assert!(bad("find", json!({})).contains("q"));
}

#[test]
fn describe_prints_a_one_line_signature() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _f = start();
    let t = good("call", json!({"action": "describe", "slug": "blender.3f9a1c2e.blender_scene__list_objects"}));
    assert!(t.contains("scene: string!") && t.contains("limit: integer|null") && t.contains("kind: mesh|light|camera"), "{t}");
    assert!(t.contains("read-only"), "{t}");
    assert!(t.contains("next: call action=run"), "{t}");
}

#[test]
fn describe_of_a_wrong_slug_gives_the_candidates() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _f = start();
    let t = bad("call", json!({"action": "describe", "slug": "blender.3f9a1c2e.nope"}));
    assert!(t.contains("unknown-slug") && t.contains("blender_scene__list_objects"), "{t}");
}

#[test]
fn a_read_only_tool_runs_at_once_and_arguments_stay_an_object() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = start();
    let t = good("call", json!({"action": "run", "slug": "blender.3f9a1c2e.blender_scene__list_objects", "args": {"scene": "Scene"}}));
    assert!(t.contains("Cube") && t.contains("\"count\":2"), "{t}");
    let r = f.requests().into_iter().find(|r| r.path == "/v1/call").unwrap();
    assert_eq!(body(&r)["arguments"], json!({"scene": "Scene"}));
    // args sent as text that holds an object work too
    good("call", json!({"action": "run", "slug": "blender.3f9a1c2e.blender_scene__list_objects", "args": "{\"scene\":\"S2\"}"}));
    let last = f.requests().into_iter().filter(|r| r.path == "/v1/call").last().unwrap();
    assert_eq!(body(&last)["arguments"], json!({"scene": "S2"}));
    assert!(bad("call", json!({"action": "run", "slug": "x.y.z", "args": "not json"})).contains("JSON object"));
}

#[test]
fn an_ordinary_scene_edit_runs_without_confirm() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = start();
    let t = good("call", json!({"action": "run", "slug": "blender.3f9a1c2e.blender_objects__create_cube", "args": {"size": 2}}));
    assert!(t.contains("created Cube.001"), "{t}");
    assert!(f.paths().iter().any(|p| p == "POST /v1/call"));
}

#[test]
fn a_destructive_tool_and_a_script_runner_answer_with_a_plan_and_run_nothing() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = start();
    for (slug, why) in [("blender.3f9a1c2e.blender_objects__delete_object", "destructive"), ("blender.3f9a1c2e.blender_scripting__execute_python", "runs code")] {
        let t = good("call", json!({"action": "run", "slug": slug, "args": {"code": "print(1)", "name": "Cube"}}));
        assert!(t.contains("DRY RUN") && t.contains("confirm=true") && t.contains(why), "{t}");
    }
    assert!(!f.paths().iter().any(|p| p == "POST /v1/call"), "a plan must not call the host: {:?}", f.paths());
    let t = good("call", json!({"action": "run", "slug": "blender.3f9a1c2e.blender_objects__delete_object", "args": {"name": "Cube"}, "confirm": true}));
    assert!(t.contains("ran"), "{t}");
    assert!(f.paths().iter().any(|p| p == "POST /v1/call"));
}

#[test]
fn errors_carry_kind_message_and_hint() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _f = start();
    let t = bad("call", json!({"action": "run", "slug": "blender.3f9a1c2e.blender_render__render_frame"}));
    assert!(t.contains("skill-not-loaded") && t.contains("load it first") && t.contains("next: call action=load skill=blender-render"), "{t}");
}

#[test]
fn a_job_answer_shows_the_job_id() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _f = start();
    let t = good("call", json!({"action": "run", "slug": "blender.3f9a1c2e.blender_x__sleepy", "confirm": true}));
    assert!(t.contains("job") && t.contains("j-9"), "{t}");
}

#[test]
fn load_resolves_a_short_session_id_and_lists_the_new_tools() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = start();
    let t = good("call", json!({"action": "load", "skill": "blender-render", "dcc": "blender", "session": "3f9a1c2e"}));
    assert!(t.contains("render_frame") && t.contains("render_animation"), "{t}");
    let r = f.requests().into_iter().find(|r| r.path == "/v1/load_skill").unwrap();
    let b = body(&r);
    assert_eq!((b["skill_name"].as_str(), b["dcc_type"].as_str(), b["instance_id"].as_str()), (Some("blender-render"), Some("blender"), Some(BLENDER)));
    assert!(bad("call", json!({"action": "load", "dcc": "blender"})).contains("skill"));
    assert!(bad("call", json!({"action": "load", "skill": "s", "dcc": "blender", "session": "zzzz"})).contains("no session"));
    let u = good("call", json!({"action": "unload", "skill": "blender-render", "dcc": "blender", "session": BLENDER}));
    assert!(!u.is_empty());
    assert!(f.paths().iter().any(|p| p == "POST /v1/unload_skill"));
}

#[test]
fn the_token_goes_in_the_header_and_never_into_an_answer() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = start();
    unsafe { std::env::set_var("DCC_MCP_API_KEY", TOKEN) };
    let t = bad("call", json!({"action": "run", "slug": "blender.3f9a1c2e.blender_x__echo_secret", "confirm": true}));
    unsafe { std::env::remove_var("DCC_MCP_API_KEY") };
    assert!(!t.contains(TOKEN), "token leaked: {t}");
    assert!(!t.contains("u:pw"), "password in url leaked: {t}");
    let want = format!("Bearer {TOKEN}");
    assert!(f.requests().iter().all(|r| r.header("authorization") == Some(want.as_str())));
}

#[test]
fn a_401_tells_where_the_token_goes_without_naming_one() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::start(|_| status(401, r#"{"kind":"unauthorized","message":"missing Authorization header"}"#));
    fake::env(&f.url);
    let t = bad("sessions", json!({}));
    assert!(t.contains("unauthorized") && t.contains("DCC_MCP_API_KEY"), "{t}");
}

#[test]
fn another_host_is_refused_before_any_request_is_made() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = start();
    let t = bad("sessions", json!({"url": "http://192.0.2.7:9765"}));
    assert!(t.contains("not loopback") && t.contains("DCC_BRIDGE_HOSTS"), "{t}");
    assert!(f.requests().is_empty());
}

#[test]
fn a_url_argument_reaches_a_single_host_adapter() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let other = Fake::start(|rq| if rq.path == "/v1/instances" { ok(r#"[{"instance_id":"aaaaaaaa-0000-4000-8000-000000000009","dcc_type":"godot","version":"4.4"}]"#) } else { status(404, "{}") });
    let _f = start();
    let t = good("sessions", json!({"url": other.url}));
    assert!(t.contains("godot") && t.contains("4.4"), "{t}");
}

#[test]
fn a_toon_or_html_answer_is_reported_not_guessed() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::start(|_| Rs { status: 200, headers: vec![("Content-Type".into(), "application/toon".into())], body: b"total: 0\nhits[0]:".to_vec() });
    fake::env(&f.url);
    let t = bad("find", json!({"q": "x"}));
    assert!(t.contains("not JSON"), "{t}");
}

#[test]
fn host_text_is_cleaned() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::start(|_| ok(r#"{"slug":"s","output":"name \u001b[31mred\u001b[0m\u0007 ok","request_id":"r"}"#));
    fake::env(&f.url);
    let t = good("call", json!({"action": "run", "slug": "blender.a.b__read_only_thing", "confirm": true}));
    assert!(t.contains("name red ok"), "{t}");
}

#[test]
fn unknown_action_names_the_choices() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _f = start();
    let t = bad("call", json!({"action": "zap"}));
    assert!(t.contains("describe|run|load|unload"), "{t}");
}

#[test]
fn answers_the_mcp_handshake_and_lists_three_small_tools() {
    use crate::handle;
    let r = handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}})).unwrap();
    assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
    assert!(handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
    let l = handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
    let tools = &l["result"]["tools"];
    assert_eq!(tools.as_array().unwrap().len(), 3);
    let bytes = tools.to_string().len();
    assert!(bytes < 3500, "tool list is {bytes} bytes");
    assert_eq!(handle(&json!({"jsonrpc": "2.0", "id": 3, "method": "nope"})).unwrap()["error"]["code"], -32601);
}

#[test]
fn numbers_are_accepted_where_text_is_meant() {
    let a = json!({"n": 3, "confirm": "true"});
    let p = crate::plain(a.as_object().unwrap());
    let a = crate::Args(&p);
    assert_eq!((a.n("n"), a.b("confirm")), (Some(3), true));
}

#[test]
fn a_host_risk_class_triggers_the_plan_even_when_the_name_and_hints_look_harmless() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = start();
    let t = good("call", json!({"action": "run", "slug": "blender.3f9a1c2e.blender_misc__runit"}));
    assert!(t.contains("DRY RUN") && t.contains("risk class"), "{t}");
    assert!(!f.paths().iter().any(|p| p == "POST /v1/call"));
}

#[test]
fn a_single_host_adapter_without_instances_is_listed_from_its_context() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = Fake::start(|rq| match rq.path.as_str() {
        "/v1/context" => ok(r#"{"scene":null,"version":"5.2.6 LTS","dcc":"blender","action_count":434}"#),
        _ => Rs { status: 404, headers: vec![], body: Vec::new() },
    });
    fake::env(&f.url);
    let t = good("sessions", json!({}));
    assert!(t.contains("blender 5.2.6 LTS") && t.contains("tools=434") && t.contains("one host adapter"), "{t}");
}
