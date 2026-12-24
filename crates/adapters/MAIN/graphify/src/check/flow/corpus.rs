//! The labelled corpus: `src/check/corpus/<lang>/cweNNN_<case>_{bad,good}.<ext>`, a flawed file and its fixed twin
//! per case. The first line says which rule has to fire (`// expect: int-overflow`) or `none`. A finding counts
//! only at confidence likely or certain, because that is what the default view shows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::check::{build_in, scan_text};
use crate::extract::Lang;

pub struct Row {
    pub file: String,
    pub expect: Vec<String>,
    /// rule ids that fired at likely or certain
    pub fired: Vec<String>,
    /// rule ids that fired at maybe
    pub maybe: Vec<String>,
}

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/check/corpus")
}

pub fn run_corpus() -> Vec<Row> {
    let rs = build_in(Path::new("/nonexistent/project"), false);
    let mut rows = Vec::new();
    let mut langs: Vec<_> = std::fs::read_dir(dir()).unwrap().flatten().collect();
    langs.sort_by_key(|e| e.file_name());
    for l in langs {
        let lname = l.file_name().to_string_lossy().to_string();
        let Some(lang) = Lang::from_name(&lname) else { continue };
        let mut files: Vec<_> = std::fs::read_dir(l.path()).unwrap().flatten().collect();
        files.sort_by_key(|e| e.file_name());
        for f in files {
            let name = f.file_name().to_string_lossy().to_string();
            let text = std::fs::read_to_string(f.path()).unwrap();
            let first = text.lines().next().unwrap_or("");
            let expect: Vec<String> = first.split("expect:").nth(1).unwrap_or("none").split(',').map(|x| x.trim().to_string()).filter(|x| x != "none" && !x.is_empty()).collect();
            let (hits, _) = scan_text(&rs, lang, &format!("corpus/{lname}/{name}"), &text);
            let mut fired = Vec::new();
            let mut maybe = Vec::new();
            for (r, raw) in hits {
                if rs.metas[r].origin != "flow" {
                    continue;
                }
                let id = rs.metas[r].id.clone();
                if raw.conf >= 2 { fired.push(id) } else { maybe.push(id) }
            }
            rows.push(Row { file: format!("{lname}/{name}"), expect, fired, maybe });
        }
    }
    rows
}

fn cwe_of(file: &str) -> String {
    let base = file.rsplit('/').next().unwrap_or(file);
    base.split('_').next().unwrap_or("").to_string()
}

pub fn table(rows: &[Row]) -> String {
    let mut by: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new();
    for r in rows {
        let e = by.entry(cwe_of(&r.file)).or_default();
        if r.expect.is_empty() {
            e.2 += 1;
            if !r.fired.is_empty() {
                e.3 += 1;
            }
        } else {
            e.0 += 1;
            if r.expect.iter().any(|x| r.fired.contains(x)) {
                e.1 += 1;
            }
        }
    }
    let mut s = String::from("cwe\tbad\tfound\tgood\tfalse positives\n");
    for (k, v) in &by {
        s += &format!("{k}\t{}\t{}\t{}\t{}\n", v.0, v.1, v.2, v.3);
    }
    let bad: usize = by.values().map(|v| v.0).sum();
    let found: usize = by.values().map(|v| v.1).sum();
    let good: usize = by.values().map(|v| v.2).sum();
    let fp: usize = by.values().map(|v| v.3).sum();
    s += &format!("total\t{bad}\t{found}\t{good}\t{fp}\n");
    s
}

#[test]
fn corpus_recall_and_false_positives() {
    let rows = run_corpus();
    println!("{}", table(&rows));
    // CORPUS_TSV=path: one line per file for comparing with other tools
    if let Ok(p) = std::env::var("CORPUS_TSV") {
        let t: String = rows.iter().map(|r| format!("{}\t{}\t{}\t{}\n", r.file, r.expect.join(","), r.fired.join(","), r.maybe.join(","))).collect();
        let _ = std::fs::write(p, t);
    }
    for r in &rows {
        let bad = !r.expect.is_empty();
        let hit = r.expect.iter().any(|x| r.fired.contains(x));
        if bad && !hit {
            println!("MISSED {}  expect {:?} fired {:?} maybe {:?}", r.file, r.expect, r.fired, r.maybe);
        }
        if !bad && !r.fired.is_empty() {
            println!("FALSE  {}  fired {:?}", r.file, r.fired);
        }
    }
    let bad: Vec<&Row> = rows.iter().filter(|r| !r.expect.is_empty()).collect();
    let good: Vec<&Row> = rows.iter().filter(|r| r.expect.is_empty()).collect();
    assert!(bad.len() + good.len() >= 80 && bad.len() >= 40 && good.len() >= 40, "corpus too small: {} bad {} good", bad.len(), good.len());
    for lang in ["c/", "rust/"] {
        let b: Vec<&&Row> = bad.iter().filter(|r| r.file.starts_with(lang)).collect();
        let g: Vec<&&Row> = good.iter().filter(|r| r.file.starts_with(lang)).collect();
        let f = b.iter().filter(|r| r.expect.iter().any(|x| r.fired.contains(x))).count();
        let p = g.iter().filter(|r| !r.fired.is_empty()).count();
        println!("{lang} recall {f}/{}  false positives {p}/{}", b.len(), g.len());
    }
    let found = bad.iter().filter(|r| r.expect.iter().any(|x| r.fired.contains(x))).count();
    let fp = good.iter().filter(|r| !r.fired.is_empty()).count();
    println!("recall {found}/{}  false positives {fp}/{}", bad.len(), good.len());
    // every flawed file is found and no fixed twin fires; a regression in either is a failure
    assert!(found == bad.len(), "recall fell to {found}/{}", bad.len());
    assert!(fp == 0, "false positives rose to {fp}/{}", good.len());
}

/// `FLOW_FILE=path cargo test show_flow -- --ignored --nocapture`: every flow finding of one file with its trace
#[test]
#[ignore]
fn show_flow() {
    let Ok(all) = std::env::var("FLOW_FILE") else { return };
    for p in all.split(':').filter(|p| !p.is_empty()) {
        show_one(p);
    }
}

fn show_one(p: &str) {
    let rs = build_in(Path::new("/nonexistent/project"), false);
    let ext = p.rsplit('.').next().unwrap_or("");
    let lang = Lang::from_name(match ext {
        "c" | "h" => "c",
        "cpp" | "cc" => "cpp",
        "rs" => "rust",
        "go" => "go",
        _ => ext,
    })
    .unwrap();
    let text = std::fs::read_to_string(p).unwrap();
    println!("== {p}");
    if std::env::var("FLOW_DUMP").is_ok() {
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&lang.ts().unwrap()).unwrap();
        let tree = parser.parse(&text, None).unwrap();
        println!("{}", crate::check::flow::dump(lang, &text, &tree));
    }
    let (hits, _, warns) = crate::check::scan_text_with(&rs, lang, p, &text, Some(&crate::check::flow::Sums::default()));
    for w in warns {
        println!("! {w}");
    }
    for (r, raw) in hits {
        if rs.metas[r].origin == "flow" {
            println!("{}:{} {} conf {} [{}]\n{}", p, raw.line, rs.metas[r].id, raw.conf, raw.note, raw.trace);
        }
    }
}
