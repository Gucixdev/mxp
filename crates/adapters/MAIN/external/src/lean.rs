//! Token savers: `lean` shrinks tool output or a file without losing the facts, `terse` strips filler from prose.
//! Both are plain rules, no model. Sizes are bytes; a token is counted as 4 bytes, a rough figure.

use std::io::Write;
use std::path::PathBuf;

use serde_json::Value;

pub fn tokens(n: usize) -> usize {
    n.div_ceil(4)
}

fn strip_ansi(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' && it.peek() == Some(&'[') {
            for d in it.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if c != '\r' {
            o.push(c);
        }
    }
    o
}

/// Drops nulls, empty strings, empty arrays and objects.
fn prune(v: Value) -> Option<Value> {
    match v {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::Array(a) => {
            let a: Vec<Value> = a.into_iter().filter_map(prune).collect();
            (!a.is_empty()).then_some(Value::Array(a))
        }
        Value::Object(o) => {
            let o: serde_json::Map<String, Value> = o.into_iter().filter_map(|(k, v)| prune(v).map(|v| (k, v))).collect();
            (!o.is_empty()).then_some(Value::Object(o))
        }
        v => Some(v),
    }
}

/// Consecutive lines that are the same, or differ only in digits, become the first one with a count.
fn fold_lines(s: &str) -> String {
    let key = |l: &str| l.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect::<String>();
    let mut out: Vec<String> = Vec::new();
    let mut group: Option<(String, String, usize, bool)> = None; // key, first line, count, all identical
    let mut blank = 0;
    let flush = |g: &mut Option<(String, String, usize, bool)>, out: &mut Vec<String>| {
        if let Some((_, first, n, same)) = g.take() {
            out.push(if n > 1 { format!("{first}  (x{n}{})", if same { "" } else { ", digits differ" }) } else { first });
        }
    };
    for l in s.lines() {
        let l = l.trim_end();
        if l.is_empty() {
            flush(&mut group, &mut out);
            blank += 1;
            if blank == 1 {
                out.push(String::new());
            }
            continue;
        }
        blank = 0;
        let k = key(l);
        match &mut group {
            Some((gk, first, n, same)) if *gk == k => {
                *same &= first == l;
                *n += 1;
            }
            _ => {
                flush(&mut group, &mut out);
                group = Some((k, l.to_string(), 1, true));
            }
        }
    }
    flush(&mut group, &mut out);
    out.join("\n").trim_matches('\n').to_string()
}

pub struct Lean {
    pub text: String,
    pub before: usize,
    pub after: usize,
    pub spilled: Option<PathBuf>,
}

/// `mode`: auto (json when it parses, else text), json, text. `max` is the size of what comes back.
pub fn lean(input: &str, mode: &str, max: usize, spill_dir: &std::path::Path) -> Lean {
    let before = input.len();
    let clean = strip_ansi(input);
    let mut out = match (mode, serde_json::from_str::<Value>(clean.trim())) {
        ("json" | "auto", Ok(v)) => serde_json::to_string(&prune(v).unwrap_or(Value::Null)).unwrap_or(clean.clone()),
        _ => fold_lines(&clean),
    };
    let full = out.clone();
    let mut spilled = None;
    if out.len() > max {
        let head = max * 6 / 10;
        let tail = max - head;
        let cut = |i: usize, up: bool| {
            let mut i = i.min(full.len());
            while !full.is_char_boundary(i) {
                if up { i += 1 } else { i -= 1 }
            }
            i
        };
        let (h, t) = (cut(head, false), cut(full.len() - tail, true));
        let id = format!("{:x}", full.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)));
        let p = spill_dir.join(format!("{id}.txt"));
        if std::fs::create_dir_all(spill_dir).is_ok() && std::fs::File::create(&p).and_then(|mut f| f.write_all(full.as_bytes())).is_ok() {
            spilled = Some(p);
        }
        out = format!("{}\n... {} bytes cut{} ...\n{}", &full[..h], t - h, spilled.as_ref().map(|p| format!(", all of it in {}", p.display())).unwrap_or_default(), &full[t..]);
    }
    let after = out.len();
    Lean { text: out, before, after, spilled }
}

/// Sentences that carry nothing, English and Polish: dropped when they are only this word, or start like this.
const ALONE: &[&str] = &["sure", "certainly", "of course", "absolutely", "great", "oczywiście", "jasne", "pewnie", "dobrze"];
const STARTS: &[&str] = &[
    "great question", "good question", "happy to help", "i'd be happy to", "i hope this helps", "hope that helps", "let me know if", "feel free to",
    "świetne pytanie", "dobre pytanie", "mam nadzieję", "daj znać", "śmiało pytaj",
];
const PHRASES: &[(&str, &str)] = &[
    ("in order to ", "to "),
    ("due to the fact that ", "because "),
    ("it is important to note that ", ""),
    ("it's important to note that ", ""),
    ("please note that ", ""),
    ("note that ", ""),
    ("as a matter of fact, ", ""),
    ("at this point in time", "now"),
    ("a number of ", "several "),
    ("w celu ", "by "),
    ("warto zauważyć, że ", ""),
    ("należy pamiętać, że ", ""),
];
const WORDS: &[&str] = &["basically, ", "basically ", "simply ", "just ", "really ", "very ", "actually ", "essentially ", "quite ", "w zasadzie ", "po prostu ", "naprawdę ", "bardzo "];

fn sentences(l: &str) -> Vec<&str> {
    let mut v = Vec::new();
    let mut start = 0;
    let b = l.as_bytes();
    for i in 0..b.len() {
        if matches!(b[i], b'.' | b'!' | b'?') && b.get(i + 1) == Some(&b' ') {
            v.push(&l[start..=i]);
            start = i + 2;
        }
    }
    if start < l.len() {
        v.push(&l[start..]);
    }
    v
}

pub fn terse(input: &str) -> (String, usize) {
    let mut out = Vec::new();
    for line in input.lines() {
        let kept: Vec<&str> = sentences(line.trim_end())
            .into_iter()
            .filter(|x| {
                let low = x.trim().to_lowercase();
                let bare = low.trim_end_matches(['.', '!', '?', ',']);
                !(ALONE.contains(&bare) || STARTS.iter().any(|o| low.starts_with(o)))
            })
            .collect();
        if kept.is_empty() && !line.trim().is_empty() {
            continue;
        }
        let mut s = kept.join(" ");
        for (a, b) in PHRASES {
            s = replace_ci(&s, a, b);
        }
        for w in WORDS {
            s = replace_ci(&s, w, "");
        }
        out.push(s);
    }
    let mut res = String::new();
    let mut blank = 0;
    for l in out {
        if l.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        res += &l;
        res.push('\n');
    }
    let res = res.trim().to_string();
    let saved = input.len().saturating_sub(res.len());
    (res, saved)
}

/// Case-insensitive replace on whole-word starts (the needle is lower case ASCII or Polish letters).
fn replace_ci(s: &str, from: &str, to: &str) -> String {
    let low = s.to_lowercase();
    if low.len() != s.len() {
        return s.to_string();
    }
    let mut o = String::new();
    let mut i = 0;
    let mut up = false;
    let push = |o: &mut String, t: &str, up: &mut bool| {
        if *up && !t.is_empty() {
            let mut c = t.chars();
            o.extend(c.next().map(|f| f.to_uppercase().collect::<String>()));
            o.push_str(c.as_str());
            *up = false;
        } else {
            o.push_str(t);
        }
    };
    while let Some(p) = low[i..].find(from) {
        let at = i + p;
        let boundary = at == 0 || !low[..at].chars().next_back().is_some_and(char::is_alphanumeric);
        push(&mut o, &s[i..at], &mut up);
        if boundary {
            up |= s[at..].chars().next().is_some_and(char::is_uppercase);
            push(&mut o, to, &mut up);
        } else {
            push(&mut o, &s[at..at + from.len()], &mut up);
        }
        i = at + from.len();
    }
    push(&mut o, &s[i..], &mut up);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_repeats_and_prunes_json() {
        let d = std::env::temp_dir().join("mxp-external-test");
        let log = "\x1b[31mwarn\x1b[0m: retry 1\nwarn: retry 2\nwarn: retry 3\n\n\n\ndone\n";
        let r = lean(log, "auto", 1000, &d);
        assert_eq!(r.text, "warn: retry 1  (x3, digits differ)\n\ndone");
        let j = lean(r#"{"a":1,"b":null,"c":"","d":[],"e":{"f":null,"g":2}}"#, "auto", 1000, &d);
        assert_eq!(j.text, r#"{"a":1,"e":{"g":2}}"#);
    }

    #[test]
    fn cuts_the_middle_and_spills_the_whole() {
        let d = std::env::temp_dir().join("mxp-external-test");
        let big: String = (0..400).map(|i| format!("{}{} data\n", (b'a' + (i % 26) as u8) as char, (b'a' + (i / 26 % 26) as u8) as char)).collect();
        let r = lean(&big, "text", 300, &d);
        assert!(r.text.len() < 450 && r.spilled.as_ref().is_some_and(|p| p.exists()), "{}", r.text);
        assert!(std::fs::read_to_string(r.spilled.unwrap()).unwrap().contains("aa data"));
    }

    #[test]
    fn terse_drops_filler_keeps_content() {
        let (t, saved) = terse("Sure! Here is the fix. Basically it works.\nIn order to build, just run make. It is important to note that it is really fast.\nLet me know if you need anything.");
        assert_eq!(t, "Here is the fix. It works.\nTo build, run make. It is fast.", "{t}");
        assert!(saved > 40);
    }
}
