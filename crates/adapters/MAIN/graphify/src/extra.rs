//! Line and paren scanners for the formats that have no grammar crate (or none that links against our tree-sitter):
//! COBOL, Liquid, Robot Framework, Visual Studio solutions, WoW addon manifests, Clojure, Delphi forms and DM data
//! files. They fill the same `Parsed` the grammar-driven languages do, so everything after parsing is shared.

use crate::extract::{Lang, Member, Parsed, Ref, Sym, note_text};

fn clip(s: &str, n: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= n { one } else { one.chars().take(n - 1).collect::<String>() + "…" }
}

fn add(out: &mut Parsed, kind: &'static str, name: &str, line: u32, sig: &str, parent: Option<usize>) -> usize {
    out.syms.push(Sym { kind, name: name.to_string(), line, end: line, sig: clip(sig, 200), parent, doc: String::new() });
    out.syms.len() - 1
}

fn call(out: &mut Parsed, src: Option<usize>, name: &str, line: u32) {
    if !name.is_empty() {
        out.refs.push(Ref { src, name: name.to_string(), kind: "calls", line, method: false });
    }
}

/// close every open symbol at `line` (its last line is the line before the next sibling starts)
fn close(out: &mut Parsed, idx: Option<usize>, end: u32) {
    if let Some(i) = idx {
        out.syms[i].end = end.max(out.syms[i].line);
    }
}

pub fn scan(lang: Lang, src: &[u8], out: &mut Parsed) {
    let text = String::from_utf8_lossy(src);
    match lang {
        Lang::Cobol => cobol(&text, out),
        Lang::Liquid => liquid(&text, out),
        Lang::Robot => robot(&text, out),
        Lang::Sln => sln(&text, out),
        Lang::Toc => toc(&text, out),
        Lang::Clojure => clojure(&text, out),
        Lang::Dfm => dfm(&text, out),
        Lang::DmData => dm_data(&text, out),
        _ => {}
    }
}

/// COBOL: programs, sections and paragraphs (procedures), level-01 records with their fields, `PERFORM`, `GO TO`
/// and `CALL` as calls, `COPY` as an import. Names are lower-cased because COBOL ignores case.
fn cobol(text: &str, out: &mut Parsed) {
    const VERBS: [&str; 40] = ["ACCEPT", "ADD", "ALTER", "CALL", "CANCEL", "CLOSE", "COMPUTE", "CONTINUE", "DELETE", "DISPLAY", "DIVIDE", "ELSE", "END-IF", "EVALUATE", "EXIT", "GOBACK", "GO", "IF", "INITIALIZE", "INSPECT", "MERGE", "MOVE", "MULTIPLY", "OPEN", "PERFORM", "READ", "RELEASE", "RETURN", "REWRITE", "SEARCH", "SET", "SORT", "START", "STOP", "STRING", "SUBTRACT", "UNSTRING", "WRITE", "WHEN", "END-PERFORM"];
    // scope terminators look like paragraph names (`END-IF.`) but are not
    const SCOPE_END: [&str; 14] = ["END-IF", "END-PERFORM", "END-EVALUATE", "END-READ", "END-WRITE", "END-CALL", "END-ADD", "END-COMPUTE", "END-DELETE", "END-SEARCH", "END-STRING", "END-START", "END-REWRITE", "END-RETURN"];
    let mut proc_div = false;
    let mut data_div = false;
    let mut cur_proc: Option<usize> = None;
    let mut record: Option<usize> = None;
    let mut program: Option<usize> = None;
    let mut last = 1u32;
    for (i, raw) in text.lines().enumerate() {
        let ln = i as u32 + 1;
        last = ln;
        // fixed format: columns 1-6 sequence area, column 7 the indicator; a `*` or `/` there is a comment
        let line = if raw.len() > 7 && raw.as_bytes().get(6).is_some_and(|c| matches!(c, b'*' | b'/')) {
            note_text(out, &format!("*> {}", &raw[7..]), ln, cur_proc.or(program));
            continue;
        } else {
            raw
        };
        let t = line.trim();
        if t.starts_with("*>") {
            note_text(out, t, ln, cur_proc.or(program));
            continue;
        }
        let t = t.split("*>").next().unwrap_or("").trim();
        if t.is_empty() {
            continue;
        }
        let up = t.to_ascii_uppercase();
        let words: Vec<&str> = up.split_whitespace().collect();
        let low: Vec<String> = t.split_whitespace().map(|w| w.trim_end_matches('.').to_ascii_lowercase()).collect();
        if up.starts_with("PROGRAM-ID") || up.starts_with("CLASS-ID") || up.starts_with("INTERFACE-ID") {
            if let Some(n) = low.get(1).map(|n| n.trim_matches(['"', '\'']).to_string()).filter(|n| !n.is_empty()) {
                program = Some(add(out, "mod", &n, ln, t, None));
            }
            continue;
        }
        if up.starts_with("PROCEDURE DIVISION") {
            proc_div = true;
            data_div = false;
            continue;
        }
        if up.starts_with("DATA DIVISION") || up.starts_with("WORKING-STORAGE SECTION") || up.starts_with("FILE SECTION") || up.starts_with("LINKAGE SECTION") || up.starts_with("LOCAL-STORAGE SECTION") {
            data_div = true;
            continue;
        }
        if words.first() == Some(&"COPY") {
            if let Some(n) = t.split_whitespace().nth(1) {
                out.imports.push((n.trim_end_matches('.').trim_matches(['"', '\'']).to_string(), ln));
            }
            continue;
        }
        if up.ends_with(" DIVISION.") || up.ends_with(" DIVISION") {
            continue;
        }
        if proc_div {
            // `NAME SECTION.` and `NAME.` alone on a line start a section / paragraph
            let single = words.len() == 1 && words[0].ends_with('.') && !VERBS.contains(&words[0].trim_end_matches('.')) && !SCOPE_END.contains(&words[0].trim_end_matches('.'));
            let section = words.len() == 2 && words[1].trim_end_matches('.') == "SECTION";
            if single || section {
                close(out, cur_proc, ln.saturating_sub(1));
                cur_proc = Some(add(out, "fn", &low[0], ln, t, program));
                continue;
            }
            let owner = cur_proc.or(program);
            for (j, w) in words.iter().enumerate() {
                let next = low.get(j + 1).map(String::as_str).unwrap_or("");
                match *w {
                    "PERFORM" if !next.is_empty() && !matches!(next, "until" | "varying" | "with" | "test" | "forever") && !next.chars().next().is_some_and(|c| c.is_ascii_digit()) => call(out, owner, next, ln),
                    "THRU" | "THROUGH" => call(out, owner, next, ln),
                    "TO" if j > 0 && words[j - 1] == "GO" => call(out, owner, next, ln),
                    "CALL" => call(out, owner, next.trim_matches(['"', '\'']), ln),
                    _ => {}
                }
            }
        } else if data_div || words.first().is_some_and(|w| w.len() <= 2 && w.chars().all(|c| c.is_ascii_digit()) || matches!(*w, "FD" | "SD")) {
            let first = words.first().copied().unwrap_or("");
            if matches!(first, "FD" | "SD") {
                if let Some(n) = low.get(1) {
                    record = Some(add(out, "struct", n, ln, t, program));
                }
            } else if let Ok(level) = first.parse::<u32>() {
                let name = low.get(1).cloned().unwrap_or_default();
                if level == 1 || level == 77 {
                    if !name.is_empty() && name != "filler" {
                        record = Some(add(out, "struct", &name, ln, t, program));
                    }
                } else if level <= 49 && !name.is_empty() && name != "filler"
                    && let Some(r) = record
                {
                    let ty = up.split("PIC").nth(1).map(|p| format!("PIC {}", p.trim().trim_end_matches('.'))).unwrap_or_default();
                    out.members.push(Member { owner: r, kind: "field", name, ty, line: ln });
                }
            }
        }
    }
    close(out, cur_proc, last);
    close(out, program, last);
}

/// Liquid (Shopify themes): `render`, `include`, `section`, `layout` and `asset_url` point at other files, `assign`
/// and `capture` name variables, comments are searched for rationale.
fn liquid(text: &str, out: &mut Parsed) {
    let mut in_comment: Option<(u32, String)> = None;
    for (i, raw) in text.lines().enumerate() {
        let ln = i as u32 + 1;
        let mut rest = raw;
        while let Some(a) = rest.find("{%") {
            let after = &rest[a + 2..];
            let Some(b) = after.find("%}") else { break };
            let tag = after[..b].trim().trim_matches('-').trim();
            rest = &after[b + 2..];
            let mut w = tag.split_whitespace();
            let head = w.next().unwrap_or("");
            let arg = w.next().unwrap_or("").trim_matches(['\'', '"', ',']);
            match head {
                "comment" => in_comment = Some((ln, String::new())),
                "endcomment" => {
                    if let Some((l0, body)) = in_comment.take() {
                        note_text(out, &body, l0, None);
                    }
                }
                _ if in_comment.is_some() => {}
                "render" | "include" if !arg.is_empty() => out.imports.push((format!("snippets/{arg}"), ln)),
                "section" if !arg.is_empty() => out.imports.push((format!("sections/{arg}"), ln)),
                "layout" if !arg.is_empty() && arg != "none" => out.imports.push((format!("layouts/{arg}"), ln)),
                "assign" | "capture" if !arg.is_empty() && out.syms.len() < 400 && !out.syms.iter().any(|s| s.name == arg) => {
                    add(out, "const", arg, ln, tag, None);
                }
                "schema" | "javascript" | "stylesheet" if !out.syms.iter().any(|s| s.name == head) => {
                    add(out, "section", head, ln, tag, None);
                }
                _ => {}
            }
            // `{{ 'theme.js' | asset_url }}` inside the same tag or later in the line
            if tag.contains("asset_url") && let Some(q) = tag.split(['\'', '"']).nth(1) {
                out.imports.push((format!("assets/{q}"), ln));
            }
        }
        if let Some((_, body)) = in_comment.as_mut() {
            body.push_str(raw);
            body.push('\n');
        }
        let mut out_rest = raw;
        while let Some(a) = out_rest.find("{{") {
            let after = &out_rest[a + 2..];
            let Some(b) = after.find("}}") else { break };
            let expr = &after[..b];
            out_rest = &after[b + 2..];
            if expr.contains("asset_url") && let Some(q) = expr.split(['\'', '"']).nth(1) {
                out.imports.push((format!("assets/{q}"), ln));
            }
        }
    }
}

/// Robot Framework: `*** Settings ***` imports, `*** Variables ***`, test cases and keywords as functions, every
/// keyword used in a body as a call. Keyword names compare without case and with `_` read as a space.
fn robot(text: &str, out: &mut Parsed) {
    let norm = |s: &str| -> String { s.trim().replace('_', " ").split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase() };
    let cells = |s: &str| -> Vec<String> { s.trim().split("  ").flat_map(|c| c.split('\t')).map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect() };
    let mut section = String::new();
    let mut cur: Option<usize> = None;
    let mut last = 1u32;
    const CONTROL: [&str; 12] = ["FOR", "END", "IF", "ELSE", "ELSE IF", "TRY", "EXCEPT", "FINALLY", "WHILE", "RETURN", "BREAK", "CONTINUE"];
    for (i, raw) in text.lines().enumerate() {
        let ln = i as u32 + 1;
        last = ln;
        let t = raw.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with('#') {
            note_text(out, t, ln, cur);
            continue;
        }
        if t.starts_with("***") {
            close(out, cur, ln.saturating_sub(1));
            cur = None;
            section = t.trim_matches('*').trim().to_lowercase();
            continue;
        }
        let indented = raw.starts_with(' ') || raw.starts_with('\t') || raw.starts_with("...");
        let c = cells(t);
        if c.is_empty() {
            continue;
        }
        match section.as_str() {
            "settings" | "setting" => match c[0].to_lowercase().as_str() {
                "resource" | "variables" if c.len() > 1 => out.imports.push((c[1].clone(), ln)),
                "library" if c.len() > 1 => out.imports.push((c[1].clone(), ln)),
                "suite setup" | "suite teardown" | "test setup" | "test teardown" | "test template" | "task setup" | "task teardown" if c.len() > 1 => call(out, None, &norm(&c[1]), ln),
                _ => {}
            },
            "variables" | "variable" => {
                if !indented && (c[0].starts_with("${") || c[0].starts_with("@{") || c[0].starts_with("&{")) {
                    let n = c[0].trim_end_matches('=').trim().to_string();
                    add(out, "const", &n, ln, t, None);
                }
            }
            "test cases" | "test case" | "tasks" | "task" | "keywords" | "keyword" => {
                if !indented {
                    close(out, cur, ln.saturating_sub(1));
                    let name = if section.starts_with("keyword") { norm(&c[0]) } else { c[0].clone() };
                    cur = Some(add(out, "fn", &name, ln, t, None));
                    continue;
                }
                let mut k = 0;
                // `[Setup]  Kw`, `${x} =  Kw  args`, `...` continuation lines hold arguments only
                if c[0].starts_with("...") {
                    continue;
                }
                if c[0].starts_with('[') {
                    if matches!(c[0].to_lowercase().as_str(), "[setup]" | "[teardown]" | "[template]") {
                        k = 1;
                    } else {
                        continue;
                    }
                }
                while c.get(k).is_some_and(|x| x.starts_with("${") || x.starts_with("@{") || x.starts_with("&{") || x == "=") {
                    k += 1;
                }
                let Some(kw) = c.get(k) else { continue };
                if CONTROL.contains(&kw.as_str()) || kw.starts_with("${") {
                    continue;
                }
                let mut name = norm(kw);
                for bdd in ["given ", "when ", "then ", "and ", "but "] {
                    if let Some(r) = name.strip_prefix(bdd) {
                        name = r.to_string();
                        break;
                    }
                }
                // `BuiltIn.Log`: the library prefix is not part of the keyword
                if let Some((_, k2)) = name.rsplit_once('.') {
                    name = k2.trim().to_string();
                }
                call(out, cur, &name, ln);
            }
            _ => {}
        }
    }
    close(out, cur, last);
}

/// Visual Studio solution: one `project` per `Project(...)` line, the project file as an import, and
/// `ProjectDependencies` as references between projects.
fn sln(text: &str, out: &mut Parsed) {
    let mut guid_name: Vec<(String, String, usize)> = Vec::new(); // (guid, name, sym)
    let mut deps: Vec<(String, String, u32)> = Vec::new(); // (project guid, dependency guid, line)
    let mut cur_guid = String::new();
    for (i, raw) in text.lines().enumerate() {
        let ln = i as u32 + 1;
        let t = raw.trim();
        if t.starts_with("Project(") {
            let parts: Vec<&str> = t.split('"').collect();
            // Project("{type}") = "Name", "path", "{guid}"
            if parts.len() >= 8 {
                let (name, path, guid) = (parts[3], parts[5].replace('\\', "/"), parts[7].to_ascii_lowercase());
                let idx = add(out, "project", name, ln, t, None);
                if !path.is_empty() && !path.ends_with('/') && path.contains('.') {
                    out.imports.push((path, ln));
                }
                cur_guid = guid.clone();
                guid_name.push((guid, name.to_string(), idx));
            }
        } else if t == "EndProject" {
            cur_guid.clear();
        } else if !cur_guid.is_empty() && t.starts_with('{') && let Some((a, _)) = t.split_once('=') {
            deps.push((cur_guid.clone(), a.trim().to_ascii_lowercase(), ln));
        }
    }
    for (from, to, ln) in deps {
        let (Some(a), Some(b)) = (guid_name.iter().find(|g| g.0 == from), guid_name.iter().find(|g| g.0 == to)) else { continue };
        out.refs.push(Ref { src: Some(a.2), name: b.1.clone(), kind: "references", line: ln, method: false });
    }
}

/// World of Warcraft addon manifest: `## Key: value` headers (dependencies and saved variables are read), every
/// other non-comment line is a file the addon loads.
fn toc(text: &str, out: &mut Parsed) {
    let mut addon: Option<usize> = None;
    for (i, raw) in text.lines().enumerate() {
        let ln = i as u32 + 1;
        let t = raw.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(h) = t.strip_prefix("##") {
            let Some((k, v)) = h.split_once(':') else { continue };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "title" => {
                    let clean = v.split("|r").next().unwrap_or(v);
                    let clean: String = clean.split('|').map(|p| p.get(9.min(p.len())..).filter(|_| p.starts_with('c')).unwrap_or(p)).collect::<Vec<_>>().join("");
                    addon = Some(add(out, "mod", clean.trim(), ln, t, None));
                }
                "dependencies" | "requireddeps" | "optionaldeps" | "optionaldependencies" | "embeds" => {
                    for d in v.split([',', ' ']).filter(|d| !d.is_empty()) {
                        out.imports.push((d.to_string(), ln));
                    }
                }
                "savedvariables" | "savedvariablespercharacter" => {
                    for d in v.split([',', ' ']).filter(|d| !d.is_empty()) {
                        add(out, "const", d, ln, t, addon);
                    }
                }
                _ => {}
            }
            continue;
        }
        if t.starts_with('#') {
            note_text(out, t, ln, addon);
            continue;
        }
        let f = t.split_whitespace().next().unwrap_or("").replace('\\', "/");
        if !f.is_empty() && !f.starts_with('[') {
            out.imports.push((f, ln));
        }
    }
}

/// Clojure: forms are read by paren depth (strings, comments and character literals skipped). `ns` is a module whose
/// `:require` / `:use` / `:import` become imports; `def*` forms are symbols; every list head inside is a call.
fn clojure(text: &str, out: &mut Parsed) {
    const SPECIAL: [&str; 40] = [
        "def", "if", "do", "let", "quote", "var", "fn", "fn*", "loop", "recur", "throw", "try", "catch", "finally", "monitor-enter", "monitor-exit", "new", "set!", "let*", "when", "when-not", "when-let", "if-let", "if-not", "cond", "condp", "case", "and", "or", "not", "->", "->>", "doto", "for", "doseq", "dotimes", "binding", "letfn", "declare", "comment",
    ];
    let b = text.as_bytes();
    // line of each byte offset
    let mut line_at = vec![1u32; b.len() + 1];
    let mut l = 1u32;
    for (i, &c) in b.iter().enumerate() {
        line_at[i] = l;
        if c == b'\n' {
            l += 1;
        }
    }
    line_at[b.len()] = l;
    // pass 1: find every list: (start, end, depth)
    let mut stack: Vec<usize> = Vec::new();
    let mut lists: Vec<(usize, usize, usize)> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b';' => {
                let e = text[i..].find('\n').map(|x| i + x).unwrap_or(b.len());
                note_text(out, &text[i..e], line_at[i], None);
                i = e;
                continue;
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'\\' => i += 1,
            b'(' | b'[' | b'{' => stack.push(i),
            b')' | b']' | b'}' => {
                if let Some(s) = stack.pop() {
                    if b[s] == b'(' {
                        lists.push((s, i, stack.len()));
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    lists.sort();
    let head_of = |s: usize, e: usize| -> (String, usize) {
        let mut j = s + 1;
        while j < e && (b[j].is_ascii_whitespace() || b[j] == b',') {
            j += 1;
        }
        let k0 = j;
        while j < e && !b[j].is_ascii_whitespace() && !matches!(b[j], b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"' | b',') {
            j += 1;
        }
        (text[k0..j].to_string(), j)
    };
    let word_after = |from: usize, e: usize| -> String {
        let mut j = from;
        while j < e && (b[j].is_ascii_whitespace() || b[j] == b',') {
            j += 1;
        }
        // metadata `^:private` and `^{...}` before the name
        while j < e && b[j] == b'^' {
            while j < e && !b[j].is_ascii_whitespace() {
                j += 1;
            }
            while j < e && b[j].is_ascii_whitespace() {
                j += 1;
            }
        }
        let k0 = j;
        while j < e && !b[j].is_ascii_whitespace() && !matches!(b[j], b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"') {
            j += 1;
        }
        text[k0..j].to_string()
    };
    // owner of a position: the innermost def symbol whose range contains it
    let mut spans: Vec<(usize, usize, usize)> = Vec::new(); // (start byte, end byte, sym)
    for &(s, e, depth) in &lists {
        let (head, after) = head_of(s, e);
        let (l0, l1) = (line_at[s], line_at[e]);
        let kind: Option<&'static str> = match head.as_str() {
            "ns" if depth == 0 => Some("mod"),
            "defn" | "defn-" | "defmacro" | "defmulti" | "defmethod" | "def" | "defonce" | "defn-memo" if depth == 0 => Some(if head == "defmacro" { "macro" } else if head == "def" || head == "defonce" { "const" } else { "fn" }),
            "defprotocol" | "definterface" if depth == 0 => Some("trait"),
            "defrecord" | "deftype" | "defstruct" if depth == 0 => Some("struct"),
            _ => None,
        };
        let Some(kind) = kind else { continue };
        let mut name = word_after(after, e);
        if head == "defmethod" {
            // `(defmethod area :circle [s] ...)`: named by the multimethod and the dispatch value
            let first = name.clone();
            let rest_start = text[after..e].find(&first).map(|x| after + x + first.len()).unwrap_or(after);
            let dv = word_after(rest_start, e);
            name = format!("{first} {dv}").trim().to_string();
        }
        if name.is_empty() {
            continue;
        }
        let idx = out.syms.len();
        let sig = text[s..e.min(s + 160)].lines().next().unwrap_or("").to_string();
        out.syms.push(Sym { kind, name: name.clone(), line: l0, end: l1, sig: clip(&sig, 200), parent: None, doc: String::new() });
        spans.push((s, e, idx));
        if head == "ns" {
            // (:require [a.b :as c] [d.e]) (:use x) (:import (java.util Date))
            for &(s2, e2, _) in lists.iter().filter(|x| x.0 > s && x.1 < e) {
                let (h2, a2) = head_of(s2, e2);
                if !h2.starts_with(':') {
                    continue;
                }
                if matches!(h2.as_str(), ":require" | ":use" | ":require-macros" | ":import") {
                    let body = &text[a2..e2];
                    for item in body.split(|c: char| c.is_whitespace()).map(|w| w.trim_matches(['[', ']', '(', ')', '\'', ','])).filter(|w| !w.is_empty() && !w.starts_with(':') && w.contains('.')) {
                        out.imports.push((item.to_string(), line_at[s2]));
                    }
                }
            }
            // vectors are not in `lists` (only parens are): `[a.b :as c]` inside `(:require ...)` is covered by the text scan above
            if let Some(req) = text[s..e].find(":require") {
                let seg_start = s + req;
                let seg = &text[seg_start..e];
                for item in seg.split('[').skip(1).filter_map(|v| v.split_whitespace().next()).map(|w| w.trim_matches(['\'', ',', ']'])).filter(|w| !w.is_empty() && !w.starts_with(':')) {
                    if !out.imports.iter().any(|x| x.0 == item) {
                        out.imports.push((item.to_string(), line_at[seg_start]));
                    }
                }
            }
        }
        // protocol and interface method signatures: `(speak [this])`
        if kind == "trait" {
            for &(s2, e2, d2) in lists.iter().filter(|x| x.0 > s && x.1 < e && x.2 == depth + 1) {
                let (m, _) = head_of(s2, e2);
                if !m.is_empty() && !m.starts_with(':') {
                    out.syms.push(Sym { kind: "method", name: m, line: line_at[s2], end: line_at[e2], sig: clip(&text[s2..e2], 200), parent: Some(idx), doc: String::new() });
                    let _ = d2;
                }
            }
        }
        // `(defrecord R [a b] Proto (m [this] ...))`: the symbols after the field vector that are not lists implement protocols
        if kind == "struct" && matches!(head.as_str(), "defrecord" | "deftype") {
            let tail_start = text[after..e].find(']').map(|x| after + x + 1).unwrap_or(after);
            let mut j = tail_start;
            let mut depth_in = 0;
            while j < e {
                match b[j] {
                    b'(' | b'[' | b'{' => depth_in += 1,
                    b')' | b']' | b'}' => depth_in -= 1,
                    c if depth_in == 0 && (c.is_ascii_alphabetic() || c == b'.') => {
                        let w = word_after(j, e);
                        if !w.is_empty() && !w.starts_with(':') {
                            out.refs.push(Ref { src: Some(idx), name: w.rsplit('/').next().unwrap_or("").rsplit('.').next().unwrap_or("").to_string(), kind: "implements", line: line_at[j], method: false });
                        }
                        j += w.len().max(1);
                        continue;
                    }
                    _ => {}
                }
                j += 1;
            }
        }
    }
    // calls: every list head that is not special syntax, owned by the innermost def around it
    for &(s, e, depth) in &lists {
        let (head, _) = head_of(s, e);
        if head.is_empty() || head.starts_with(':') || head.starts_with('.') && head.len() == 1 || head.starts_with(char::is_numeric) || SPECIAL.contains(&head.as_str()) {
            continue;
        }
        if head.starts_with("def") && depth == 0 || head == "ns" || head == "require" || head == "import" || head == "use" || head == "in-ns" {
            continue;
        }
        let owner = spans.iter().filter(|sp| sp.0 <= s && e <= sp.1 && (sp.0 != s)).min_by_key(|sp| sp.1 - sp.0).map(|sp| sp.2);
        // `(.method obj)` and `(Class/static x)` and `(alias/f x)`: the last segment names the function
        let name = head.trim_start_matches('.').rsplit('/').next().unwrap_or("").to_string();
        let method = head.starts_with('.');
        if owner.is_none() && depth == 0 {
            continue;
        }
        if !name.is_empty() && name != "/" {
            out.refs.push(Ref { src: owner, name, kind: "calls", line: line_at[s], method });
        }
    }
}

/// Delphi / Lazarus forms: `object Name: TType` nests like XAML; each `OnXxx = Handler` calls the handler.
fn dfm(text: &str, out: &mut Parsed) {
    let mut stack: Vec<usize> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let ln = i as u32 + 1;
        let t = raw.trim();
        let low = t.to_ascii_lowercase();
        let head = low.split_whitespace().next().unwrap_or("");
        if matches!(head, "object" | "inherited" | "inline") {
            let rest = t[head.len()..].trim();
            let (name, ty) = rest.split_once(':').map(|(a, b)| (a.trim(), b.trim())).unwrap_or((rest, ""));
            let ty = ty.split_whitespace().next().unwrap_or("");
            if stack.is_empty() && !ty.is_empty() {
                // the form itself is a class named after its type; its base is the VCL class
                let me = add(out, "class", ty, ln, t, None);
                out.refs.push(Ref { src: Some(me), name: ty.trim_start_matches('T').to_string(), kind: "references", line: ln, method: false });
                out.refs.pop();
                stack.push(me);
            } else {
                let parent = stack.first().copied();
                let me = add(out, "section", name, ln, t, parent);
                if !ty.is_empty() {
                    out.types.push(crate::extract::TypeUse { src: Some(me), name: ty.to_string(), role: "type", line: ln, builtin: false });
                }
                stack.push(me);
            }
        } else if head == "end" {
            if let Some(i0) = stack.pop() {
                out.syms[i0].end = ln;
            }
        } else if let Some((k, v)) = t.split_once('=') {
            let (k, v) = (k.trim(), v.trim());
            if k.len() > 2 && k.starts_with("On") && !v.is_empty() && v.chars().all(|c| c.is_alphanumeric() || c == '_') {
                call(out, stack.first().copied(), v, ln);
            }
        }
    }
    let n = text.lines().count() as u32;
    for i0 in stack {
        out.syms[i0].end = n;
    }
}

/// DM data files. `.dmm` maps name the type paths each tile is built from; `.dmf` interface files hold windows
/// and the verbs their elements run; `.dmi` icon states are named in the text header.
fn dm_data(text: &str, out: &mut Parsed) {
    let mut win: Option<usize> = None;
    for (i, raw) in text.lines().enumerate() {
        let ln = i as u32 + 1;
        let t = raw.trim();
        if t.starts_with("\"") && t.contains("= (") {
            // "aaa" = (/turf/floor,/obj/item{name = "x"},/area/y)
            let body = t.split("= (").nth(1).unwrap_or("");
            let mut depth = 0;
            let mut cur = String::new();
            let mut parts = Vec::new();
            for ch in body.chars() {
                match ch {
                    '{' => {
                        depth += 1;
                        continue;
                    }
                    '}' => {
                        depth -= 1;
                        continue;
                    }
                    ',' | ')' if depth == 0 => {
                        parts.push(std::mem::take(&mut cur));
                        if ch == ')' {
                            break;
                        }
                        continue;
                    }
                    _ => {}
                }
                if depth == 0 {
                    cur.push(ch);
                }
            }
            for p in parts {
                let last = p.trim().rsplit('/').next().unwrap_or("").to_string();
                if !last.is_empty() && !out.refs.iter().any(|r| r.name == last && r.line == ln) {
                    out.refs.push(Ref { src: None, name: last, kind: "references", line: ln, method: false });
                }
            }
        } else if let Some(r) = t.strip_prefix("window ").or_else(|| t.strip_prefix("macro ")).or_else(|| t.strip_prefix("menu ")) {
            let name = r.trim().trim_matches('"');
            win = Some(add(out, "section", name, ln, t, None));
        } else if t.starts_with("elem ") {
            let name = t[5..].trim().trim_matches('"');
            add(out, "section", name, ln, t, win);
        } else if let Some((k, v)) = t.split_once('=') {
            let (k, v) = (k.trim(), v.trim().trim_matches('"'));
            if matches!(k, "command" | "on-click" | "on-change" | "on-show" | "on-close") && let Some(verb) = v.split_whitespace().next() {
                call(out, win, verb, ln);
            } else if k == "state" && !v.is_empty() {
                add(out, "const", v, ln, t, None);
            }
        }
    }
}

/// Dockerfile (grammar tree already parsed): stages are types named by their alias (or image), `FROM stage`
/// extends it, `COPY --from=stage` references it, `ARG` / `ENV` are constants, local `COPY` / `ADD` sources and
/// scripts run by `RUN` are imports.
pub fn dockerfile(root: tree_sitter::Node, src: &[u8], out: &mut Parsed) {
    let text = |n: tree_sitter::Node| std::str::from_utf8(&src[n.start_byte()..n.end_byte()]).unwrap_or("").to_string();
    let mut stage: Option<usize> = None;
    let mut c = root.walk();
    let kids: Vec<tree_sitter::Node> = root.children(&mut c).collect();
    for n in kids {
        let ln = n.start_position().row as u32 + 1;
        match n.kind() {
            "comment" => note_text(out, &text(n), ln, stage),
            "from_instruction" => {
                let mut cc = n.walk();
                let image = n.named_children(&mut cc).find(|x| x.kind() == "image_spec").map(&text).unwrap_or_default();
                let image = image.split(['@']).next().unwrap_or("").to_string();
                let alias = n.child_by_field_name("as").map(&text);
                let base = image.split(':').next().unwrap_or("").to_string();
                close(out, stage, ln.saturating_sub(1));
                let name = alias.clone().unwrap_or_else(|| format!("stage{}", out.syms.iter().filter(|s| s.kind == "type").count()));
                let me = add(out, "type", &name, ln, &text(n), None);
                if !base.is_empty() && !base.starts_with('$') {
                    out.refs.push(Ref { src: Some(me), name: base, kind: "extends", line: ln, method: false });
                }
                stage = Some(me);
            }
            "arg_instruction" | "env_instruction" => {
                let mut cc = n.walk();
                let names: Vec<String> = n.named_children(&mut cc).filter(|x| matches!(x.kind(), "arg_pair" | "env_pair")).filter_map(|p| p.child_by_field_name("name")).map(&text).collect();
                for nm in names {
                    add(out, "const", &nm, ln, &text(n), stage);
                }
            }
            "copy_instruction" | "add_instruction" => {
                let mut cc = n.walk();
                let parts: Vec<tree_sitter::Node> = n.named_children(&mut cc).collect();
                let from = parts.iter().find(|x| x.kind() == "param").map(|p| text(*p)).and_then(|p| p.strip_prefix("--from=").map(str::to_string));
                if let Some(f) = from {
                    out.refs.push(Ref { src: stage, name: f, kind: "references", line: ln, method: false });
                } else {
                    let paths: Vec<String> = parts.iter().filter(|x| x.kind() == "path").map(|p| text(*p)).collect();
                    for p in paths.iter().take(paths.len().saturating_sub(1)) {
                        if !p.starts_with("http") && !p.contains('$') && p != "." && !p.contains('*') {
                            out.imports.push((p.trim_start_matches("./").to_string(), ln));
                        }
                    }
                }
            }
            "run_instruction" => {
                // `RUN ./scripts/build.sh` or `RUN sh scripts/setup.sh`
                let body = text(n);
                for w in body.split_whitespace().skip(1) {
                    if (w.ends_with(".sh") || w.ends_with(".py")) && !w.contains('$') && !w.starts_with('-') && !w.starts_with("http") {
                        out.imports.push((w.trim_start_matches("./").to_string(), ln));
                    }
                }
            }
            "healthcheck_instruction" | "cmd_instruction" | "entrypoint_instruction" | "expose_instruction" | "workdir_instruction" | "user_instruction" | "volume_instruction" | "label_instruction" | "shell_instruction" | "stopsignal_instruction" | "onbuild_instruction" | "maintainer_instruction" => {}
            _ => {}
        }
    }
    let n = out.lines;
    close(out, stage, n);
}
