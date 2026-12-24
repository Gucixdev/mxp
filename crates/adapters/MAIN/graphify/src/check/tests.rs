//! One positive and one negative fixture per rule, then the rules.toml paths, the output shape and the graph rules
//! on small projects. A rule without a row in `CASES` fails `every_rule_has_a_fixture`.

use std::path::Path;
use std::sync::OnceLock;

use super::*;
use crate::tests::project;
use crate::tools;

fn rules() -> &'static RuleSet {
    static R: OnceLock<RuleSet> = OnceLock::new();
    R.get_or_init(|| build_in(Path::new("/nonexistent-graphify-test"), false))
}

/// lines where `rule` fires on `src`
fn hits(rule: &str, lang: &str, src: &str) -> Vec<u32> {
    let rs = rules();
    let r = rs.id_of(rule).unwrap_or_else(|| panic!("no rule {rule}"));
    let l = Lang::from_name(lang).unwrap();
    scan_text(rs, l, "src/file", src).0.into_iter().filter(|(i, _)| *i == r).map(|(_, h)| h.line).collect()
}

/// (rule, language, source that must fire, source that must stay quiet)
const CASES: &[(&str, &str, &str, &str)] = &[
    ("sh-unquoted-expansion", "bash", "#!/bin/bash\necho $x\n", "#!/bin/bash\necho \"$x\" $? $#\n[[ $x == y ]]\ndry=0\n[ $dry = 1 ]\noff=\"\"\nopt=\n[ -n \"$k\" ] && off=--offline\nrun $off $opt\nrun ${flag:+--flag} ${a[@]+\"${a[@]}\"}\nfor d in $PATH; do :; done\n"),
    ("sh-unquoted-cmdsub", "bash", "echo $(date)\n", "echo \"$(date)\"\nx=$(date)\n"),
    ("sh-backticks", "bash", "x=`date`\n", "x=$(date)\n"),
    ("sh-cd-no-exit", "bash", "cd /tmp\nls\n", "cd /tmp || exit 1\ncd /a && ls\nif ! cd /b; then exit; fi\nset -eu\ncd /c\n"),
    ("sh-rm-rf-var", "bash", "rm -rf \"$dir/\"*\n", "rm -rf \"${dir:?}/\"*\nrm -rf /tmp/x\nrm -f \"$f\"\n"),
    ("sh-test-eq", "bash", "#!/bin/sh\n[ \"$a\" == b ]\n", "#!/bin/bash\n[ \"$a\" == b ]\n[ \"$a\" = b ]\n"),
    ("sh-useless-cat", "bash", "cat f | grep x\n", "cat a b | grep x\ngrep x f\n"),
    ("sh-for-ls", "bash", "for f in $(ls); do echo \"$f\"; done\n", "for f in *; do echo \"$f\"; done\n"),
    ("sh-read-no-r", "bash", "read line\n", "read -r line\n"),
    ("sh-and-or-chain", "bash", "[ -f x ] && cp a b || cp c d\n", "[ -f x ] && cp a b || echo no\nif [ -f x ]; then cp a b; else echo no; fi\n[ -f x ] && true || echo no\n[ -f x ] && exit 1 || echo no\n[ -f x ] && [ -d y ] || die x\n[ -w k ] && a=1 || a=2\ncp a b && cp c d || return 1\n"),
    ("c-gets", "c", "char b[4];\nvoid f(void) { gets(b); }\n", "char b[4];\nvoid f(void) { fgets(b, 4, stdin); }\n"),
    ("c-unsafe-string", "c", "void f(char *d, char *s) { strcpy(d, s); }\n", "void f(char *d, char *s) { strncpy(d, s, 3); snprintf(d, 3, \"%s\", s); strcpy(d, \"ok\"); }\n"),
    ("c-unchecked-alloc", "c", "void f(void) {\n  char *p = malloc(10);\n  p[0] = 1;\n}\n", "void f(void) {\n  char *p = malloc(10);\n  if (!p) return;\n  p[0] = 1;\n}\n"),
    ("c-format-nonliteral", "c", "void f(char *s) { printf(s); }\n", "void f(char *s) { printf(\"%s\", s); printf(\"hi\\n\"); }\n"),
    ("c-switch-no-default", "c", "void f(int n) { switch (n) { case 1: break; } }\n", "void f(int n) { switch (n) { case 1: break; default: break; } }\n"),
    ("c-missing-return", "c", "int f(int a) { a++; }\n", "int f(int a) { return a; }\nvoid g(void) { }\nSETTER(o_x) { (void)v; o->x = 1; }\n"),
    ("c-assign-in-condition", "c", "void f(int n) { if (n = 3) { } }\n", "void f(int n) { if ((n = 3)) { } if (n == 3) { } }\n"),
    ("c-empty-body", "c", "void f(int n) { if (n); }\n", "void f(int n) { if (n) { } }\n"),
    ("rs-unwrap", "rust", "fn f(x: Option<u8>) -> u8 { x.unwrap() }\n", "fn f(x: Option<u8>) -> u8 { x.unwrap_or(1) }\n#[cfg(test)]\nmod tests {\n    fn t() { None::<u8>.unwrap(); }\n}\n"),
    ("rs-expect", "rust", "fn f(x: Option<u8>) -> u8 { x.expect(\"set\") }\n", "#[test]\nfn t() { Some(1).expect(\"x\"); }\n"),
    ("rs-unsafe-no-safety", "rust", "fn f() {\n    unsafe { g() }\n}\n", "fn f() {\n    // SAFETY: g has no preconditions\n    unsafe { g() }\n}\n"),
    ("rs-as-narrowing", "rust", "fn f(v: Vec<u8>) -> u32 { v.len() as u32 }\n", "fn f(v: Vec<u8>) -> u64 { v.len() as u64 }\nfn g(x: u8) -> u32 { x as u32 }\nfn h(y: Z) -> u8 { y as u8 }\n"),
    ("rs-todo", "rust", "fn f() { todo!() }\n", "fn f() { println!(\"x\") }\n"),
    ("rs-dbg", "rust", "fn f(x: u8) { dbg!(x); }\n", "fn f(x: u8) { println!(\"{x}\"); }\n"),
    ("rs-let-underscore-result", "rust", "fn f(tx: Tx) { let _ = tx.send(1); }\n", "fn f(tx: Tx, s: String) { let _x = tx.send(1); let _ = tx.len(); let _ = write!(s, \"x\"); }\n"),
    ("rs-needless-return", "rust", "fn f() -> u8 { return 5; }\n", "fn f() -> u8 { 5 }\nfn g(x: u8) -> u8 { if x > 1 { return 5; } 6 }\n"),
    ("rs-len-zero", "rust", "fn f(v: Vec<u8>) -> bool { v.len() == 0 }\n", "fn f(v: Vec<u8>) -> bool { v.is_empty() || v.len() == 1 }\n"),
    ("rs-bool-comparison", "rust", "fn f(v: Vec<u8>) -> bool { v.is_empty() == true }\n", "fn f(x: bool, y: bool, j: Value) -> bool { x == y || j[\"ok\"] == true }\n"),
    ("rs-collapsible-if", "rust", "fn f(a: bool, b: bool) { if a { if b { g(); } } }\n", "fn f(a: bool, b: bool) { if a { if b { g(); } else { h(); } } if a { g(); if b { g(); } } }\n"),
    ("py-bare-except", "python", "try:\n    x()\nexcept:\n    y()\n", "try:\n    x()\nexcept ValueError:\n    y()\n"),
    ("py-mutable-default", "python", "def f(a=[]):\n    pass\n", "def f(a=None):\n    pass\n"),
    ("py-eq-none", "python", "if a == None:\n    pass\n", "if a is None:\n    pass\n"),
    ("py-eval-exec", "python", "eval(\"1\")\n", "import ast\nast.literal_eval(\"1\")\n"),
    ("py-is-literal", "python", "if a is \"x\":\n    pass\n", "if a is None:\n    pass\nif a == \"x\":\n    pass\n"),
    ("py-except-pass", "python", "try:\n    x()\nexcept ValueError:\n    pass\n", "try:\n    x()\nexcept ValueError:\n    print(1)\n"),
    ("py-shell-true", "python", "import subprocess\nsubprocess.run(\"ls\", shell=True)\n", "import subprocess\nsubprocess.run([\"ls\"])\n"),
    ("js-loose-eq", "js", "if (a == 1) {}\n", "if (a === 1) {}\nif (a == null) {}\nif (typeof a == \"string\") {}\n"),
    ("js-empty-catch", "js", "try { f() } catch (e) {}\n", "try { f() } catch (e) { log(e) }\ntry { f() } catch (e) { /* ok */ }\n"),
    ("js-eval", "js", "eval(\"1\")\n", "evaluate(\"1\")\n"),
    ("js-debugger", "js", "function f() {\n  debugger;\n}\n", "function f() {\n  return 1;\n}\n"),
    ("js-cond-assign", "js", "if (a = 2) {}\n", "if (a === 2) {}\nif ((a = next())) {}\n"),
    ("ts-any", "ts", "function f(a: any) {}\n", "function f(a: number) {}\n"),
    ("rs-transmute", "rust", "fn f(x: u32) -> f32 { unsafe { std::mem::transmute::<u32, f32>(x) } }\n", "fn f(x: u32) -> f32 { f32::from_bits(x) }\n#[cfg(test)]\nmod tests {\n    fn t() { unsafe { core::mem::transmute::<u8, i8>(1) }; }\n}\n"),
    ("rs-from-raw-parts", "rust", "fn f(p: *const u8, n: usize) -> &'static [u8] { unsafe { std::slice::from_raw_parts(p, n) } }\n", "fn f(v: &Vec<u8>) -> &[u8] { &v[..] }\n"),
    ("go-discarded-error", "go", "package main\nfunc f() {\n\t_ = os.Remove(\"x\")\n}\n", "package main\nfunc f() {\n\terr := os.Remove(\"x\")\n\t_ = err\n}\n"),
    ("go-sql-concat", "go", "package main\nfunc f(name string) {\n\tdb.Query(\"SELECT * FROM t WHERE n = '\" + name + \"'\")\n}\n", "package main\nfunc f(name string) {\n\tdb.Query(\"SELECT * FROM t WHERE n = ?\", name)\n}\n"),
    ("go-weak-hash", "go", "package main\nfunc f() {\n\th := md5.New()\n\t_ = h\n}\n", "package main\nfunc f() {\n\th := sha256.New()\n\t_ = h\n}\n"),
    ("java-empty-catch", "java", "class A { void f() { try { g(); } catch (Exception e) { } } }\n", "class A { void f() { try { g(); } catch (Exception e) { log(e); } try { g(); } catch (Exception e) { /* closing quietly */ } } }\n"),
    ("java-string-eq", "java", "class A { boolean f(String a) { return a == \"x\"; } }\n", "class A { boolean f(String a, int n) { return \"x\".equals(a) || n == 3 || a == null; } }\n"),
    ("java-sql-concat", "java", "class A { void f(String a) { stmt.executeQuery(\"select \" + a); } }\n", "class A { void f(String a) { stmt.executeQuery(\"select 1\"); ps.setString(1, a); } }\n"),
    ("cs-empty-catch", "csharp", "class A { void F() { try { G(); } catch (Exception e) { } } }\n", "class A { void F() { try { G(); } catch (Exception e) { Log(e); } } }\n"),
    ("cs-sql-concat", "csharp", "class A { void F(string a) { cmd.CommandText = \"select \" + a; } }\n", "class A { void F(string a) { cmd.CommandText = \"select @a\"; cmd.Parameters.Add(a); } }\n"),
    ("kt-not-null-assert", "kotlin", "fun f(a: String?) { val x = a!!.length }\n", "fun f(a: String?, b: Boolean) { val x = a?.length; if (!b) { } }\n"),
    ("php-eval", "php", "<?php\neval($x);\n", "<?php\nevaluate($x);\n"),
    ("php-sql-concat", "php", "<?php\nmysql_query(\"select \" . $a);\n", "<?php\nmysql_query(\"select 1\");\n"),
    ("rb-eval", "ruby", "eval(x)\n", "obj.eval(x)\nevaluate(x)\n"),
    ("rb-system-interp", "ruby", "system(\"ls #{a}\")\n", "system(\"ls\", a)\nsystem(\"ls\")\n"),
    ("lua-load-string", "lua", "local f = loadstring(x)\n", "local f = require(x)\n"),
    ("lua-execute-concat", "lua", "os.execute(\"ls \" .. a)\n", "os.execute(\"ls\")\n"),
    ("swift-try-bang", "swift", "func f() { let y = try! g() }\n", "func f() { let y = try? g() }\n"),
    ("swift-force-unwrap", "swift", "func f(a: String?) { let x = a! }\n", "func f(a: String?) { let x = a ?? \"\" }\n"),
    ("zig-ptr-cast", "zig", "fn f(a: *u8) void { const p: *u32 = @ptrCast(a); _ = p; }\n", "fn f(a: u8) void { const p: u32 = a; _ = p; }\n"),
    ("dup-definition", "python", "def f():\n    pass\n\ndef f():\n    pass\n", "def f():\n    pass\n\ndef g():\n    pass\n"),
    ("complex-function", "rust", "fn f(a: u8) { match a { 0 => g(), 1 => g(), 2 => g(), 3 => g(), _ => g() } }\n", "fn f(a: u8) -> &'static str { match a { 0 => \"a\", 1 => \"b\", 2 => \"c\", 3 => \"d\", _ => \"e\" } }\n"),
    ("complex-function", "python", "def f(a):\n    if a: pass\n    if a: pass\n    if a: pass\n    for x in a: pass\n", "def f(a):\n    if a: pass\n"),
];

#[test]
fn every_built_in_query_compiles_for_each_of_its_languages() {
    assert!(rules().warnings.is_empty(), "{:?}", rules().warnings);
    assert!(rules().metas.len() >= 45, "{}", rules().metas.len());
}

#[test]
fn every_rule_has_a_fixture() {
    let rs = rules();
    for m in rs.metas.iter().filter(|m| m.origin == "builtin") {
        assert!(CASES.iter().any(|c| c.0 == m.id), "rule {} has no row in CASES", m.id);
    }
    for c in CASES {
        assert!(rs.id_of(c.0).is_some(), "CASES names unknown rule {}", c.0);
    }
}

#[test]
fn each_syntax_rule_fires_on_its_positive_fixture_and_stays_quiet_on_its_negative() {
    let mut bad = Vec::new();
    for (rule, lang, pos, neg) in CASES {
        let mut rs = build_in(Path::new("/nonexistent-graphify-test"), false);
        // a small limit so the complexity fixtures are short
        rs.limits.max_complexity = 3;
        let l = Lang::from_name(lang).unwrap();
        let ix = rs.id_of(rule).unwrap();
        let n = |src: &str| scan_text(&rs, l, "src/file", src).0.iter().filter(|(i, _)| *i == ix).count();
        if n(pos) == 0 {
            bad.push(format!("{rule}: no hit on the positive fixture"));
        }
        let q = n(neg);
        if q != 0 {
            bad.push(format!("{rule}: {q} hits on the negative fixture"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn hits_carry_the_line_of_the_node() {
    assert_eq!(hits("sh-backticks", "bash", "echo a\n\nx=`date`\n"), vec![3]);
    assert_eq!(hits("py-eq-none", "python", "x = 1\n\nif x == None:\n    pass\n"), vec![3]);
}

#[test]
fn shell_expansion_inside_a_bracket_test_is_reported_but_not_inside_double_brackets() {
    assert_eq!(hits("sh-unquoted-expansion", "bash", "[ $a = b ]\n"), vec![1]);
    assert!(hits("sh-unquoted-expansion", "bash", "[[ $a = b ]]\n").is_empty());
}

#[test]
fn rust_test_code_is_exempt_from_the_panic_rules() {
    let src = "#[test]\nfn t() { a.unwrap(); todo!(); dbg!(1); }\n";
    assert!(hits("rs-unwrap", "rust", src).is_empty());
    assert!(hits("rs-todo", "rust", src).is_empty());
    assert!(hits("rs-dbg", "rust", src).is_empty());
    let rs = rules();
    let r = rs.id_of("rs-unwrap").unwrap();
    assert!(scan_text(rs, Lang::Rust, "tests/api.rs", "fn t() { a.unwrap(); }\n").0.iter().all(|(i, _)| *i != r));
}

#[test]
fn a_hit_inside_a_syntax_error_is_dropped() {
    // the unbalanced brace breaks the tree; the rule must not guess
    let (found, broke) = scan_text(rules(), Lang::Rust, "src/a.rs", "fn f( { x.unwrap() \n");
    assert!(broke);
    let r = rules().id_of("rs-unwrap").unwrap();
    assert!(found.iter().all(|(i, _)| *i != r), "{found:?}");
}

#[test]
fn inline_ignore_on_the_line_or_the_line_above_silences_the_named_rule_only() {
    assert!(hits("sh-backticks", "bash", "x=`date` # graphify-ignore: sh-backticks\n").is_empty());
    assert!(hits("sh-backticks", "bash", "# graphify-ignore: sh-backticks\nx=`date`\n").is_empty());
    assert!(hits("sh-backticks", "bash", "# graphify-ignore\nx=`date`\n").is_empty());
    assert_eq!(hits("sh-backticks", "bash", "# graphify-ignore: sh-cd-no-exit\nx=`date`\n"), vec![2]);
    assert_eq!(hits("sh-backticks", "bash", "# graphify-ignore: sh-backticks\n\nx=`date`\n"), vec![3]);
}

#[test]
fn a_shellcheck_directive_silences_the_rule_that_names_the_same_code() {
    assert!(hits("sh-unquoted-expansion", "bash", "# shellcheck disable=SC2086\necho $x\n").is_empty());
    assert!(hits("sh-unquoted-expansion", "bash", "echo $x # shellcheck disable=SC2034,SC2086\n").is_empty());
    assert_eq!(hits("sh-unquoted-expansion", "bash", "# shellcheck disable=SC2034\necho $x\n"), vec![2]);
}

#[test]
fn a_script_without_extension_is_found_by_its_shebang() {
    assert_eq!(Lang::from_shebang(b"#!/bin/sh\n"), Some(Lang::Bash));
    assert_eq!(Lang::from_shebang(b"#!/usr/bin/env bash\n"), Some(Lang::Bash));
    assert_eq!(Lang::from_shebang(b"#!/usr/bin/env -S python3 -u\n"), Some(Lang::Python));
    assert_eq!(Lang::from_shebang(b"#!/usr/bin/python3.12\n"), Some(Lang::Python));
    assert_eq!(Lang::from_shebang(b"#!/bin/zzz\n"), None);
    assert_eq!(Lang::from_shebang(b"echo hi\n"), None);
    let root = project("shebang", &[("bin/tool", "#!/bin/sh\ncd /tmp\n"), ("bin/data", "just text\n")]);
    let out = t_check(Some(root.to_str().unwrap()), Some("sh-cd-no-exit"), None, false).unwrap();
    assert!(out.contains("bin/tool:2"), "{out}");
}

fn check_in(root: &Path, focus: &str) -> String {
    t_check(Some(root.to_str().unwrap()), Some(focus), None, false).unwrap()
}

#[test]
fn the_output_is_grouped_by_rule_with_counts_and_ids() {
    let root = project("chk_shape", &[("a.sh", "#!/bin/bash\ncd /a\ncd /b\nx=`date`\n")]);
    let out = check_in(&root, "all");
    assert!(out.contains("sh-cd-no-exit\twarn\t2\t"), "{out}");
    assert!(out.contains("sh-backticks\tinfo\t1\t"), "{out}");
    assert!(out.contains("  a.sh:2 #"), "{out}");
    // warn is the default floor: the info rule is hidden and said to be hidden
    let def = check_in(&root, "");
    assert!(!def.contains("sh-backticks\t"), "{def}");
    assert!(def.contains("info findings hidden"), "{def}");
    // a rule id as focus shows that rule at any severity
    assert!(check_in(&root, "sh-backticks").contains("a.sh:4"));
}

#[test]
fn n_limits_the_hits_shown_per_rule_and_the_rest_is_counted() {
    let src: String = (0..8).map(|i| format!("cd /d{i}\n")).collect();
    let root = project("chk_n", &[("b.sh", &src)]);
    let out = t_check(Some(root.to_str().unwrap()), Some("sh-cd-no-exit"), Some(3), false).unwrap();
    assert_eq!(out.matches("  b.sh:").count(), 3, "{out}");
    assert!(out.contains("... 5 more"), "{out}");
}

#[test]
fn a_clean_project_says_how_many_files_and_rules() {
    let root = project("chk_clean", &[("ok.sh", "#!/bin/bash\ncd /a || exit 1\n"), ("ok.py", "def f():\n    return 1\n")]);
    let out = check_in(&root, "");
    assert!(out.starts_with("clean: 2 files, "), "{out}");
    assert!(out.contains(" rules"), "{out}");
}

#[test]
fn focus_narrows_to_a_file_or_a_folder_and_a_missing_one_is_an_error() {
    let root = project("chk_scope", &[("x/a.sh", "cd /a\n"), ("y/b.sh", "cd /b\n")]);
    let only_x = check_in(&root, "x");
    assert!(only_x.contains("x/a.sh:1") && !only_x.contains("y/b.sh"), "{only_x}");
    let only_b = check_in(&root, "y/b.sh");
    assert!(only_b.contains("y/b.sh:1") && !only_b.contains("x/a.sh"), "{only_b}");
    let e = t_check(Some(root.to_str().unwrap()), Some("nowhere/z.sh"), None, false).unwrap_err().to_string();
    assert!(e.contains("nowhere/z.sh"), "{e}");
}

#[test]
fn the_rule_table_lists_every_rule_with_what_it_corresponds_to() {
    let root = project("chk_table", &[("a.sh", "echo\n")]);
    let t = check_in(&root, "rules");
    assert!(t.contains("sh-unquoted-expansion\twarn\tbuiltin\tbash\tshellcheck SC2086"), "{t}");
    assert!(t.contains("unused-private\twarn\tgraph\t"), "{t}");
    assert_eq!(t.lines().filter(|l| !l.starts_with('!')).count(), rules().metas.len() + 1);
}

#[test]
fn a_finding_id_survives_edits_above_it_and_differs_between_identical_lines() {
    let a = project("chk_id_a", &[("a.sh", "cd /a\ncd /b\n")]);
    let ids = |root: &Path| -> Vec<(String, String)> {
        let sh = tools::open(Some(root.to_str().unwrap())).unwrap();
        let rs = build_in(&sh.root, false);
        run(&sh, &rs, &None, Some("sh-cd-no-exit")).unwrap().findings.into_iter().map(|f| (f.text, f.id)).collect()
    };
    let before = ids(&a);
    assert_eq!(before.len(), 2);
    assert_ne!(before[0].1, before[1].1);
    let b = project("chk_id_a", &[("a.sh", "# a new comment\n\n\ncd /a\ncd /b\n")]);
    assert_eq!(ids(&b), before);
    // two identical hits get different ids, and the order of the first one is kept
    let c = project("chk_id_c", &[("a.sh", "cd /a\ncd /a\n")]);
    let twin = ids(&c);
    assert_eq!(twin.len(), 2);
    assert_ne!(twin[0].1, twin[1].1);
}

#[test]
fn json_for_the_dashboard_has_ids_files_lines_and_counts() {
    let root = project("chk_json", &[("a.sh", "cd /a\n")]);
    let s = t_check(Some(root.to_str().unwrap()), Some("all"), None, true).unwrap();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    assert_eq!(v["counts"]["sh-cd-no-exit"], 1);
    let f = &v["findings"][0];
    assert_eq!((f["file"].as_str(), f["line"].as_u64(), f["rule"].as_str()), (Some("a.sh"), Some(1), Some("sh-cd-no-exit")));
    assert_eq!(f["id"].as_str().map(str::len), Some(8));
}

// ---- rules.toml ---------------------------------------------------------------------------------------------------

fn with_rules(name: &str, toml: &str, files: &[(&str, &str)]) -> (std::path::PathBuf, RuleSet) {
    let mut all: Vec<(&str, &str)> = files.to_vec();
    all.push((".graphify/rules.toml", toml));
    let root = project(name, &all);
    let rs = build_in(&root, false);
    (root, rs)
}

fn found(root: &Path, rs: &RuleSet, rule: &str) -> Vec<(String, u32)> {
    let sh = tools::open(Some(root.to_str().unwrap())).unwrap();
    run(&sh, rs, &None, Some(rule)).unwrap().findings.into_iter().map(|f| (f.file, f.line)).collect()
}

#[test]
fn a_user_rule_with_a_query_runs_like_a_built_in() {
    let toml = "[[rule]]\nid = \"no-print\"\nlanguage = \"python\"\nquery = '(call function: (identifier) @f (#eq? @f \"print\")) @hit'\nmessage = \"use logging\"\nseverity = \"warn\"\n";
    let (root, rs) = with_rules("usr_query", toml, &[("a.py", "print(1)\nlogging.info(1)\n")]);
    assert!(rs.warnings.is_empty(), "{:?}", rs.warnings);
    assert_eq!(found(&root, &rs, "no-print"), vec![("a.py".to_string(), 1)]);
    let out = check_in(&root, "");
    assert!(out.contains("no-print\twarn\t1\tuse logging"), "{out}");
}

#[test]
fn deny_call_is_a_shortcut_for_the_call_query_of_each_language() {
    let toml = "[[rule]]\nid = \"no-system\"\nlanguage = \"c\"\ndeny_call = [\"system\", \"popen\"]\nmessage = \"no shell from C\"\nseverity = \"error\"\n\n[[rule]]\nid = \"no-fetch\"\nlanguage = \"js\"\ndeny_call = [\"fetch\", \".unsafeFetch\"]\nmessage = \"use the client\"\n\n[[rule]]\nid = \"no-println\"\nlanguage = \"rust\"\ndeny_call = [\"println!\", \"std::process::exit\"]\nmessage = \"no stdout\"\n";
    let files = [("a.c", "void f(void) { system(\"ls\"); popen(\"x\", \"r\"); other(); }\n"), ("a.js", "fetch(u);\nclient.fetch(u);\nclient.unsafeFetch(u);\n"), ("a.rs", "fn f() { println!(\"x\"); eprintln!(\"y\"); std::process::exit(1); }\n")];
    let (root, rs) = with_rules("usr_deny", toml, &files);
    assert!(rs.warnings.is_empty(), "{:?}", rs.warnings);
    assert_eq!(found(&root, &rs, "no-system").len(), 2);
    assert_eq!(found(&root, &rs, "no-fetch"), vec![("a.js".to_string(), 1), ("a.js".to_string(), 3)]);
    assert_eq!(found(&root, &rs, "no-println").len(), 2);
    assert_eq!(rs.metas[rs.id_of("no-system").unwrap()].sev, Sev::Error);
}

#[test]
fn a_bad_rule_is_reported_once_with_its_line_and_the_others_still_run() {
    let toml = "[[rule]]\nid = \"good\"\nlanguage = \"python\"\ndeny_call = [\"eval2\"]\nmessage = \"m\"\n\n[[rule]]\nid = \"no-lang\"\nquery = \"(call) @hit\"\nmessage = \"m\"\n\n[[rule]]\nid = \"bad-query\"\nlanguage = \"python\"\nquery = \"(call (\"\nmessage = \"m\"\n\n[[rule]]\nid = \"bad-sev\"\nlanguage = \"python\"\ndeny_call = [\"x\"]\nseverity = \"loud\"\n\n[[rule]]\nid = \"both\"\nlanguage = \"python\"\nquery = \"(call) @hit\"\ndeny_call = [\"x\"]\n\n[[rule]]\nid = \"sh-backticks\"\nlanguage = \"bash\"\ndeny_call = [\"x\"]\n";
    let (root, rs) = with_rules("usr_bad", toml, &[("a.py", "eval2(1)\n")]);
    let w = rs.warnings.join("\n");
    assert!(w.contains(".graphify/rules.toml:7") && w.contains("language"), "{w}");
    assert!(w.contains(".graphify/rules.toml:12") && w.contains("bad-query"), "{w}");
    assert!(w.contains(".graphify/rules.toml:18") && w.contains("severity"), "{w}");
    assert!(w.contains(".graphify/rules.toml:24") && w.contains("not both"), "{w}");
    assert!(w.contains(".graphify/rules.toml:30") && w.contains("built-in"), "{w}");
    assert_eq!(rs.warnings.len(), 5, "{w}");
    assert_eq!(found(&root, &rs, "good").len(), 1);
    for id in ["no-lang", "bad-query", "bad-sev", "both"] {
        assert!(rs.id_of(id).is_none(), "{id} must be skipped");
    }
    // the same text reaches the user in the tool output, once each
    let out = check_in(&root, "");
    assert_eq!(out.matches("! .graphify/rules.toml").count(), 5, "{out}");
}

#[test]
fn a_toml_syntax_error_skips_the_file_with_its_line_and_the_built_ins_still_run() {
    let (root, rs) = with_rules("usr_syntax", "disable = [\n\"x\"\n[[rule\n", &[("a.sh", "cd /a\n")]);
    assert_eq!(rs.warnings.len(), 1, "{:?}", rs.warnings);
    assert!(rs.warnings[0].starts_with(".graphify/rules.toml:") && rs.warnings[0].contains("skipped"), "{:?}", rs.warnings);
    assert_eq!(found(&root, &rs, "sh-cd-no-exit").len(), 1);
}

#[test]
fn rules_can_be_disabled_and_given_another_severity_by_id() {
    let toml = "disable = [\"sh-backticks\", \"unused-private\"]\n\n[severity]\nsh-cd-no-exit = \"error\"\nsh-read-no-r = \"warn\"\n";
    let (root, rs) = with_rules("usr_disable", toml, &[("a.sh", "cd /a\nx=`date`\nread l\n")]);
    assert!(rs.warnings.is_empty(), "{:?}", rs.warnings);
    assert!(rs.id_of("sh-backticks").is_none() && rs.id_of("unused-private").is_none());
    assert_eq!(rs.metas[rs.id_of("sh-cd-no-exit").unwrap()].sev, Sev::Error);
    let out = check_in(&root, "");
    assert!(out.contains("sh-cd-no-exit\terror\t1") && out.contains("sh-read-no-r\twarn\t1"), "{out}");
    assert!(!out.contains("sh-backticks"), "{out}");
}

#[test]
fn limits_in_rules_toml_move_the_size_thresholds() {
    let body: String = (0..12).map(|_| "    x = 1\n").collect();
    let src = format!("def long_one():\n{body}\ndef short():\n    return 1\n");
    let (root, rs) = with_rules("usr_limits", "[limits]\nmax_fn_lines = 8\n", &[("a.py", &src)]);
    assert_eq!(rs.limits.max_fn_lines, 8);
    assert_eq!(found(&root, &rs, "long-function"), vec![("a.py".to_string(), 1)]);
    let (root2, rs2) = with_rules("usr_limits2", "", &[("a.py", &src)]);
    assert!(found(&root2, &rs2, "long-function").is_empty());
}

#[test]
fn a_query_without_a_hit_capture_still_reports_the_first_capture() {
    let toml = "[[rule]]\nid = \"any-call\"\nlanguage = \"python\"\nquery = \"(call) @c\"\nmessage = \"m\"\n";
    let (root, rs) = with_rules("usr_nohit", toml, &[("a.py", "f()\n")]);
    assert!(rs.warnings.is_empty(), "{:?}", rs.warnings);
    assert_eq!(found(&root, &rs, "any-call").len(), 1);
}

#[test]
fn a_query_with_no_capture_at_all_is_rejected() {
    let toml = "[[rule]]\nid = \"nocap\"\nlanguage = \"python\"\nquery = \"(call)\"\nmessage = \"m\"\n";
    let (_r, rs) = with_rules("usr_nocap", toml, &[("a.py", "f()\n")]);
    assert_eq!(rs.warnings.len(), 1, "{:?}", rs.warnings);
    assert!(rs.warnings[0].contains("capture"), "{:?}", rs.warnings);
}

// ---- graph rules --------------------------------------------------------------------------------------------------

fn only(root: &Path, rule: &str) -> Vec<String> {
    let rs = build_in(root, false);
    let sh = tools::open(Some(root.to_str().unwrap())).unwrap();
    let mut v: Vec<String> = run(&sh, &rs, &None, Some(rule)).unwrap().findings.into_iter().map(|f| format!("{}:{} {}", f.file, f.line, f.text)).collect();
    v.sort();
    v
}

#[test]
fn unused_private_reports_the_dead_function_and_not_the_used_or_public_ones() {
    let root = project(
        "g_unused",
        &[
            ("a.py", "def _dead():\n    return 1\n\ndef _live():\n    return 2\n\ndef public():\n    return _live()\n\nclass K:\n    def __init__(self):\n        pass\n"),
            ("b.rs", "fn dead_rs() {}\n\nfn _quiet_rs() {}\n\n#[allow(dead_code)]\nfn allowed_rs() {}\n\nfn live_rs() {}\n\npub fn api() {\n    live_rs();\n}\n\nfn main() {}\n\n#[cfg(test)]\nmod tests {\n    fn helper_in_tests() {}\n}\n\ntrait T { fn m(&self); }\nstruct S;\nimpl T for S {\n    fn m(&self) {}\n}\n"),
            ("c.c", "static int dead_c(void) { return 1; }\nstatic int live_c(void) { return 2; }\nint pub_c(void) { return live_c(); }\n"),
            ("d.sh", "#!/bin/bash\nused() { echo hi; }\nunused() { echo no; }\nused\n"),
            ("e.js", "function deadJs() {}\nfunction liveJs() {}\nexport function pubJs() { liveJs(); }\n"),
        ],
    );
    let got = only(&root, "unused-private");
    let names: Vec<&str> = got.iter().map(|s| s.split_whitespace().last().unwrap()).collect();
    for dead in ["_dead", "dead_rs", "dead_c", "unused", "deadJs"] {
        assert!(names.iter().any(|n| n.rsplit(['.', ':']).next() == Some(dead)), "{dead} missing in {got:?}");
    }
    for alive in ["_live", "public", "live_rs", "api", "main", "helper_in_tests", "_quiet_rs", "allowed_rs", "live_c", "pub_c", "used", "liveJs", "pubJs", "__init__"] {
        assert!(!names.iter().any(|n| n.rsplit(['.', ':']).next() == Some(alive)), "{alive} wrongly reported in {got:?}");
    }
}

#[test]
fn an_import_cycle_is_one_finding_with_the_files_in_it() {
    let root = project(
        "g_cycle",
        &[("pkg/a.py", "from pkg import b\n\ndef fa():\n    return b.fb()\n"), ("pkg/b.py", "from pkg import a\n\ndef fb():\n    return a.fa()\n"), ("pkg/c.py", "from pkg import d\n"), ("pkg/d.py", "X = 1\n"), ("pkg/__init__.py", "")],
    );
    let got = only(&root, "import-cycle");
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].contains("pkg/a.py") && got[0].contains("pkg/b.py") && !got[0].contains("pkg/c.py"), "{got:?}");
}

#[test]
fn an_import_inside_a_function_does_not_make_a_cycle() {
    let root = project("g_nocycle", &[("a.py", "import b\n"), ("b.py", "def f():\n    import a\n    return a\n")]);
    assert!(only(&root, "import-cycle").is_empty());
}

#[test]
fn unresolved_import_finds_the_missing_relative_target_and_the_missing_mod() {
    let root = project(
        "g_unres",
        &[("x.ts", "import { a } from './y';\nimport { b } from './missing';\nimport fs from 'fs';\n"), ("y.ts", "export const a = 1;\n"), ("lib.rs", "mod present;\nmod absent;\n"), ("present.rs", "pub fn p() {}\n"), ("p/m.py", "from . import n\nfrom .gone import q\n"), ("p/n.py", "N = 1\n")],
    );
    let got = only(&root, "unresolved-import");
    assert_eq!(got.len(), 3, "{got:?}");
    assert!(got.iter().any(|g| g.starts_with("x.ts:2") && g.contains("./missing")), "{got:?}");
    assert!(got.iter().any(|g| g.starts_with("lib.rs:2") && g.contains("absent")), "{got:?}");
    assert!(got.iter().any(|g| g.starts_with("p/m.py:2")), "{got:?}");
}

#[test]
fn unresolved_include_names_a_quoted_header_found_nowhere() {
    let root = project("g_inc", &[("a.c", "#include \"here.h\"\n#include \"gone.h\"\n#include <stdio.h>\n"), ("here.h", "int x;\n")]);
    let got = only(&root, "unresolved-include");
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with("a.c:2"), "{got:?}");
}

#[test]
fn long_function_uses_the_limit() {
    let body: String = (0..30).map(|i| format!("    x{i} = {i}\n")).collect();
    let root = project("g_long", &[("a.py", &format!("def big():\n{body}\ndef small():\n    return 1\n"))]);
    // the default limit is far above 30 lines
    assert!(only(&root, "long-function").is_empty());
    let mut rs = build_in(&root, false);
    rs.limits.max_fn_lines = 20;
    let sh = tools::open(Some(root.to_str().unwrap())).unwrap();
    let r = run(&sh, &rs, &None, Some("long-function")).unwrap();
    assert_eq!(r.findings.len(), 1);
    assert_eq!(r.findings[0].note, "31 lines");
}

#[test]
fn untested_public_reports_what_no_test_reaches() {
    let root = project(
        "g_untested",
        &[("lib.rs", "pub fn covered() { inner(); }\n\nfn inner() {}\n\npub fn bare() {}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn t() { covered(); }\n}\n")],
    );
    let got = only(&root, "untested-public");
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].contains("bare"), "{got:?}");
}

// ---- flow analyses: int, mem, taint -------------------------------------------------------------------------------
// The RED evidence for these families is the corpus run with the flow engine switched off: 0 of 65 bad fixtures found.

const OVERFLOW_BAD: &str = include_str!("corpus/c/cwe190_add_max_bad.c");
const OVERFLOW_GOOD: &str = include_str!("corpus/c/cwe190_add_max_good.c");
const UAF_BAD: &str = include_str!("corpus/c/cwe416_uaf_write_bad.c");
const UAF_GOOD: &str = include_str!("corpus/c/cwe416_uaf_write_good.c");
const CMD_BAD: &str = include_str!("corpus/c/cwe78_cmd_getenv_bad.c");
const CMD_GOOD: &str = include_str!("corpus/c/cwe78_cmd_getenv_good.c");

#[test]
fn focus_int_reports_the_overflow_with_a_confidence_and_not_on_the_guarded_twin() {
    let root = project("flow_int", &[("bad.c", OVERFLOW_BAD), ("good.c", OVERFLOW_GOOD)]);
    let out = check_in(&root, "int");
    assert!(out.contains("int-overflow"), "{out}");
    assert!(out.contains("bad.c:") && !out.contains("good.c:"), "{out}");
    assert!(out.contains("[certain"), "{out}");
}

#[test]
fn focus_mem_reports_use_after_free_and_not_the_fixed_twin() {
    let root = project("flow_mem", &[("bad.c", UAF_BAD), ("good.c", UAF_GOOD)]);
    let out = check_in(&root, "mem");
    assert!(out.contains("mem-uaf"), "{out}");
    assert!(out.contains("bad.c:") && !out.contains("good.c:"), "{out}");
}

#[test]
fn focus_taint_reports_the_environment_reaching_system_and_not_the_checked_twin() {
    let root = project("flow_taint", &[("bad.c", CMD_BAD), ("good.c", CMD_GOOD)]);
    let out = check_in(&root, "taint");
    assert!(out.contains("taint-command"), "{out}");
    assert!(out.contains("bad.c:") && !out.contains("good.c:"), "{out}");
}

#[test]
fn a_family_focus_leaves_the_pattern_rules_out_and_the_default_view_keeps_certain_flow_findings() {
    let root = project("flow_scope", &[("bad.c", OVERFLOW_BAD)]);
    assert!(!check_in(&root, "mem").contains("int-overflow"));
    assert!(check_in(&root, "").contains("int-overflow"));
}

#[test]
fn focus_hash_id_prints_the_trace_of_one_finding() {
    let root = project("flow_trace", &[("bad.c", OVERFLOW_BAD)]);
    let out = check_in(&root, "int");
    let id = out.split('#').nth(1).and_then(|r| r.split_whitespace().next()).expect("an id in the output").to_string();
    let t = check_in(&root, &format!("#{id}"));
    assert!(t.contains(&format!("#{id}")), "{t}");
    assert!(t.contains("in ["), "a trace line shows an interval: {t}");
    assert!(t.lines().count() > 2, "{t}");
}

#[test]
fn json_findings_carry_confidence_and_trace() {
    let root = project("flow_json", &[("bad.c", OVERFLOW_BAD)]);
    let s = t_check(Some(root.to_str().unwrap()), Some("int"), None, true).unwrap();
    let v: serde_json::Value = serde_json::from_str(&s).unwrap();
    let f = v["findings"].as_array().unwrap().iter().find(|f| f["rule"] == "int-overflow").expect("an int-overflow finding");
    assert_eq!(f["conf"].as_str(), Some("certain"), "{f}");
    assert!(f["trace"].as_str().is_some_and(|t| t.contains("in [")), "{f}");
}

#[test]
fn graphify_ignore_silences_a_flow_rule_on_its_line() {
    let src: String = OVERFLOW_BAD.lines().map(|l| if l.contains("data + 1") || l.contains("data++") { format!("{l} // graphify-ignore: int-overflow\n") } else { format!("{l}\n") }).collect();
    assert_ne!(src, OVERFLOW_BAD, "the fixture has an increment to annotate");
    let root = project("flow_ignore", &[("bad.c", &src)]);
    assert!(!check_in(&root, "int").contains("int-overflow\t"), "{}", check_in(&root, "int"));
}

#[test]
fn a_function_over_the_budget_is_skipped_with_a_warning_and_the_others_are_still_analysed() {
    let mut src = String::from("int big(int x) {\n");
    for _ in 0..4000 {
        src.push_str("  x = x + 1;\n");
    }
    src.push_str("  return x;\n}\nint zero(void) {\n  int z = 0;\n  return 5 / z;\n}\n");
    let root = project("flow_budget", &[("big.c", &src)]);
    let out = check_in(&root, "int");
    assert!(out.contains("flow: skipped") && out.contains("big"), "{out}");
    assert!(out.contains("div-zero"), "{out}");
}

#[test]
fn a_broken_function_is_skipped_and_never_crashes_the_run() {
    let root = project("flow_broken", &[("a.c", "int f( { int x = ;\n int g(void) { int z = 0; return 1 / z; }\n")]);
    let out = check_in(&root, "int");
    assert!(!out.is_empty());
}

#[test]
fn the_flow_rules_are_listed_with_their_family_in_the_rule_table() {
    let root = project("flow_table", &[("a.sh", "echo\n")]);
    let t = check_in(&root, "rules");
    for id in ["int-overflow", "mem-uaf", "taint-command", "idx-oob", "div-zero", "mem-leak", "taint-sql"] {
        assert!(t.contains(&format!("{id}\t")), "{id} missing: {t}");
    }
    assert!(t.contains("rs-transmute\t") && t.contains("go-sql-concat\t") && t.contains("zig-ptr-cast\t"), "{t}");
}

#[test]
fn a_finding_on_line_zero_does_not_panic_the_ignore_lookup() {
    assert!(!ignored(&["x = 1"], 0, "int-overflow", ""));
    assert!(ignored(&["y = 2 // graphify-ignore: int-overflow"], 1, "int-overflow", ""));
    assert!(ignored(&["// graphify-ignore", "y = 2"], 2, "mem-leak", ""));
}
