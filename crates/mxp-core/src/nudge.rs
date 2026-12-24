//! A server that answers back: when a `codemode.run` call does by hand what another MXP tool does better, the
//! reply gets one `hint:` line. The gateway cannot see the client's own Bash tool, only what comes through it.
//! `rule` is pure and tested; `hint` adds a throttle so the same line shows at most once per two minutes.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const EVERY_S: i64 = 120;

fn words(code: &str) -> Vec<Vec<&str>> {
    code.split(['\n', ';', '|', '&']).map(|s| s.split_whitespace().collect::<Vec<_>>()).filter(|w| !w.is_empty()).collect()
}

fn source_file(w: &[&str]) -> bool {
    w.iter().skip(1).any(|a| [".rs", ".ts", ".tsx", ".js", ".py", ".c", ".h", ".cpp", ".go", ".java", ".rb", ".zig"].iter().any(|e| a.trim_matches(|c| c == '"' || c == '\'').ends_with(e)))
}

/// The hint for one call, or None. Only bash code is looked at; the first word of every command counts.
pub fn rule(server: &str, tool: &str, args: &Value) -> Option<&'static str> {
    if (server, tool) != ("codemode", "run") {
        return None;
    }
    if args.get("lang").and_then(|l| l.as_str()).is_some_and(|l| l != "bash" && l != "sh") {
        return None;
    }
    let code = args.get("code")?.as_str()?;
    for w in words(code) {
        let first = w[0].rsplit('/').next().unwrap_or(w[0]);
        match first {
            "grep" | "rg" | "ack" | "fd" => return Some("hint: for code, graphify.find name=... returns file:line from the index without reading files; graphify.links shows who uses a symbol. grep stays right for logs and plain text."),
            "find" if w.iter().any(|a| *a == "-name" || *a == "-iname") => return Some("hint: graphify.find locates symbols and files from the index; find only walks the disk."),
            "cat" | "head" | "tail" | "sed" | "less" if source_file(&w) => return Some("hint: graphify.show returns one symbol's body or a range, not the whole file; an outline first costs less."),
            "curl" | "wget" => return Some("hint: a web page is mediactx.read (Markdown), an API call is an own tool with a host list (codemode.tool); both keep keys and output out of the shell."),
            "git" if !w.iter().skip(1).any(|a| ["push", "clone", "fetch", "pull"].contains(a)) => return Some("hint: gitforge.repo, gitforge.blame, gitforge.find and gitforge.change do git and GitHub/GitLab with fixed arguments and a dry run for writes."),
            _ => {}
        }
    }
    None
}

/// `rule`, but a line already shown in the last two minutes stays quiet.
pub fn hint(server: &str, tool: &str, args: &Value, now: i64) -> Option<&'static str> {
    let h = rule(server, tool, args)?;
    static SEEN: OnceLock<Mutex<HashMap<&'static str, i64>>> = OnceLock::new();
    let mut m = SEEN.get_or_init(Default::default).lock().ok()?;
    if m.get(h).is_some_and(|t| now - t < EVERY_S) {
        return None;
    }
    m.insert(h, now);
    Some(h)
}

/// Adds the hint as one more text block of a successful result; an error result stays as it is.
pub fn attach(v: &mut Value, hint: &str) {
    if v.get("isError").and_then(|b| b.as_bool()).unwrap_or(false) {
        return;
    }
    if let Some(items) = v.get_mut("content").and_then(|c| c.as_array_mut()) {
        items.push(serde_json::json!({"type": "text", "text": hint}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(code: &str) -> Option<&'static str> {
        rule("codemode", "run", &json!({"lang": "bash", "code": code}))
    }

    #[test]
    fn code_search_points_at_graphify() {
        assert!(run("cd x && grep -rn search_text src").unwrap().contains("graphify.find"));
        assert!(run("rg foo | head").unwrap().contains("graphify.find"));
        assert!(run("find . -name '*.rs'").unwrap().contains("graphify.find"));
    }

    #[test]
    fn reading_source_points_at_show_but_logs_do_not() {
        assert!(run("cat src/main.rs").unwrap().contains("graphify.show"));
        assert!(run("sed -n 1,40p crates/a/lib.rs").unwrap().contains("graphify.show"));
        assert!(run("tail -50 build.log").is_none());
    }

    #[test]
    fn network_and_git_have_their_own_servers() {
        assert!(run("curl -s https://x.test/a").unwrap().contains("mediactx.read"));
        assert!(run("git log --oneline -5").unwrap().contains("gitforge."));
        assert!(run("git push origin main").is_none());
    }

    #[test]
    fn quiet_when_nothing_better_exists() {
        assert!(run("cargo test -p mxp-core").is_none());
        assert!(rule("graphify", "find", &json!({"code": "grep x"})).is_none());
        assert!(rule("codemode", "run", &json!({"lang": "ts", "code": "grep x"})).is_none());
        assert!(rule("codemode", "run", &json!({})).is_none());
    }

    #[test]
    fn attach_adds_one_text_block_and_leaves_errors_alone() {
        let mut v = json!({"content": [{"type": "text", "text": "out"}]});
        attach(&mut v, "hint: x");
        assert_eq!(v["content"][1]["text"], "hint: x");
        let mut e = json!({"isError": true, "content": [{"type": "text", "text": "boom"}]});
        attach(&mut e, "hint: x");
        assert_eq!(e["content"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn the_same_line_is_throttled() {
        let a = json!({"lang": "bash", "code": "curl -s http://unique-throttle-test"});
        assert!(hint("codemode", "run", &a, 1000).is_some());
        assert!(hint("codemode", "run", &a, 1060).is_none());
        assert!(hint("codemode", "run", &a, 1000 + EVERY_S + 1).is_some());
    }
}
