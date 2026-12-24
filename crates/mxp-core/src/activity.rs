//! What the dashboard shows of a call: who made it (a client session) and a short form of what went in and what came
//! out. Only the gateway's memory keeps it (the last 300 calls); the SQLite log still holds no arguments or results.
//! Values under a key that looks like a secret are replaced, and everything is cut to a line, so a pasted token or a
//! long file never reaches the page whole.

use std::collections::HashMap;

use serde_json::{json, Value};

/// A caller as the gateway reports it. `id` is the session: a random UUID the gateway draws when it starts (a process
/// id is reused and says nothing across restarts), with the process id in `pid` for debugging. `client` is the program
/// that started it, `project` its folder. `agent` is the agent UUID the call carried (what the caller says, not proof)
/// and `agent_state` what the daemon found: live, ended, unknown, missing, or empty when the gate is off.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Who {
    pub id: String,
    pub client: String,
    pub project: String,
    pub pid: String,
    pub agent: String,
    pub agent_state: String,
}

impl Who {
    /// Header values are plain visible ASCII, at most 40 characters.
    pub fn clean(s: &str) -> String {
        s.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(40).collect::<String>().trim().to_string()
    }
}

fn one_line(s: &str, n: usize) -> String {
    let first = s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let more = s.trim().lines().count() > 1;
    let mut t: String = first.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > n {
        t = t.chars().take(n.saturating_sub(1)).collect::<String>() + "…";
    } else if more {
        t.push_str(" …");
    }
    t
}

fn secret_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    ["token", "secret", "password", "passwd", "apikey", "api_key", "authorization", "credential", "private_key"].iter().any(|w| k.contains(w))
}

/// `k=v k=v` for an arguments object: strings cut to their first line, other values as compact JSON, secrets hidden.
pub fn brief_args(args: &Value) -> String {
    let Some(o) = args.as_object() else {
        return if args.is_null() { String::new() } else { one_line(&args.to_string(), 160) };
    };
    let mut parts = Vec::new();
    for (k, v) in o {
        if v.is_null() {
            continue;
        }
        let s = if secret_key(k) {
            "***".to_string()
        } else if let Some(s) = v.as_str() {
            one_line(s, 90)
        } else {
            one_line(&v.to_string(), 50)
        };
        parts.push(format!("{k}={s}"));
    }
    one_line(&parts.join(" "), 220)
}

/// The first line of what a tool answered: its text blocks, whitespace folded, cut.
pub fn brief_out(v: &Value) -> String {
    let text: Vec<&str> = v["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
    one_line(&text.join("\n"), 200)
}

pub fn brief_err(e: &str) -> String {
    one_line(e, 200)
}

#[derive(Clone, Debug)]
pub struct Sess {
    pub who: Who,
    pub first: i64,
    pub last: i64,
    pub calls: u64,
    pub errors: u64,
    pub last_tool: String,
    pub last_what: String,
    /// The agent id of the latest call that carried one.
    pub last_agent: String,
}

#[derive(Default)]
pub struct Sessions(HashMap<String, Sess>);

impl Sessions {
    pub fn note(&mut self, who: &Who, now: i64, tool: &str, what: &str, ok: bool) {
        self.0.retain(|_, s| now - s.last < 86400);
        let s = self.0.entry(who.id.clone()).or_insert_with(|| Sess { who: who.clone(), first: now, last: now, calls: 0, errors: 0, last_tool: String::new(), last_what: String::new(), last_agent: String::new() });
        if !who.agent.is_empty() {
            s.last_agent = who.agent.clone();
        }
        s.last = now;
        s.calls += 1;
        s.errors += u64::from(!ok);
        s.last_tool = tool.to_string();
        s.last_what = what.to_string();
    }

    /// Newest first. A session is active when it called something in the last five minutes.
    pub fn json(&self, now: i64) -> Value {
        let mut v: Vec<&Sess> = self.0.values().collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.last));
        Value::Array(v.iter().map(|s| json!({"id": s.who.id, "pid": s.who.pid, "last_agent": s.last_agent, "client": s.who.client, "project": s.who.project, "first_ts": s.first, "last_ts": s.last, "active": now - s.last < 300, "calls": s.calls, "errors": s.errors, "last_tool": s.last_tool, "last_what": s.last_what})).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_are_one_short_line_and_secrets_are_hidden() {
        let a = json!({"lang": "bash", "code": "set -e\ncargo test\necho done", "api_token": "abc123", "net": true, "skip": null});
        let s = brief_args(&a);
        assert!(s.contains("lang=bash") && s.contains("code=set -e …") && s.contains("net=true"), "{s}");
        assert!(s.contains("api_token=***") && !s.contains("abc123") && !s.contains("skip"), "{s}");
        assert!(brief_args(&json!({"x": "y".repeat(500)})).chars().count() <= 221);
        assert_eq!(brief_args(&Value::Null), "");
    }

    #[test]
    fn output_is_the_first_line_of_the_text() {
        let v = json!({"content": [{"type": "text", "text": "\n  frees 4.0G,   expected loss 12\nmore\nlines"}]});
        assert_eq!(brief_out(&v), "frees 4.0G, expected loss 12 …");
        assert_eq!(brief_out(&json!({})), "");
    }

    #[test]
    fn sessions_count_and_expire() {
        let w = Who { id: "41".into(), client: "claude".into(), project: "mxp".into(), ..Default::default() };
        let mut s = Sessions::default();
        s.note(&w, 1000, "external.sys", "action=mem", true);
        s.note(&w, 1010, "graphify.find", "q=x", false);
        let j = s.json(1100);
        assert_eq!((j[0]["calls"].as_u64(), j[0]["errors"].as_u64(), j[0]["active"].as_bool()), (Some(2), Some(1), Some(true)));
        assert_eq!(j[0]["last_tool"], "graphify.find");
        assert_eq!(s.json(1500)[0]["active"].as_bool(), Some(false));
        s.note(&Who { id: "42".into(), ..Default::default() }, 1000 + 90000, "a.b", "", true);
        assert_eq!(s.json(1000 + 90000).as_array().unwrap().len(), 1, "a day old session is dropped");
    }

    #[test]
    fn a_session_shows_its_pid_and_the_last_agent() {
        let w = Who { id: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), client: "qwen".into(), project: "mxp".into(), pid: "4242".into(), agent: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".into(), ..Default::default() };
        let mut s = Sessions::default();
        s.note(&w, 1000, "a.b", "", true);
        s.note(&Who { agent: String::new(), ..w.clone() }, 1001, "a.b", "", true);
        let j = s.json(1002);
        assert_eq!((j[0]["pid"].as_str(), j[0]["last_agent"].as_str()), (Some("4242"), Some("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb")), "a call without an id does not erase the last one: {j}");
    }

    #[test]
    fn header_values_are_cleaned() {
        assert_eq!(Who::clean("cla\nude\u{0}  "), "claude");
        assert_eq!(Who::clean(&"x".repeat(100)).len(), 40);
    }
}
