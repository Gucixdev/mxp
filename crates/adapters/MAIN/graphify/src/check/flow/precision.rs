//! One test per false-positive class found by running the flow analyses over real code (this repository, a Rust
//! desktop project, NetworkManager's libnm-core-impl). Every case is a reduced copy of the real code. `quiet` means
//! no finding at likely or certain; `fires` means the finding is still there, so a fix cannot buy silence by
//! giving up the true positive next to it.

use std::path::Path;
use std::sync::OnceLock;

use crate::check::{build_in, scan_text, RuleSet};
use crate::extract::Lang;

fn rules() -> &'static RuleSet {
    static R: OnceLock<RuleSet> = OnceLock::new();
    R.get_or_init(|| build_in(Path::new("/nonexistent/project"), false))
}

/// (rule id, confidence rank: 1 maybe, 2 likely, 3 certain, line) of every flow finding
fn all(lang: &str, path: &str, src: &str) -> Vec<(String, u8, u32)> {
    let rs = rules();
    let (hits, _) = scan_text(rs, Lang::from_name(lang).unwrap(), path, src);
    hits.into_iter().filter(|(r, _)| rs.metas[*r].origin == "flow").map(|(r, h)| (rs.metas[r].id.clone(), h.conf, h.line)).collect()
}

/// rule ids found at likely or certain
fn shown(lang: &str, src: &str) -> Vec<String> {
    all(lang, "src/lib.rs", src).into_iter().filter(|h| h.1 >= 2).map(|h| h.0).collect()
}

fn quiet(lang: &str, src: &str) {
    let h = shown(lang, src);
    assert!(h.is_empty(), "expected no likely finding, got {h:?}");
}

fn fires(lang: &str, rule: &str, src: &str) {
    let h = shown(lang, src);
    assert!(h.iter().any(|x| x == rule), "expected {rule}, got {h:?}");
}

// ---- C ----

#[test]
fn c_array_with_unknown_size_is_not_uninitialised() {
    // NM_LEN_MAX is a macro the analysis cannot resolve: the array is still an array, the callee fills it
    quiet(
        "c",
        "int fill(const char *s, unsigned char *out, unsigned long n);\nint valid(const char *s) {\n    unsigned char buf[NM_LEN_MAX];\n    if (!fill(s, buf, sizeof(buf)))\n        return 0;\n    return 1;\n}\n",
    );
}

#[test]
fn c_uninitialised_scalar_still_fires() {
    fires("c", "mem-uninit", "int f(int c) {\n    int x;\n    if (c) return x;\n    return 0;\n}\n");
}

#[test]
fn c_out_param_error_is_set_by_the_callee() {
    // the GLib convention: `&error` handed to a call that returns NULL after setting it
    quiet(
        "c",
        "typedef struct { int code; char *message; } GError;\nvoid *make(int f, GError **error);\nint report(int f) {\n    GError *error = NULL;\n    void *a = make(f, &error);\n    if (!a) {\n        return error->message[0];\n    }\n    return 0;\n}\n",
    );
}

#[test]
fn c_null_pointer_never_assigned_still_fires() {
    fires("c", "mem-null-deref", "typedef struct { int code; } T;\nint f(int c) {\n    T *p = NULL;\n    if (c) return 1;\n    return p->code;\n}\n");
}

// ---- Rust ----

#[test]
fn rust_parse_of_text_the_program_made_is_not_from_outside() {
    quiet("rust", "fn pretty(v: f64, prec: usize) -> i32 {\n    let e = format!(\"{:.*e}\", prec, v);\n    let (_m, exp) = e.split_once('e').unwrap();\n    let exp: i32 = exp.parse().unwrap();\n    exp + 1\n}\n");
}

#[test]
fn rust_parse_of_text_from_outside_still_fires() {
    fires("rust", "int-overflow", "fn bump() -> i32 {\n    let n: i32 = std::env::args().nth(1).unwrap().parse().unwrap();\n    n + 1\n}\n");
}

#[test]
fn rust_char_boundary_walk_back_stops_at_zero() {
    quiet("rust", "pub fn cut(text: &str, max: usize) -> usize {\n    let head = max * 6 / 10;\n    let mut h = head;\n    while !text.is_char_boundary(h) {\n        h -= 1;\n    }\n    h\n}\n");
}

#[test]
fn rust_unguarded_decrement_still_fires() {
    fires("rust", "int-underflow", "pub fn back(text: &str) -> usize {\n    let mut h: usize = 0;\n    if text.len() > 100 {\n        h -= 1;\n    }\n    h\n}\n");
}

#[test]
fn rust_pointer_stored_after_a_match_is_handed_on() {
    quiet(
        "rust",
        "unsafe fn fill(n: usize, kind: i32, pwd: *const i8, user: *const i8, out: *mut *mut i8) {\n    for i in 0..n {\n        *out.add(i) = match kind {\n            1 => libc::strdup(pwd),\n            2 => libc::strdup(user),\n            _ => std::ptr::null_mut(),\n        };\n    }\n}\n",
    );
}

#[test]
fn rust_map_remove_is_not_a_file_removal() {
    quiet("rust", "use std::collections::HashMap;\nfn drop_panel(panels: &mut HashMap<String, i32>) {\n    let name = std::env::args().nth(1).unwrap();\n    panels.remove(&name);\n}\n");
}

#[test]
fn rust_file_removal_from_outside_still_fires() {
    fires("rust", "taint-path", "fn rm() {\n    let name = std::env::args().nth(1).unwrap();\n    std::fs::remove_file(&name).ok();\n}\n");
}

#[test]
fn rust_blend_with_the_same_alpha_twice_fits_a_byte() {
    // (c*a + p*(255-a)) / 255 is at most 255 when a is the same value in both terms
    quiet(
        "rust",
        "pub fn blend(px: &mut [u8], p: [u8; 4]) {\n    let a = p[3] as u32;\n    if a == 0 {\n        return;\n    }\n    for k in 0..3 {\n        px[k] = ((p[k] as u32 * a + px[k] as u32 * (255 - a)) / 255) as u8;\n    }\n}\n",
    );
}

#[test]
fn rust_narrowing_cast_of_a_wide_sum_still_fires() {
    fires("rust", "int-trunc", "pub fn mix(p: [u8; 4], q: [u8; 4]) -> u8 {\n    let a = p[3] as u32;\n    let b = q[3] as u32;\n    ((p[0] as u32 * a + q[0] as u32 * b) / 255) as u8\n}\n");
}

#[test]
fn rust_len_minus_checked_value() {
    quiet("rust", "pub fn tail(buf: &[u8]) -> usize {\n    let k: usize = std::env::args().nth(1).unwrap().parse().unwrap();\n    if k > buf.len() {\n        return 0;\n    }\n    buf.len() - k\n}\n");
}

#[test]
fn rust_len_minus_unchecked_value_still_fires() {
    fires("rust", "int-underflow", "pub fn tail(buf: &[u8]) -> usize {\n    let k: usize = std::env::args().nth(1).unwrap().parse().unwrap();\n    buf.len() - k\n}\n");
}

#[test]
fn rust_two_variables_ordered_by_a_guard() {
    // both subtractions are safe: a < b in the first, a >= b in the second
    quiet(
        "rust",
        "pub fn gap() -> usize {\n    let a: usize = std::env::args().nth(1).unwrap().parse().unwrap();\n    let b: usize = std::env::args().nth(2).unwrap().parse().unwrap();\n    if a < b {\n        return b - a;\n    }\n    a - b\n}\n",
    );
}

#[test]
fn rust_counted_loop_accumulator_is_found() {
    fires("rust", "int-overflow", "pub fn sum() -> u8 {\n    let mut s: u8 = 0;\n    for i in 0..100u8 {\n        s += i;\n    }\n    s\n}\n");
}

#[test]
fn rust_two_variables_unordered_still_fires() {
    fires("rust", "int-underflow", "pub fn gap() -> usize {\n    let a: usize = std::env::args().nth(1).unwrap().parse().unwrap();\n    let b: usize = std::env::args().nth(2).unwrap().parse().unwrap();\n    a - b\n}\n");
}

#[test]
fn rust_relation_is_dropped_when_a_variable_changes() {
    fires("rust", "int-underflow", "pub fn gap() -> usize {\n    let a: usize = std::env::args().nth(1).unwrap().parse().unwrap();\n    let mut b: usize = std::env::args().nth(2).unwrap().parse().unwrap();\n    if a < b {\n        return 0;\n    }\n    b += 10;\n    a - b\n}\n");
}

#[test]
fn rust_counted_loop_accumulator_that_fits_is_quiet() {
    quiet("rust", "pub fn sum() -> u32 {\n    let mut s: u32 = 0;\n    for i in 0..100u32 {\n        s += i;\n    }\n    s\n}\n");
}

#[test]
fn rust_flow_findings_in_test_functions_are_dropped() {
    let src = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn oracle() {\n        let p = std::env::var(\"ORACLE\").unwrap();\n        std::fs::write(&p, b\"x\").unwrap();\n    }\n}\n";
    quiet("rust", src);
    let plain = "fn oracle() {\n    let p = std::env::var(\"ORACLE\").unwrap();\n    std::fs::write(&p, b\"x\").unwrap();\n}\n";
    fires("rust", "taint-path", plain);
}

#[test]
fn rust_sql_text_built_from_a_tuple_with_bound_values() {
    // the clause is constant text, the tainted values travel in the second element of the tuple
    quiet(
        "rust",
        "struct Scope { user: Option<String> }\nimpl Scope {\n    fn clause(&self) -> (String, Vec<String>) {\n        let mut w = String::from(\"1=1\");\n        let mut p = Vec::new();\n        if let Some(v) = &self.user {\n            w += \" AND m.user=?\";\n            p.push(v.clone());\n        }\n        (w, p)\n    }\n}\nfn all(c: &rusqlite::Connection) {\n    let sc = Scope { user: std::env::var(\"ME\").ok() };\n    let (w, p) = sc.clause();\n    let sql = format!(\"SELECT * FROM m WHERE {w}\");\n    let mut st = c.prepare(&sql).unwrap();\n    st.query_map(rusqlite::params_from_iter(p.iter()), |_| Ok(())).unwrap();\n}\n",
    );
}

#[test]
fn rust_sql_text_with_the_value_inside_still_fires() {
    fires("rust", "taint-sql", "fn find(c: &rusqlite::Connection) {\n    let who = std::env::var(\"ME\").unwrap();\n    let sql = format!(\"SELECT * FROM m WHERE user = '{who}'\");\n    c.prepare(&sql).unwrap();\n}\n");
}

#[test]
fn c_out_param_is_written_by_a_callee_of_the_same_file() {
    // the callee has a summary; the summary does not say it stores into `*error`
    quiet(
        "c",
        "typedef struct { int code; char *message; } GError;\nGError *new_error(void);\nstatic char *make(int f, GError **error) {\n    if (f) {\n        *error = new_error();\n        return 0;\n    }\n    return \"x\";\n}\nint report(int f) {\n    GError *error = 0;\n    char *a = make(f, &error);\n    if (!a) {\n        return error->code;\n    }\n    return 0;\n}\n",
    );
}

#[test]
fn c_out_param_through_a_cast_is_written() {
    quiet(
        "c",
        "typedef struct { int n; } Iter;\ntypedef void *gpointer;\nint iter_next(Iter *it, gpointer *key, gpointer *val);\nunsigned long keys(Iter *it) {\n    const char *key, *val;\n    unsigned long t = 0;\n    while (iter_next(it, (gpointer) &key, (gpointer) &val)) {\n        t += key[0] + val[0];\n    }\n    return t;\n}\n",
    );
}

#[test]
fn c_uninitialised_scalar_read_after_a_cast_address_that_is_not_passed_still_fires() {
    fires("c", "mem-uninit", "unsigned long len_of(const char *s);\nunsigned long f(void) {\n    char *key;\n    return len_of(key);\n}\n");
}

#[test]
fn c_glib_return_macros_end_the_path() {
    quiet(
        "c",
        "typedef struct { int meta; } Info;\nstatic Info table[4];\nstatic const Info *lookup(int c) {\n    if (c > 3)\n        return 0;\n    return &table[c];\n}\nint g_return_if_reached(void);\nint kind(int c) {\n    const Info *info = lookup(c);\n    if (!info)\n        g_return_if_reached();\n    return info->meta;\n}\n",
    );
}

#[test]
fn c_glib_return_if_fail_is_a_guard() {
    quiet("c", "#include <stdlib.h>\nint share(const char *s) {\n    int n = atoi(s);\n    g_return_val_if_fail(n != 0, 0);\n    return 100 / n;\n}\n");
}

#[test]
fn c_division_without_the_glib_guard_still_fires() {
    fires("c", "div-zero", "#include <stdlib.h>\nint share(const char *s) {\n    int n = atoi(s);\n    return 100 / n;\n}\n");
}

#[test]
fn c_null_pointer_after_an_ordinary_call_still_fires() {
    fires(
        "c",
        "mem-null-deref",
        "typedef struct { int meta; } Info;\nstatic Info table[4];\nstatic const Info *lookup(int c) {\n    if (c > 3)\n        return 0;\n    return &table[c];\n}\nvoid note(int c);\nint kind(int c) {\n    const Info *info = lookup(c);\n    if (!info)\n        note(c);\n    return info->meta;\n}\n",
    );
}

#[test]
fn c_count_taken_from_a_pointer_with_zero_for_null_guards_the_pointer() {
    quiet(
        "c",
        "typedef struct { unsigned len; void **pdata; } Arr;\nint cmp(const Arr *a, const Arr *b) {\n    unsigned n = a ? a->len : 0u;\n    unsigned m = b ? b->len : 0u;\n    if (n != m)\n        return 1;\n    if (n > 0)\n        return a->pdata[0] != b->pdata[0];\n    return 0;\n}\n",
    );
}

#[test]
fn c_count_taken_from_a_pointer_without_the_check_still_fires() {
    fires("c", "mem-null-deref", "typedef struct { unsigned len; void **pdata; } Arr;\nvoid *first(const Arr *a, unsigned *out) {\n    *out = a ? a->len : 0u;\n    return a->pdata[0];\n}\n");
}

#[test]
fn c_field_stored_through_a_cast_is_the_same_field() {
    quiet(
        "c",
        "typedef struct { unsigned *ids; unsigned num; } Vf;\nunsigned *make(unsigned n);\nunsigned *get(const Vf *vf, unsigned num) {\n    if (vf->ids)\n        return vf->ids;\n    if (num == 0)\n        return 0;\n    ((Vf *) vf)->ids = make(num);\n    vf->ids[0] = num;\n    return vf->ids;\n}\n",
    );
}

#[test]
fn rust_closure_named_like_a_sink_is_not_the_sink() {
    // `exec` here is a local closure that looks at a file mode, not a call that runs a program
    quiet("rust", "use std::path::{Path, PathBuf};\nfn find() -> bool {\n    let exec = |p: &Path| p.exists();\n    let p = PathBuf::from(std::env::var_os(\"BWRAP\").unwrap());\n    exec(&p)\n}\n");
}

#[test]
fn rust_exec_of_text_from_outside_still_fires() {
    fires("rust", "taint-eval", "fn run() {\n    let p = std::env::var(\"BWRAP\").unwrap();\n    exec(&p);\n}\n");
}

#[test]
fn test_files_named_with_a_plural_are_test_files() {
    assert!(super::super::is_test_path("crates/gitlab/src/p3_tests.rs"));
    assert!(super::super::is_test_path("src/http_tests.rs"));
    assert!(!super::super::is_test_path("src/attests.rs"));
}

#[test]
fn rust_blend_of_two_unknown_bytes_is_not_a_truncation_after_an_unproven_wrap() {
    // the sum may have wrapped only because the operand types are not known: its clamped range says nothing about the cast
    quiet("rust", "pub struct Cv { pub px: Vec<u8> }\nimpl Cv {\n    pub fn put2(&mut self, c: [u8; 3], a: u8, i: usize) {\n        for (o, v) in [(0, c[2]), (1, c[1]), (2, c[0])] {\n            self.px[i + o] = ((self.px[i + o] as u32 * (255 - a as u32) + v as u32 * a as u32) / 255) as u8;\n        }\n    }\n}\n");
}

#[test]
fn c_pointer_handed_to_an_upper_case_macro_may_be_checked_inside_it() {
    // NM_CMP_SELF(a, b) expands to a return when either side is NULL; the analysis cannot see into the macro
    quiet("c", "struct S { int x; int rc; };\nint cmp(const struct S *a, const struct S *b) {\n    g_return_val_if_fail(!a || a->rc > 0, 0);\n    g_return_val_if_fail(!b || b->rc > 0, 0);\n    NM_CMP_SELF(a, b);\n    return a->x - b->x;\n}\n");
}

#[test]
fn c_pointer_that_is_null_for_certain_still_fires_after_an_upper_case_macro() {
    fires("c", "mem-null-deref", "struct S { int x; };\nint f(void) {\n    struct S *p = NULL;\n    LOG_IT(p);\n    return p->x;\n}\n");
}
