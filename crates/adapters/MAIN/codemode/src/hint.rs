//! The last line of a `run` answer that tells the model to keep a repeated command as a snippet, or to run the one that already exists.
//! `nudge.rs` in mxp-core cannot do this: it sits in the gateway, which has no view of codemode's runs. The numbers come from `db::Db::seen`
//! (one query on `runs(norm, ts)`); the text is built here. Never touches the exit code or stdout; silent for runs of a snippet.

use crate::db::Db;

/// Environment variable: `off`, `0`, `false` or `no` switches the hint off.
pub const ENV: &str = "MXP_CODEMODE_HINTS";
/// Repeats in the window that make a command worth a snippet.
pub const REPEATS: i64 = 3;
pub const WINDOW_S: i64 = 86400;
/// A normalized command shorter than this (`ls`, `echo ok`) is not worth a snippet.
const MIN_LEN: usize = 15;

pub fn enabled(v: Option<&str>) -> bool {
    !matches!(v.map(|s| s.trim().to_lowercase()).as_deref(), Some("off" | "0" | "false" | "no"))
}

/// The run with digits, absolute paths and quoted strings folded, so `rg -n "foo" /a/b 12` and `rg -n 'bar' /c 7` are the same command.
/// ts: strings in `'`, `"` and backticks, and comments are dropped; `tools.x.y(` and `adapters.x` stay, they are what the script does.
pub fn normalize(lang: &str, code: &str) -> String {
    let ts = lang == "ts";
    let ch: Vec<char> = code.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        let next = ch.get(i + 1).copied();
        let after_word = out.chars().last().is_some_and(|p| p.is_alphanumeric() || "_)]".contains(p));
        if ts && c == '/' && next == Some('/') && !out.ends_with(':') {
            while i < ch.len() && ch[i] != '\n' {
                i += 1;
            }
        } else if ts && c == '/' && next == Some('*') {
            i += 2;
            while i < ch.len() && !(ch[i] == '*' && ch.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i += 2;
            out.push(' ');
        } else if !ts && c == '#' && !after_word && !out.ends_with(['$', '\\']) {
            while i < ch.len() && ch[i] != '\n' {
                i += 1;
            }
        } else if c == '\'' || c == '"' || (ts && c == '`') {
            i += 1;
            while i < ch.len() && ch[i] != c {
                i += if ch[i] == '\\' && (ts || c == '"') { 2 } else { 1 };
            }
            i += 1;
            out.push_str("''");
        } else if c.is_ascii_digit() {
            while i < ch.len() && (ch[i].is_ascii_digit() || (ch[i] == '.' && ch.get(i + 1).is_some_and(|d| d.is_ascii_digit()))) {
                i += 1;
            }
            out.push('0');
        } else if !after_word && ((c == '/' && next.is_some_and(|n| n.is_alphanumeric() || "._-~".contains(n))) || (c == '~' && next == Some('/'))) {
            while i < ch.len() && !ch[i].is_whitespace() && !"'\"`;|&)(,<>}".contains(ch[i]) {
                i += 1;
            }
            out.push_str("/P");
        } else if c.is_whitespace() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out.trim().to_string()
}

fn hash(lang: &str, norm: &str) -> i64 {
    crate::db::fnv(format!("{lang}\0{norm}").as_bytes())
}

/// Hash of `lang` and the normalized code: the key of `runs.norm`.
pub fn key(lang: &str, code: &str) -> i64 {
    hash(lang, &normalize(lang, code))
}

/// A name to put after save_as: the command or the tool the code is about.
pub fn suggest(lang: &str, code: &str) -> String {
    const BORING: &[&str] = &["cd", "export", "set", "echo", "exit", "true", "mkdir", "mx", "test", "printf", "let", "local", "source", "unset"];
    let word = if lang == "ts" {
        crate::db::ts_words(code).into_iter().next().map(|w| w.strip_prefix("tools.").map(|r| r.replace('.', "-")).unwrap_or(w))
    } else {
        let all = crate::db::command_words(code);
        all.iter().find(|w| !BORING.contains(&w.as_str())).or(all.first()).cloned().map(|w| w.strip_prefix("mx:").map(str::to_string).unwrap_or(w))
    };
    let n: String = word.unwrap_or_default().to_lowercase().chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || "_-.".contains(c) { c } else { '-' }).collect();
    let n: String = n.trim_matches('-').chars().take(24).collect();
    if n.is_empty() {
        if lang == "ts" { "ts-snippet".into() } else { "snippet-new".into() }
    } else {
        n
    }
}

/// The hint line for a run that has just been recorded, or None. `by_snippet`: the run was `snippet=`; `saving`: it has save_as.
/// First choice: a saved snippet of the same language whose code the run equals or starts with. Else, when the same normalized command
/// ran `REPEATS` times or more in the last day (the run itself included): the name to save it under.
pub fn line(db: &Db, lang: &str, code: &str, ok: bool, by_snippet: bool, saving: bool, now: i64) -> Option<String> {
    if !ok || by_snippet || saving {
        return None;
    }
    let norm = normalize(lang, code);
    let name = suggest(lang, code);
    let (snip, n, taken) = db.seen(lang, code, hash(lang, &norm), &name, now - WINDOW_S);
    if let Some(s) = snip {
        return Some(format!("hint: run snippet={s}"));
    }
    if n >= REPEATS && norm.chars().count() >= MIN_LEN {
        return Some(format!("hint: seen {n} times, save it: save_as={}", if taken { format!("{name}-2") } else { name }));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn bash_normalization_folds_digits_paths_and_strings() {
        let a = normalize("bash", "rg -n \"foo bar\" /home/u/x/src 12");
        assert_eq!(a, normalize("bash", "rg -n 'other' /tmp/y 7"));
        assert_ne!(a, normalize("bash", "fd -n 'other' /tmp/y 7"), "the command stays the identity");
        assert_eq!(normalize("bash", "head  -20   ~/a/b\n\ncat /x | wc -l"), "head -0 /P cat /P | wc -l", "digits to 0, paths to /P, blanks collapse");
        assert_ne!(key("bash", "echo hi"), key("ts", "echo hi"), "the language is part of the key");
    }

    #[test]
    fn ts_normalization_keeps_the_calls_and_folds_the_rest() {
        let a = normalize("ts", "const r = await tools.mem0.search({ query: \"abc\", limit: 5 }); // why\nconsole.log(r.length, `n=${r.length}`)");
        let b = normalize("ts", "const r = await tools.mem0.search({ query: 'zzz', limit: 20 });\nconsole.log(r.length, `other`) /* c */");
        assert_eq!(a, b);
        assert!(a.contains("tools.mem0.search("), "{a}");
        assert_ne!(a, normalize("ts", "const r = await tools.mem0.add({ query: 'zzz', limit: 20 });\nconsole.log(r.length, `other`)"), "another tool is another run");
        assert!(normalize("ts", "await adapters.slack.post('/a/b', 3)").contains("adapters.slack.post("));
    }

    #[test]
    fn suggested_names_come_from_the_command_or_tool() {
        assert_eq!(suggest("bash", "cd /x && export A=1; rg -n foo src | head"), "rg");
        assert_eq!(suggest("bash", "mx forge.repo '{\"action\":\"log\"}'"), "forge.repo");
        assert_eq!(suggest("ts", "const r = await tools.mem0.search({})"), "mem0-search");
        assert_eq!(suggest("ts", "1 + 1"), "ts-snippet");
        assert_eq!(suggest("bash", "\"$HOME/bin/Ast_Grep\" run"), "ast_grep");
    }

    fn db() -> Db {
        Db::open(Path::new(":memory:")).unwrap()
    }
    fn go(d: &Db, lang: &str, code: &str) -> Option<String> {
        d.record_run(lang, code, None, 1, Some(0), true, 0);
        line(d, lang, code, true, false, false, super::super::now())
    }

    #[test]
    fn the_third_repeat_in_a_day_says_save_it() {
        let d = db();
        assert_eq!(go(&d, "bash", "rg -n \"foo\" /a/one 1 | head -5"), None);
        assert_eq!(go(&d, "bash", "rg -n \"bar\" /a/two 2 | head -5"), None);
        let h = go(&d, "bash", "rg -n \"baz\" /a/three 3 | head -5").unwrap();
        assert_eq!(h, "hint: seen 3 times, save it: save_as=rg", "{h}");
        assert!(go(&d, "bash", "rg -n \"qux\" /a/four 4 | head -5").unwrap().contains("seen 4 times"));
        assert_eq!(go(&d, "bash", "fd -e rs src/other/place 9"), None, "another command counts from 1");
    }

    #[test]
    fn ts_repeats_count_like_bash() {
        let d = db();
        for i in 1..=2 {
            assert_eq!(go(&d, "ts", &format!("const r = await tools.mem0.search({{ query: \"q{i}\", limit: {i} }}); console.log(r)")), None);
        }
        let h = go(&d, "ts", "const r = await tools.mem0.search({ query: \"zz\", limit: 9 }); console.log(r)").unwrap();
        assert_eq!(h, "hint: seen 3 times, save it: save_as=mem0-search");
        assert_eq!(go(&d, "bash", "const r = await tools.mem0.search({ query: \"zz\", limit: 9 }); console.log(r)"), None, "the same text in the other language is another key");
    }

    #[test]
    fn runs_older_than_a_day_do_not_count() {
        let d = db();
        let code = "rg -n pattern-here /a/b | head -20";
        for _ in 0..3 {
            d.record_run("bash", code, None, 1, Some(0), true, 0);
        }
        assert!(line(&d, "bash", code, true, false, false, super::super::now()).is_some());
        assert_eq!(line(&d, "bash", code, true, false, false, super::super::now() + WINDOW_S + 60), None);
    }

    #[test]
    fn a_saved_snippet_that_matches_is_named_instead() {
        let d = db();
        d.save_snippet("rg-head", "bash", "rg -n \"$1\" src | head -5", "", "").unwrap();
        d.save_snippet("tsq", "ts", "const r = await tools.mem0.search({ query: args[0] }); console.log(r)", "", "").unwrap();
        assert_eq!(go(&d, "bash", "rg -n \"$1\" src | head -5").unwrap(), "hint: run snippet=rg-head");
        assert_eq!(go(&d, "bash", "rg -n \"$1\" src | head -5 | sort").unwrap(), "hint: run snippet=rg-head", "starts like the snippet");
        assert_eq!(go(&d, "ts", "const r = await tools.mem0.search({ query: args[0] }); console.log(r)").unwrap(), "hint: run snippet=tsq");
        assert_eq!(go(&d, "ts", "rg -n \"$1\" src | head -5"), None, "a snippet of the other language does not match");
        assert_eq!(go(&d, "bash", "rg -n x src | head -5 /* different */"), None);
    }

    #[test]
    fn once_saved_the_same_command_names_the_snippet_not_save_it_again() {
        let d = db();
        for i in 1..=3 {
            go(&d, "bash", &format!("rg -n \"foo{i}\" /a/{i} | sort -u | head -5"));
        }
        d.save_snippet("rg-sorted", "bash", "rg -n \"$1\" \"$2\" | sort -u | head -5", "", "").unwrap();
        d.save_snippet("rg-lit", "bash", "rg -n \"foo0\" /a/0 | sort -u | head -5", "", "").unwrap();
        assert_eq!(go(&d, "bash", "rg -n \"zzz\" /q/9 | sort -u | head -5").unwrap(), "hint: run snippet=rg-lit", "the same command up to digits, paths and strings");
    }

    #[test]
    fn save_hint_does_not_overwrite_a_snippet_with_that_name() {
        let d = db();
        d.save_snippet("rg", "bash", "echo something else entirely", "", "").unwrap();
        for i in 1..=2 {
            go(&d, "bash", &format!("rg -n \"foo{i}\" src/dir | sort -u | head -5"));
        }
        assert_eq!(go(&d, "bash", "rg -n \"foo9\" src/dir | sort -u | head -5").unwrap(), "hint: seen 3 times, save it: save_as=rg-2");
    }

    #[test]
    fn silent_cases() {
        let d = db();
        let code = "rg -n foo src/dir | sort -u | head -5";
        for _ in 0..4 {
            d.record_run("bash", code, None, 1, Some(0), true, 0);
        }
        let now = super::super::now();
        assert!(line(&d, "bash", code, true, false, false, now).is_some());
        assert_eq!(line(&d, "bash", code, false, false, false, now), None, "a failed run is not worth keeping");
        assert_eq!(line(&d, "bash", code, true, true, false, now), None, "a run by snippet=");
        assert_eq!(line(&d, "bash", code, true, false, true, now), None, "save_as is already given");
        for _ in 0..5 {
            d.record_run("bash", "ls", None, 1, Some(0), true, 0);
        }
        assert_eq!(line(&d, "bash", "ls", true, false, false, now), None, "too short to be worth a snippet");
    }

    #[test]
    fn runs_by_snippet_are_not_counted_as_repeats() {
        let d = db();
        let code = "rg -n foo src/dir | sort -u | head -5";
        d.save_snippet("keep", "bash", code, "", "").unwrap();
        for _ in 0..5 {
            d.record_run("bash", code, Some("keep"), 1, Some(0), true, 0);
        }
        d.record_run("bash", &format!("{code} # x"), None, 1, Some(0), true, 0);
        assert_eq!(line(&d, "bash", &format!("{code} # x"), true, false, false, super::super::now()).unwrap(), "hint: run snippet=keep");
    }

    #[test]
    fn the_env_switch() {
        assert!(enabled(None) && enabled(Some("on")) && enabled(Some("1")) && enabled(Some("")));
        assert!(!enabled(Some("off")) && !enabled(Some("0")) && !enabled(Some("False")) && !enabled(Some(" NO ")));
    }
}
