//! Index-level tests: a small project is written to a scratch folder, indexed, and the `relations` view is read
//! back. One test per relation kind of the original graphify (v0.9.133) plus the kinds this adapter adds.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::{index, store};

/// (path, source) of the fixture project; every relation kind below is exercised by at least one line of it
const FILES: &[(&str, &str)] = &[
    ("a.py", "\"\"\"Entry module of the demo project, loads b and c.\"\"\"\nimport importlib\nfrom b import helper\nimport c\n\n# NOTE: keep this order, b has to load first\n# see ADR-0011 for the reason\nclass Child(Base):\n    def run(self):\n        mod = importlib.import_module(\"c\")\n        return helper(mod)\n"),
    ("b.py", "class Base:\n    pass\n\ndef helper(x):\n    return x\n\ndef go():\n    return list(map(helper, [1]))\n\ndef mk():\n    return Base()\n"),
    ("c.py", "def other():\n    return 1\n"),
    ("e.go", "package e\n\ntype Inner struct{}\n\ntype Outer struct {\n\tInner\n}\n"),
    ("m.rb", "module Mix\nend\n\nclass K\n  include Mix\nend\n"),
    ("lib.rs", "mod inner;\npub use crate::inner::Thing;\n\npub enum Color {\n    Red,\n    Green,\n}\n\npub trait Speak {\n    fn speak(&self);\n}\n\npub struct Dog;\n\nimpl Speak for Dog {\n    fn speak(&self) {}\n}\n\npub fn make() -> Thing {\n    Thing\n}\n"),
    ("inner.rs", "pub struct Thing;\n"),
    ("main.c", "#include \"util.h\"\nint main(void) { return util(); }\n"),
    ("util.h", "int util(void);\n"),
    ("util.c", "#include \"util.h\"\nint util(void) { return 1; }\n"),
    ("x.ts", "import { a } from './y';\nexport * from './y';\nexport async function load() {\n  const m = await import('./z');\n  return [a, m];\n}\n"),
    ("y.ts", "export const a = 1;\n"),
    ("z.ts", "export const z = 1;\n"),
];

pub(crate) fn scratch() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("graphify-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(d.join("shards"));
        let _ = store::TEST_DIR.set(d.join("shards"));
        d
    })
}

/// write `files` under a new project folder called `name` and index it; returns the folder
pub(crate) fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = scratch().join(name);
    for (p, s) in files {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, s).unwrap();
    }
    index::index(&root, true).unwrap();
    root
}

pub(crate) fn rows(root: &Path, sql: &str) -> Vec<Vec<String>> {
    let mut c = store::open_ro(&store::shard_path(root)).unwrap();
    store::select(&mut c, sql, 10_000).unwrap().rows
}

pub(crate) fn demo() -> &'static PathBuf {
    static P: OnceLock<PathBuf> = OnceLock::new();
    P.get_or_init(|| project("demo", FILES))
}

/// does the `relations` view hold (rel) from something whose name contains `src` to something whose name contains `dst`
fn has(src: &str, rel: &str, dst: &str) -> bool {
    let q = format!("SELECT src, dst FROM relations WHERE rel='{rel}'");
    rows(demo(), &q).iter().any(|r| r[0].contains(src) && r[1].contains(dst))
}

fn show(rel: &str) -> String {
    rows(demo(), &format!("SELECT src, dst FROM relations WHERE rel='{rel}'")).iter().map(|r| format!("{} -> {}", r[0], r[1])).collect::<Vec<_>>().join("; ")
}

macro_rules! kind {
    ($name:ident, $src:expr, $rel:expr, $dst:expr) => {
        #[test]
        fn $name() {
            assert!(has($src, $rel, $dst), "no {} edge {} -> {}; the view has: {}", $rel, $src, $dst, show($rel));
        }
    };
}

// kinds that were already real edges
kind!(kind_calls, "main", "calls", "util");
kind!(kind_imports, "a.py", "imports", "c.py");
kind!(kind_extends, "Child", "extends", "Base");
kind!(kind_implements, "Dog", "implements", "Speak");
kind!(kind_references, "make", "references", "Thing");
kind!(kind_instantiates, "mk", "instantiates", "Base");
kind!(kind_contains, "Child", "contains", "Child::run");

// kinds of the original that were folded into others or missing
kind!(kind_inherits, "Child", "inherits", "Base");
kind!(kind_imports_from, "a.py", "imports_from", "b.py");
kind!(kind_re_exports_rust, "lib.rs", "re_exports", "inner.rs");
kind!(kind_re_exports_ts, "x.ts", "re_exports", "y.ts");
kind!(kind_dynamic_import_ts, "x.ts", "dynamic_import", "z.ts");
kind!(kind_dynamic_import_py, "a.py", "dynamic_import", "c.py");
kind!(kind_includes, "main.c", "includes", "util.h");
kind!(kind_mixes_in, "K", "mixes_in", "Mix");
kind!(kind_embeds, "Outer", "embeds", "Inner");
kind!(kind_indirect_call, "go", "indirect_call", "helper");
kind!(kind_case_of, "Color", "case_of", "Red");
kind!(kind_method, "Child", "method", "run");
kind!(kind_defines, "a.py", "defines", "Child");
kind!(kind_rationale_for, "NOTE", "rationale_for", "Child");
kind!(kind_cites, "Child", "cites", "ADR-0011");

#[test]
fn imports_from_does_not_replace_the_plain_import() {
    // the generic kind stays so every older query on `imports` keeps its rows
    assert!(has("a.py", "imports", "b.py"));
    assert!(has("x.ts", "imports", "y.ts"));
}

/// rules that go beyond the original graphify: each must end as an edge between real nodes
const RULES: &[(&str, &str)] = &[
    ("server.js", "const app = require('express')();\nfunction listUsers(req, res) { res.send(1); }\napp.get('/users', listUsers);\nfunction boot() {\n  const port = process.env.PORT_NUMBER;\n  bus.emit('user:created', 1);\n  return config.get('server.timeout');\n}\n"),
    ("worker.js", "function onCreated() {}\nfunction start() {\n  bus.on('user:created', onCreated);\n}\n"),
    ("Dockerfile", "FROM alpine\nENV PORT_NUMBER=8080\n"),
    ("config.yaml", "server:\n  timeout: 30\n"),
    ("calc.py", "def parse_header(x):\n    return x\n"),
    ("test_calc.py", "from calc import parse_header\n\ndef test_parse_header():\n    assert parse_header('a')\n"),
    ("api.yaml", "paths:\n  /orders:\n    get:\n      operationId: listOrders\n"),
    ("orders.py", "def listOrders():\n    return []\n"),
];

fn rule(src: &str, rel: &str, dst: &str) -> bool {
    let q = format!("SELECT src, dst FROM relations WHERE rel='{rel}'");
    static P: OnceLock<PathBuf> = OnceLock::new();
    let root = P.get_or_init(|| project("rules", RULES));
    rows(root, &q).iter().any(|r| r[0].contains(src) && r[1].contains(dst))
}

#[test]
fn rule_requires_env_reaches_the_dockerfile_constant() {
    assert!(rule("boot", "requires_env", "PORT_NUMBER"));
}

#[test]
fn rule_route_is_served_by_its_handler() {
    assert!(rule("GET /users", "handles", "listUsers"));
}

#[test]
fn rule_openapi_operation_reaches_the_function() {
    assert!(rule("api.yaml", "handles", "listOrders"));
}

#[test]
fn rule_event_emitter_and_listener_meet_at_one_event() {
    assert!(rule("boot", "emits", "user:created"));
    assert!(rule("start", "listens", "user:created"));
}

#[test]
fn rule_test_points_at_its_subject() {
    assert!(rule("test_parse_header", "tests", "parse_header"));
}

#[test]
fn rule_config_key_reaches_the_yaml_section() {
    assert!(rule("boot", "reads_config", "timeout"));
}

const FIND: &[(&str, &str)] = &[
    ("one/util.py", "def run():\n    return 1\n\ndef parse_header(x):\n    return x\n\nclass ParseHeaderLine:\n    pass\n"),
    ("one/use.py", "from util import run\n\ndef main():\n    return run()\n"),
    ("two/util.py", "def run():\n    return 2\n"),
    ("two/use.py", "from util import run\n\ndef main2():\n    return run()\n"),
];

fn find(q: &str, near: Option<&str>) -> Vec<Vec<String>> {
    static P: OnceLock<PathBuf> = OnceLock::new();
    let root = P.get_or_init(|| project("findproj", FIND));
    let s = crate::tools::t_find(root.to_str(), q, None, Some(10), near).unwrap();
    s.lines().skip(1).filter(|l| !l.starts_with('(')).map(|l| l.split('\t').map(str::to_string).collect()).collect()
}

#[test]
fn find_puts_the_exact_name_first() {
    assert_eq!(find("parse_header", None)[0][2], "parse_header");
}

#[test]
fn find_reads_camel_and_snake_case_as_the_same_words() {
    let r = find("parseHeader", None);
    let names: Vec<&str> = r.iter().map(|x| x[2].as_str()).collect();
    assert!(names.contains(&"parse_header") && names.contains(&"ParseHeaderLine"), "{names:?}");
}

#[test]
fn find_near_a_file_prefers_the_symbol_that_file_uses() {
    let first = |near: &str| find("run", Some(near))[0][3].clone();
    assert!(first("one/use.py").starts_with("one/"), "{}", first("one/use.py"));
    assert!(first("two/use.py").starts_with("two/"), "{}", first("two/use.py"));
}

/// folders that never import each other: the module level of `flow` has no edge, and the view came back empty
#[test]
fn flow_json_without_focus_still_draws_a_project_of_independent_folders() {
    let files: Vec<(String, String)> = (0..8)
        .flat_map(|d| (0..9).map(move |i| (format!("pkg{d}/m{i}.py"), format!("from m{} import f{}\n\ndef f{i}():\n    return 1\n", (i + 1) % 9, (i + 1) % 9))))
        .collect();
    let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let root = project("flowmany", &refs);
    let j: serde_json::Value = serde_json::from_str(&crate::api::map(root.to_str(), Some("flow.json"), None, None).unwrap()).unwrap();
    assert!(!j["nodes"].as_array().unwrap().is_empty(), "no nodes: {j}");
    assert!(!j["edges"].as_array().unwrap().is_empty(), "no edges: {j}");
}

/// every build folder is skipped, whatever the suffix, and .gitignore still applies
#[test]
fn folders_named_target_or_target_dash_are_not_indexed() {
    let root = project(
        "skiptarget",
        &[
            ("src/a.py", "def a():\n    return 1\n"),
            ("target/t0.py", "def t0():\n    return 1\n"),
            ("target-lint/t1.py", "def t1():\n    return 1\n"),
            ("target-lint-fast/t2.py", "def t2():\n    return 1\n"),
            ("target-dev/sub/t3.py", "def t3():\n    return 1\n"),
            ("targets/keep.py", "def keep():\n    return 1\n"),
            ("targetish/keep2.py", "def keep2():\n    return 1\n"),
            ("gen/out.py", "def out():\n    return 1\n"),
            (".gitignore", "gen/\n"),
        ],
    );
    let mut got: Vec<String> = rows(&root, "SELECT path FROM files WHERE path LIKE '%.py'").into_iter().map(|r| r[0].clone()).collect();
    got.sort();
    assert_eq!(got, ["src/a.py", "targetish/keep2.py", "targets/keep.py"], "{got:?}");
}

/// several callers index the same new project at once: none may fail, and the shard is whole afterwards
#[test]
fn concurrent_first_index_calls_all_succeed() {
    let files: Vec<(String, String)> = (0..40).map(|i| (format!("d{}/f{i}.py", i % 5), format!("def f{i}():\n    return {i}\n"))).collect();
    let root = scratch().join("concurrent");
    for (p, s) in &files {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, s).unwrap();
    }
    let hs: Vec<_> = (0..4)
        .map(|_| {
            let r = root.clone();
            std::thread::spawn(move || index::index(&r, false).map(|s| s.files).map_err(|e| e.to_string()))
        })
        .collect();
    for h in hs {
        assert_eq!(h.join().unwrap(), Ok(40));
    }
    assert_eq!(rows(&root, "SELECT count(*) FROM files")[0][0], "40");
    // and a tool call after the storm works
    assert!(crate::tools::t_overview(root.to_str()).unwrap().contains("40 files"));
}

/// a caller that finds the shard being written serves the last index, or says that indexing is in progress; it never fails with a lock error
#[test]
fn a_busy_shard_is_read_as_it_is_or_reported_as_in_progress() {
    let root = project("busyshard", &[("a.py", "def a():\n    return 1\n")]);
    std::fs::write(root.join("b.py"), "def b():\n    return 2\n").unwrap();
    let held = store::lock_shard(&root, std::time::Duration::ZERO).unwrap().expect("lock is free");
    assert!(index::index_wait(&root, false, std::time::Duration::from_millis(150)).unwrap().is_none());
    std::thread::sleep(std::time::Duration::from_secs(6)); // past the 5 s freshness window
    let sh = crate::tools::open_waiting(root.to_str(), std::time::Duration::from_millis(150)).unwrap();
    // b.py is new, but the holder owns the refresh: the old index is read
    assert_eq!(crate::tools::rows(&sh.c, "SELECT count(*) FROM files", &[]).unwrap()[0][0], "1");
    drop(sh);
    drop(held);

    // never indexed and busy: a clear message, after the wait
    let fresh = scratch().join("neverindexed");
    std::fs::create_dir_all(&fresh).unwrap();
    std::fs::write(fresh.join("x.py"), "def x():\n    return 1\n").unwrap();
    let held = store::lock_shard(&fresh, std::time::Duration::ZERO).unwrap().expect("lock is free");
    let e = crate::tools::open_waiting(fresh.to_str(), std::time::Duration::from_millis(150)).err().expect("busy").to_string();
    assert!(e.contains("being indexed") && !e.contains("locked"), "{e}");
    drop(held);
    assert!(crate::tools::open_waiting(fresh.to_str(), std::time::Duration::from_millis(150)).is_ok());
}

fn fake(paths: &[&str]) -> Vec<store::Project> {
    paths.iter().map(|p| store::Project { root: PathBuf::from(p), db: PathBuf::from(format!("{p}.db")) }).collect()
}

#[test]
fn a_project_is_picked_by_name_number_or_end_of_path() {
    use crate::tools::pick_project;
    let all = fake(&["/a/mxp", "/a/mxp-core", "/b/2048"]);
    let root = |p: &str| pick_project(&all, p).unwrap().root.to_string_lossy().into_owned();
    assert_eq!(root("mxp"), "/a/mxp", "the exact last folder wins over a longer name");
    assert_eq!(root("1"), "/a/mxp", "a number is the row of `projects`");
    assert_eq!(root("2"), "/a/mxp-core");
    assert_eq!(root("2048"), "/b/2048", "a folder called like a number is a name before it is a row");
    assert_eq!(root("core"), "/a/mxp-core", "the end of a path still works");
}

#[test]
fn a_wrong_pick_lists_the_numbered_choices() {
    use crate::tools::pick_project;
    let all = fake(&["/a/mxp", "/a/mxp-core", "/c/mxp"]);
    let e = pick_project(&all, "7").unwrap_err().to_string();
    assert!(e.contains("1 mxp /a/mxp") && e.contains("3 mxp /c/mxp"), "{e}");
    let e = pick_project(&all, "mxp").unwrap_err().to_string();
    assert!(e.contains("2 matches") || e.contains("matches 2"), "two folders called mxp: {e}");
    assert!(pick_project(&all, "nope").unwrap_err().to_string().contains("2 mxp-core /a/mxp-core"));
}

#[test]
fn a_removed_project_leaves_the_list_and_its_index_is_kept() {
    let root = project("removeme-zq", &[("a.py", "def f():\n    return 1\n")]);
    let db = store::shard_path(&root);
    assert!(db.exists());
    let said = crate::tools::t_remove("removeme-zq").unwrap();
    assert!(said.contains("removed") && said.contains("not touched"), "{said}");
    assert!(!db.exists(), "the index file is gone from the data folder");
    assert!(!store::projects().iter().any(|p| p.root == root), "and from the list");
    let kept: Vec<_> = std::fs::read_dir(store::data_dir().join("removed")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("removeme-zq")).collect();
    assert!(!kept.is_empty(), "the index moved to removed/");
    assert!(root.join("a.py").exists(), "the sources are untouched");
    index::index(&root, true).unwrap();
    assert!(store::projects().iter().any(|p| p.root == root), "adding it again works");
    assert!(crate::tools::t_remove("no-such-project-zz").is_err());
}

#[test]
fn an_old_shard_without_the_secrets_table_is_listed_with_zero_not_aborting_the_process() {
    let root = project("oldshard-zq", &[("a.py", "def f():\n    return 1\n")]);
    let db = store::shard_path(&root);
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch("DROP TABLE secrets").unwrap();
    drop(c);
    let out = crate::tools::t_projects().unwrap();
    let row: Vec<&str> = out.lines().find(|l| l.starts_with(root.to_string_lossy().as_ref())).expect("the old shard is listed").split('\t').collect();
    assert_eq!(row[8], "0", "secrets column of a shard that has no such table: {row:?}");
}

#[test]
fn a_shard_that_is_not_a_database_does_not_fail_the_list_and_the_other_projects_still_answer() {
    let good = project("goodshard-zq", &[("a.py", "def f():\n    return 1\n")]);
    let bad = project("garbageshard-zq", &[("a.py", "def g():\n    return 2\n")]);
    std::fs::write(store::shard_path(&bad), "this is not a sqlite file".repeat(200)).unwrap();
    let out = crate::tools::t_projects().expect("one broken shard must not fail the whole list");
    let row = |r: &std::path::Path| out.lines().find(|l| l.starts_with(r.to_string_lossy().as_ref())).map(|l| l.split('\t').map(String::from).collect::<Vec<_>>());
    assert!(row(&good).is_some_and(|c| c[1] != "0"), "the good project keeps its counts");
    assert!(row(&bad).is_none(), "a file with no readable root cannot be listed, and it is not an error");
}

#[test]
fn projects_rows_keep_the_root_first_and_add_counts_after_the_old_columns() {
    let d = demo();
    let out = crate::tools::t_projects().unwrap();
    let head: Vec<&str> = out.lines().next().unwrap().split('\t').collect();
    assert_eq!(head[..7], ["root", "files", "nodes", "edges", "indexed", "n", "name"], "the old columns keep their place");
    assert_eq!(head[7..], ["symbols", "secrets", "at", "bytes", "commit"]);
    let row: Vec<String> = out.lines().skip(1).map(|l| l.split('\t').map(String::from).collect::<Vec<_>>()).find(|r| r[0] == d.to_string_lossy()).expect("the demo project is listed");
    assert_eq!(row.len(), 12, "{row:?}");
    let n = |i: usize| row[i].parse::<i64>().unwrap_or_else(|_| panic!("column {i} is not a number: {row:?}"));
    assert!(n(1) > 5 && n(3) > 0, "files and edges: {row:?}");
    assert!(n(7) > 0 && n(7) <= n(2), "symbols are the nodes that are not files: {row:?}");
    assert!(n(9) > 1_700_000_000, "`at` is the epoch second of the last index: {row:?}");
    assert!(n(10) > 4096, "bytes is the shard on disk: {row:?}");
    assert_eq!(n(8), 0, "the demo has no secrets");
}

#[test]
fn projects_action_picks_discover_or_a_guarded_index_and_rejects_the_rest() {
    let t = scratch().join("act-root");
    std::fs::create_dir_all(t.join("r1/.git")).unwrap();
    let out = crate::api::projects(t.to_str(), Some(true), None, Some("discover")).unwrap();
    assert!(out.contains("\tr1\tnew\t"), "{out}");
    let e = crate::api::projects(None, None, None, Some("bogus")).unwrap_err().to_string();
    assert!(e.contains("discover") && e.contains("index"), "{e}");
    let e = crate::api::projects(None, None, None, Some("index")).unwrap_err().to_string();
    assert!(e.contains("path"), "{e}");
    // remove wins over action, as before
    assert!(crate::api::projects(None, None, Some("no-such-project"), Some("discover")).is_err());
}
