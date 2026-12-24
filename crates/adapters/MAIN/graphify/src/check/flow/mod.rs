//! Flow-aware analysis: a control-flow graph per function, then interval, memory-state and taint analysis over it.
//! `ir` and the `lower_*` files turn tree-sitter trees into the graph, `eng` runs the analyses, `facts` lists what
//! is known about library calls. This file picks the functions of a file, applies budgets and turns hits into
//! findings. It is a may-analysis: nothing here is a proof.

mod dom;
mod eng;
mod facts;
mod ir;
mod lower;
mod lower_c;
mod lower_rust;

#[cfg(test)]
pub mod corpus;
#[cfg(test)]
mod precision;

use std::time::{Duration, Instant};

use tree_sitter::{Node, Tree};

use super::Sev;
use crate::extract::Lang;
pub use eng::{Hit, Sums, Summary};

pub struct FlowRule {
    pub id: &'static str,
    pub sev: Sev,
    /// int, mem or taint: what `focus=int` selects
    pub fam: &'static str,
    pub msg: &'static str,
    pub refs: &'static str,
    pub langs: &'static str,
}

const CGR: &str = "c,cpp,rust,go";
const CC: &str = "c,cpp";

pub const RULES: &[FlowRule] = &[
    FlowRule { id: "int-overflow", sev: Sev::Warn, fam: "int", msg: "arithmetic whose value range can leave the range of its type", refs: "clang -fsanitize=signed-integer-overflow, clippy::arithmetic_side_effects, CWE-190", langs: CGR },
    FlowRule { id: "int-underflow", sev: Sev::Warn, fam: "int", msg: "subtraction that can go below the minimum of its type (unsigned: wraps)", refs: "clang -fsanitize=unsigned-integer-overflow, clippy::arithmetic_side_effects, CWE-191", langs: CGR },
    FlowRule { id: "int-trunc", sev: Sev::Warn, fam: "int", msg: "conversion to a narrower integer type drops high bits of a value that does not fit", refs: "clang -Wshorten-64-to-32, clippy::cast_possible_truncation, CWE-197", langs: CGR },
    FlowRule { id: "int-sign", sev: Sev::Warn, fam: "int", msg: "conversion between signed and unsigned changes a negative or large value", refs: "clang -Wsign-conversion, clippy::cast_sign_loss, CWE-195", langs: CGR },
    FlowRule { id: "int-shift", sev: Sev::Warn, fam: "int", msg: "shift by a count that can be negative or at least the type width", refs: "clang -Wshift-count-overflow, clang-analyzer-core.UndefinedBinaryOperatorResult", langs: CGR },
    FlowRule { id: "div-zero", sev: Sev::Warn, fam: "int", msg: "division or remainder where the divisor range contains 0", refs: "clang-analyzer-core.DivideZero, CWE-369", langs: CGR },
    FlowRule { id: "int-size-wrap", sev: Sev::Warn, fam: "int", msg: "a size, length or index computed with arithmetic that may have wrapped is used", refs: "clang-tidy bugprone-misplaced-widening-cast, CWE-680", langs: CGR },
    FlowRule { id: "idx-oob", sev: Sev::Warn, fam: "int", msg: "index range reaches outside a buffer of known size", refs: "clang-analyzer-security.ArrayBound, gcc -Warray-bounds, CWE-121, CWE-122, CWE-125, CWE-787", langs: CGR },
    FlowRule { id: "idx-unchecked", sev: Sev::Warn, fam: "int", msg: "index read from outside used with no bound check", refs: "CWE-129", langs: CC },
    FlowRule { id: "mem-uaf", sev: Sev::Error, fam: "mem", msg: "memory used after free", refs: "clang-analyzer-cplusplus.NewDelete, clang-analyzer-unix.Malloc, gcc -fanalyzer use-after-free, CWE-416", langs: CC },
    FlowRule { id: "mem-double-free", sev: Sev::Error, fam: "mem", msg: "memory freed twice", refs: "clang-analyzer-unix.Malloc, gcc -fanalyzer double-free, CWE-415", langs: CC },
    FlowRule { id: "mem-free-nonheap", sev: Sev::Error, fam: "mem", msg: "free of a stack array, local or string literal", refs: "clang-analyzer-unix.Malloc, gcc -fanalyzer free-of-non-heap, CWE-590", langs: CC },
    FlowRule { id: "mem-leak", sev: Sev::Warn, fam: "mem", msg: "allocated memory is not freed or handed on before a return", refs: "clang-analyzer-unix.Malloc, gcc -fanalyzer malloc-leak, CWE-401", langs: CC },
    FlowRule { id: "mem-null-deref", sev: Sev::Warn, fam: "mem", msg: "pointer that may be NULL (allocator or NULL-returning call, no check) is dereferenced", refs: "clang-analyzer-core.NullDereference, gcc -fanalyzer possible-null-dereference, CWE-476", langs: CC },
    FlowRule { id: "mem-uninit", sev: Sev::Warn, fam: "mem", msg: "local scalar or pointer read before any assignment", refs: "clang-analyzer-core.uninitialized.Assign, gcc -Wmaybe-uninitialized, CWE-457", langs: CC },
    FlowRule { id: "mem-stack-escape", sev: Sev::Error, fam: "mem", msg: "address of a local variable or array is returned", refs: "clang-analyzer-core.StackAddressEscape, gcc -Wreturn-local-addr, CWE-562", langs: CC },
    FlowRule { id: "mem-overflow", sev: Sev::Warn, fam: "mem", msg: "copy into a buffer of known size from a length or string that can be larger", refs: "clang-analyzer-security.insecureAPI.strcpy, gcc -Wstringop-overflow, CWE-120, CWE-121, CWE-122", langs: CC },
    FlowRule { id: "taint-command", sev: Sev::Error, fam: "taint", msg: "text from outside reaches a command (system, popen, exec, sh -c)", refs: "CWE-78", langs: CGR },
    FlowRule { id: "taint-sql", sev: Sev::Error, fam: "taint", msg: "text from outside is part of a SQL string handed to a database call", refs: "CWE-89", langs: CGR },
    FlowRule { id: "taint-path", sev: Sev::Warn, fam: "taint", msg: "text from outside is used as a file path", refs: "CWE-22", langs: CGR },
    FlowRule { id: "taint-format", sev: Sev::Warn, fam: "taint", msg: "text from outside is used as a format string", refs: "clang-diagnostic-format-security, CWE-134", langs: CGR },
    FlowRule { id: "taint-size", sev: Sev::Warn, fam: "taint", msg: "size from outside with no upper bound reaches an allocator", refs: "CWE-789", langs: CGR },
    FlowRule { id: "taint-eval", sev: Sev::Error, fam: "taint", msg: "text from outside is evaluated as code", refs: "CWE-95", langs: CGR },
];

pub fn supports(lang: Lang) -> bool {
    matches!(lang, Lang::C | Lang::Cpp | Lang::Rust)
}

pub struct FileResult {
    pub hits: Vec<Hit>,
    pub sums: Vec<(String, Summary)>,
    pub warns: Vec<String>,
}

fn functions<'t>(lang: Lang, root: Node<'t>) -> Vec<Node<'t>> {
    let want: &[&str] = match lang {
        Lang::C | Lang::Cpp => &["function_definition"],
        Lang::Rust => &["function_item"],
        Lang::Go => &["function_declaration", "method_declaration"],
        _ => &[],
    };
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if want.contains(&n.kind()) {
            out.push(n);
        }
        let mut cur = n.walk();
        for c in n.children(&mut cur) {
            stack.push(c);
        }
    }
    out.sort_by_key(|n| n.start_byte());
    out
}

/// a Rust function that is a test or sits in a `#[cfg(test)]` module: test code reads environment variables and
/// writes files on purpose, the pattern rules skip it too
fn in_test_code(f: Node, src: &str) -> bool {
    let mut cur = Some(f);
    while let Some(n) = cur {
        let mut p = n.prev_named_sibling();
        while let Some(a) = p {
            match a.kind() {
                "attribute_item" => {
                    let t: String = lower::text(src, a).chars().filter(|c| !c.is_whitespace()).collect();
                    let inner = t.trim_start_matches("#[").trim_end_matches(']');
                    if inner == "test" || inner.ends_with("::test") || (inner.starts_with("cfg(") && inner.contains("test") && !inner.contains("not(")) {
                        return true;
                    }
                }
                "line_comment" | "block_comment" => {}
                _ => break,
            }
            p = a.prev_named_sibling();
        }
        cur = n.parent();
    }
    false
}

fn lower_fn(lang: Lang, n: Node, src: &str, facts: &ir::FileFacts) -> Result<ir::Cfg, String> {
    if n.has_error() {
        return Err("syntax error inside the function".into());
    }
    if n.descendant_count() > lower_c::MAX_NODES {
        return Err(format!("{} syntax nodes, over the limit", n.descendant_count()));
    }
    match lang {
        Lang::C | Lang::Cpp => lower_c_fn(lang, n, src, facts),
        Lang::Rust => lower_rust_fn(n, src, facts),
        _ => Err("no lowering for this language".into()),
    }
}

fn lower_rust_fn(n: Node, src: &str, facts: &ir::FileFacts) -> Result<ir::Cfg, String> {
    let name = n.child_by_field_name("name").map(|x| lower::text(src, x).to_string()).unwrap_or_default();
    let body = n.child_by_field_name("body").ok_or("no body")?;
    let b = ir::B::new(&name, lower::line(n), ir::Fam::Rust, src, facts, lower_c::MAX_BLOCKS);
    let mut rl = lower_rust::RL::new(b);
    let mut up = n.parent();
    while let Some(p) = up {
        if p.kind() == "impl_item" {
            rl.b.cfg.qual = p.child_by_field_name("type").map(|t| lower::text(src, t).split('<').next().unwrap_or("").trim().to_string()).unwrap_or_default();
            break;
        }
        up = p.parent();
    }
    rl.b.cfg.ret = n.child_by_field_name("return_type").map(|t| lower_rust::ret_type(src, t)).unwrap_or(ir::Ty::UNK);
    rl.b.cfg.tuple_ret = n.child_by_field_name("return_type").is_some_and(|t| {
        let x = lower::text(src, t);
        x.contains('(') && !x.contains("fn(")
    });
    rl.params(n);
    // the tail expression of the body is the return value
    let t = rl.b.tmp(ir::Ty::UNK, lower::line(n));
    rl.value_of_body(body, t);
    let end = n.end_position().row as u32 + 1;
    let a = ir::At { line: end, s: 0, e: 0 };
    rl.b.emit(ir::I::Ret(Some(ir::Ex::Var(t)), a));
    if rl.b.over {
        return Err("more control-flow blocks than the limit".into());
    }
    Ok(rl.b.finish(end))
}

fn lower_c_fn(lang: Lang, n: Node, src: &str, facts: &ir::FileFacts) -> Result<ir::Cfg, String> {
    let d = n.child_by_field_name("declarator").ok_or("no declarator")?;
    let body = n.child_by_field_name("body").ok_or("no body")?;
    let mut inner = d;
    let name = loop {
        match inner.kind() {
            "function_declarator" | "pointer_declarator" | "reference_declarator" | "parenthesized_declarator" => match inner.child_by_field_name("declarator").or_else(|| inner.named_child(0)) {
                Some(x) => inner = x,
                None => break String::new(),
            },
            "qualified_identifier" => {
                break inner.child_by_field_name("name").map(|x| lower::text(src, x).to_string()).unwrap_or_default();
            }
            _ => break lower::text(src, inner).to_string(),
        }
    };
    let b = ir::B::new(&name, lower::line(n), ir::Fam::C, src, facts, lower_c::MAX_BLOCKS);
    let mut cl = lower_c::CL::new(b, lang == Lang::Cpp);
    let rt = n.child_by_field_name("type").map(|t| lower_c::c_type(lower::text(src, t))).unwrap_or(ir::Ty::UNK);
    cl.b.cfg.ret = rt;
    cl.params(d);
    cl.stmt(body);
    let end = n.end_position().row as u32 + 1;
    let a = ir::At { line: end, s: 0, e: 0 };
    cl.b.emit(ir::I::Ret(None, a));
    if cl.b.over {
        return Err("more control-flow blocks than the limit".into());
    }
    Ok(cl.b.finish(end))
}

fn facts_of(lang: Lang, root: Node, src: &str) -> ir::FileFacts {
    match lang {
        Lang::C | Lang::Cpp => lower_c::Facts::collect(root, src),
        Lang::Rust => lower_rust::Facts::collect(root, src),
        _ => ir::FileFacts::default(),
    }
}

/// Analyse every function of one parsed file. A function that does not lower or whose analysis runs over its
/// budget is skipped and named in `warns`. With no project summaries (a lone file, or the summary round of a
/// project run) the file is analysed twice: once to learn what its own functions free, return and pass to sinks,
/// once with that knowledge applied at their call sites.
pub fn analyze_file(lang: Lang, path: &str, src: &str, tree: &Tree, sums: &Sums) -> FileResult {
    let mut res = FileResult { hits: Vec::new(), sums: Vec::new(), warns: Vec::new() };
    if !supports(lang) {
        return res;
    }
    let root = tree.root_node();
    let facts = facts_of(lang, root, src);
    let mut cfgs = Vec::new();
    for f in functions(lang, root) {
        if lang == Lang::Rust && in_test_code(f, src) {
            continue;
        }
        match lower_fn(lang, f, src, &facts) {
            Ok(c) => cfgs.push(c),
            Err(e) => res.warns.push(format!("flow: skipped {path}:{} ({e})", lower::line(f))),
        }
    }
    let pass = |sums: &Sums| -> (Vec<Hit>, Vec<(String, Summary)>, Vec<String>) {
        let (mut hits, mut out, mut warns) = (Vec::new(), Vec::new(), Vec::new());
        for cfg in &cfgs {
            let bud = eng::Budget { deadline: Instant::now() + Duration::from_millis(400), cells: 400_000 };
            match eng::analyze(cfg, src, path, sums, &bud) {
                Ok((h, sum)) => {
                    hits.extend(h);
                    if !cfg.name.is_empty() {
                        let mut sum = sum;
                        sum.qual = cfg.qual.clone();
                        sum.tuple = cfg.tuple_ret;
                        out.push((cfg.name.clone(), sum));
                    }
                }
                Err(e) => warns.push(format!("flow: skipped {path}:{} fn {} ({e})", cfg.line, cfg.name)),
            }
        }
        (hits, out, warns)
    };
    let (hits, local, warns) = pass(sums);
    if sums.by_name.is_empty() && local.iter().any(|(_, s)| *s != Summary { qual: s.qual.clone(), tuple: s.tuple, ..Summary::default() }) {
        // a function that calls another of this file sees that one's summary; a summary that changed is fed back
        // until none changes (the depth of the call chain, at most four rounds)
        let (mut h, mut l, mut w) = (hits, local, warns);
        for _ in 0..4 {
            let mut own = Sums::default();
            for (n, s) in &l {
                own.by_name.entry(n.clone()).or_default().push((path.to_string(), s.clone()));
            }
            let (h2, l2, w2) = pass(&own);
            let same = l2 == l;
            (h, l, w) = (h2, l2, w2);
            if same {
                break;
            }
        }
        res.hits = h;
        res.sums = l;
        res.warns.extend(w);
    } else {
        res.hits = hits;
        res.sums = local;
        res.warns.extend(warns);
    }
    res
}


/// the lowered graph of every function, for debugging the lowering
#[cfg(test)]
pub fn dump(lang: Lang, src: &str, tree: &Tree) -> String {
    let root = tree.root_node();
    let facts = facts_of(lang, root, src);
    let mut s = String::new();
    for f in functions(lang, root) {
        match lower_fn(lang, f, src, &facts) {
            Ok(c) => {
                s += &format!("fn {} vars {:?}\n", c.name, c.vars.iter().map(|v| format!("{}:{}", v.name, v.ty.name())).collect::<Vec<_>>());
                for (i, b) in c.blks.iter().enumerate() {
                    s += &format!(" b{i}: {:?}\n   -> {:?}\n", b.ins, b.out);
                }
            }
            Err(e) => s += &format!("skip: {e}\n"),
        }
    }
    s
}
