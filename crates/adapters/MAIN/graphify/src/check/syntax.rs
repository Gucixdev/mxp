//! The built-in syntax rules. Each is a tree-sitter query that names the node to report `@hit`, and where the query
//! alone cannot decide, a filter that looks at the node and its neighbours. No rule needs types or a second file.
//! What the shellcheck, clippy and clang-tidy equivalents of each rule are is in `refs`, and in the README table.

use std::collections::HashMap;

use tree_sitter::Node;

use super::{Ctx, Filter, Raw, Sev, Walk};
use crate::extract::Lang::{self, *};

pub enum Body {
    Query(&'static str, Option<Filter>),
    Walk(Walk),
}

pub struct Def {
    pub id: &'static str,
    pub sev: Sev,
    pub langs: &'static [Lang],
    pub msg: &'static str,
    pub refs: &'static str,
    pub body: Body,
}

const SH: &[Lang] = &[Bash];
const CC: &[Lang] = &[C, Cpp];
const RS: &[Lang] = &[Rust];
const PY: &[Lang] = &[Python];
const JS: &[Lang] = &[Js, Ts, Tsx];
const TS: &[Lang] = &[Ts, Tsx];
const GO: &[Lang] = &[Go];
const JAVA: &[Lang] = &[Java];
const CS: &[Lang] = &[Cs];
const KT: &[Lang] = &[Kotlin];
const PHP: &[Lang] = &[Lang::Php];
const RB: &[Lang] = &[Ruby];
const LUA: &[Lang] = &[Lang::Lua];
const SWIFT: &[Lang] = &[Lang::Swift];
const ZIG: &[Lang] = &[Lang::Zig];
const DUP: &[Lang] = &[Python, Js, Ts, Tsx, Bash];
const CX: &[Lang] = &[Rust, Python, Js, Ts, Tsx, C, Cpp, Go, Java, Cs, Php, Ruby, Kotlin, Bash, Lua, Swift, Scala];

macro_rules! q {
    ($id:expr, $sev:expr, $langs:expr, $msg:expr, $refs:expr, $q:expr) => {
        Def { id: $id, sev: $sev, langs: $langs, msg: $msg, refs: $refs, body: Body::Query($q, None) }
    };
    ($id:expr, $sev:expr, $langs:expr, $msg:expr, $refs:expr, $q:expr, $f:expr) => {
        Def { id: $id, sev: $sev, langs: $langs, msg: $msg, refs: $refs, body: Body::Query($q, Some($f)) }
    };
}

pub const DEFS: &[Def] = &[
    // ---- shell ----
    q!("sh-unquoted-expansion", Sev::Warn, SH, "unquoted $var or ${...}: word splitting and globbing", "shellcheck SC2086, SC2068",
        "(command argument: [(simple_expansion) (expansion)] @hit)
         (command argument: (concatenation [(simple_expansion) (expansion)] @hit))
         (test_command [(simple_expansion) (expansion)] @hit)
         (test_command (binary_expression [(simple_expansion) (expansion)] @hit))
         (test_command (unary_expression [(simple_expansion) (expansion)] @hit))", sh_unquoted),
    q!("sh-unquoted-cmdsub", Sev::Warn, SH, "unquoted $(...) as an argument: its output is split into words", "shellcheck SC2046",
        "(command argument: (command_substitution) @hit)
         (command argument: (concatenation (command_substitution) @hit))", sh_cmdsub),
    q!("sh-backticks", Sev::Info, SH, "backtick command substitution; use $(...)", "shellcheck SC2006", "(command_substitution) @hit", sh_backtick),
    q!("sh-cd-no-exit", Sev::Warn, SH, "cd without `|| exit`: the script goes on in the wrong directory", "shellcheck SC2164",
        "(command name: (command_name (word) @n (#eq? @n \"cd\"))) @hit", sh_cd),
    q!("sh-rm-rf-var", Sev::Error, SH, "rm -r on $var/* : an empty value deletes from /", "shellcheck SC2115",
        "(command name: (command_name (word) @n (#eq? @n \"rm\"))) @hit", sh_rm_rf),
    q!("sh-test-eq", Sev::Warn, SH, "== inside [ ] is a bashism and fails in a POSIX sh script", "shellcheck SC3014",
        "(test_command) @hit", sh_test_eq),
    q!("sh-useless-cat", Sev::Info, SH, "cat file | cmd: give the file to cmd, or use <", "shellcheck SC2002",
        "(pipeline . (command name: (command_name (word) @n (#eq? @n \"cat\"))) @hit)", sh_useless_cat),
    q!("sh-for-ls", Sev::Warn, SH, "for over $(ls): breaks on spaces and newlines in names; use a glob", "shellcheck SC2045",
        "(for_statement value: (command_substitution (command name: (command_name (word) @n (#eq? @n \"ls\")))) @hit)"),
    q!("sh-read-no-r", Sev::Info, SH, "read without -r mangles backslashes", "shellcheck SC2162",
        "(command name: (command_name (word) @n (#eq? @n \"read\"))) @hit", sh_read),
    q!("sh-and-or-chain", Sev::Info, SH, "A && B || C is not if-then-else: C also runs when B fails", "shellcheck SC2015",
        "(list (list) @inner) @hit", sh_and_or),
    // ---- C and C++ ----
    q!("c-gets", Sev::Error, CC, "gets() cannot be used safely; it was removed in C11", "clang-analyzer-security.insecureAPI.gets, cert-msc24-c",
        "(call_expression function: (identifier) @f (#eq? @f \"gets\")) @hit"),
    q!("c-unsafe-string", Sev::Warn, CC, "strcpy/strcat/sprintf do not check the size of the destination", "clang-analyzer-security.insecureAPI.strcpy, bugprone-unsafe-functions",
        "(call_expression function: (identifier) @f (#any-of? @f \"strcpy\" \"strcat\" \"sprintf\" \"vsprintf\" \"stpcpy\")) @hit", c_unsafe),
    q!("c-unchecked-alloc", Sev::Warn, CC, "malloc/calloc/realloc result used without a check", "clang-analyzer-core.NullDereference (path based; this one looks at the next statements)",
        "(declaration declarator: (init_declarator declarator: (_) @v value: (call_expression function: (identifier) @f (#any-of? @f \"malloc\" \"calloc\" \"realloc\" \"strdup\" \"strndup\")))) @hit
         (expression_statement (assignment_expression left: (_) @v right: (call_expression function: (identifier) @f (#any-of? @f \"malloc\" \"calloc\" \"realloc\" \"strdup\" \"strndup\")))) @hit", c_alloc),
    q!("c-format-nonliteral", Sev::Warn, CC, "printf-style call whose format is a variable and has no arguments: a format string hole", "clang-diagnostic-format-security",
        "(call_expression function: (identifier) @f arguments: (argument_list) @a (#any-of? @f \"printf\" \"fprintf\" \"sprintf\" \"snprintf\" \"syslog\" \"dprintf\")) @hit", c_format),
    q!("c-switch-no-default", Sev::Info, CC, "switch without default", "clang-tidy bugprone-switch-missing-default-case, hicpp-multiway-paths-covered",
        "(switch_statement body: (compound_statement) @b) @hit", c_switch),
    q!("c-missing-return", Sev::Warn, CC, "function with a return type has no return statement", "clang-diagnostic-return-type",
        "(function_definition type: (_) @t declarator: (_) @d body: (compound_statement) @b) @hit", c_return),
    q!("c-assign-in-condition", Sev::Warn, CC, "assignment used as a condition: did you mean ==", "clang-diagnostic-parentheses, bugprone-assignment-in-if-condition",
        "(if_statement condition: (_ (assignment_expression) @hit))
         (while_statement condition: (_ (assignment_expression) @hit))"),
    q!("c-empty-body", Sev::Warn, CC, "if with an empty body (stray semicolon)", "clang-diagnostic-empty-body",
        "(if_statement consequence: (expression_statement) @hit)", c_empty),
    // ---- Rust ----
    q!("rs-unwrap", Sev::Warn, RS, ".unwrap() outside tests panics on None and Err", "clippy::unwrap_used (restriction, off by default)",
        "(call_expression function: (field_expression field: (field_identifier) @m (#eq? @m \"unwrap\"))) @hit", rs_not_test),
    q!("rs-expect", Sev::Info, RS, ".expect() outside tests panics on None and Err", "clippy::expect_used (restriction, off by default)",
        "(call_expression function: (field_expression field: (field_identifier) @m (#eq? @m \"expect\"))) @hit", rs_not_test),
    q!("rs-unsafe-no-safety", Sev::Warn, RS, "unsafe block with no SAFETY comment above or inside it", "clippy::undocumented_unsafe_blocks (restriction)",
        "(unsafe_block) @hit", rs_unsafe),
    q!("rs-as-narrowing", Sev::Warn, RS, "`as` to a smaller integer from a value the code shows is wider", "clippy::cast_possible_truncation (pedantic; only when the source type is visible)",
        "(type_cast_expression value: (_) @v type: (primitive_type) @t) @hit", rs_narrow),
    q!("rs-todo", Sev::Warn, RS, "todo!/unimplemented! left in the code", "clippy::todo, clippy::unimplemented (restriction)",
        "(macro_invocation macro: (identifier) @m (#any-of? @m \"todo\" \"unimplemented\")) @hit", rs_not_test),
    q!("rs-dbg", Sev::Warn, RS, "dbg! left in the code", "clippy::dbg_macro (restriction)",
        "(macro_invocation macro: (identifier) @m (#eq? @m \"dbg\")) @hit", rs_not_test),
    q!("rs-let-underscore-result", Sev::Info, RS, "`let _ =` throws away the error of a call that is known to return a Result", "clippy::let_underscore_must_use (restriction; here limited to well-known std calls)",
        "(let_declaration value: (_) @v) @hit", rs_let_underscore),
    q!("rs-needless-return", Sev::Warn, RS, "`return x;` as the last statement of a function", "clippy::needless_return (style, on by default)",
        "(function_item body: (block (expression_statement (return_expression)) @hit .))"),
    q!("rs-len-zero", Sev::Warn, RS, "len() compared with 0; use is_empty()", "clippy::len_zero (style, on by default)",
        "(binary_expression left: (call_expression function: (field_expression field: (field_identifier) @m (#eq? @m \"len\")) arguments: (arguments) @args) right: (integer_literal)) @hit", rs_len_zero),
    q!("rs-bool-comparison", Sev::Warn, RS, "comparison with true or false", "clippy::bool_comparison (complexity, on by default)",
        "(binary_expression right: (boolean_literal)) @hit
         (binary_expression left: (boolean_literal)) @hit", rs_bool_cmp),
    q!("rs-collapsible-if", Sev::Info, RS, "if inside if with nothing else: join the conditions with &&", "clippy::collapsible_if (style, on by default)",
        "(if_expression) @hit", rs_collapsible),
    // ---- Python ----
    q!("py-bare-except", Sev::Warn, PY, "bare except: also catches KeyboardInterrupt and SystemExit", "ruff E722, pylint W0702",
        "(except_clause) @hit", py_bare),
    q!("py-mutable-default", Sev::Warn, PY, "mutable default argument is shared between calls", "ruff B006, pylint W0102",
        "(default_parameter value: [(list) (dictionary) (set)] @hit)
         (typed_default_parameter value: [(list) (dictionary) (set)] @hit)"),
    q!("py-eq-none", Sev::Warn, PY, "== None; use `is None`", "ruff E711, pylint C0121",
        "(comparison_operator [\"==\" \"!=\"] (none)) @hit"),
    q!("py-eval-exec", Sev::Error, PY, "eval/exec runs a string as code", "ruff S307, S102, bandit B307",
        "(call function: (identifier) @f (#any-of? @f \"eval\" \"exec\")) @hit"),
    q!("py-is-literal", Sev::Warn, PY, "`is` against a string or number literal compares identity", "ruff F632, pylint R0123",
        "(comparison_operator [(string) (integer) (float)]) @hit", py_is_literal),
    q!("py-except-pass", Sev::Info, PY, "except block that only passes: the error vanishes", "ruff S110, SIM105, bandit B110",
        "(except_clause (block . (pass_statement) .)) @hit"),
    q!("py-shell-true", Sev::Warn, PY, "subprocess with shell=True: the command string goes through the shell", "ruff S602, bandit B602",
        "(call function: (_) @f arguments: (argument_list (keyword_argument name: (identifier) @k (#eq? @k \"shell\") value: (true)))) @hit", py_shell),
    // ---- JavaScript and TypeScript ----
    q!("js-loose-eq", Sev::Warn, JS, "== or != coerces types; use === or !==", "eslint eqeqeq (here `== null` is allowed)",
        "(binary_expression operator: [\"==\" \"!=\"]) @hit", js_loose),
    q!("js-empty-catch", Sev::Warn, JS, "empty catch block swallows the error", "eslint no-empty",
        "(catch_clause body: (statement_block) @b) @hit", js_empty_catch),
    q!("js-eval", Sev::Error, JS, "eval / new Function runs a string as code", "eslint no-eval, no-new-func",
        "(call_expression function: (identifier) @f (#eq? @f \"eval\")) @hit
         (new_expression constructor: (identifier) @f (#eq? @f \"Function\")) @hit"),
    q!("js-debugger", Sev::Warn, JS, "debugger statement left in the code", "eslint no-debugger", "(debugger_statement) @hit"),
    q!("js-cond-assign", Sev::Warn, JS, "assignment used as a condition: did you mean ===", "eslint no-cond-assign",
        "(if_statement condition: (parenthesized_expression (assignment_expression) @hit))
         (while_statement condition: (parenthesized_expression (assignment_expression) @hit))"),
    q!("ts-any", Sev::Info, TS, "explicit any switches the type checker off for that value", "typescript-eslint no-explicit-any",
        "(predefined_type) @hit", ts_any),
    q!("rs-transmute", Sev::Warn, RS, "transmute reinterprets bits with no check of size, layout or validity", "clippy::transmute_ptr_to_ref, clippy::missing_transmute_annotations, CWE-704",
        "(call_expression function: [(identifier) (scoped_identifier) (generic_function)] @f) @hit", rs_transmute),
    q!("rs-from-raw-parts", Sev::Info, RS, "from_raw_parts trusts a pointer and a length it cannot check: null, alignment, bounds and lifetime are the caller's duty", "clippy::missing_safety_doc, miri, CWE-119",
        "(call_expression function: [(identifier) (scoped_identifier)] @f) @hit", rs_raw_parts),
    // ---- Go ----
    q!("go-discarded-error", Sev::Warn, GO, "the result of a call is thrown away with `_ =`: an error goes unseen", "errcheck, staticcheck, go vet (partly)",
        "(assignment_statement left: (expression_list (identifier) @u) right: (expression_list (call_expression)) ) @hit", go_discard),
    q!("go-sql-concat", Sev::Error, GO, "SQL text built with + and passed to a query call: use placeholders", "gosec G202, CWE-89",
        "(call_expression function: (selector_expression field: (field_identifier) @m (#any-of? @m \"Query\" \"QueryRow\" \"Exec\" \"QueryContext\" \"ExecContext\" \"QueryRowContext\")) arguments: (argument_list (binary_expression) @hit))"),
    q!("go-weak-hash", Sev::Warn, GO, "md5 or sha1 is broken for anything that needs collision resistance", "gosec G401, G501, CWE-327",
        "(call_expression function: (selector_expression operand: (identifier) @p (#any-of? @p \"md5\" \"sha1\") field: (field_identifier) @f (#any-of? @f \"New\" \"Sum\"))) @hit"),
    // ---- Java ----
    q!("java-empty-catch", Sev::Warn, JAVA, "empty catch block swallows the exception", "SpotBugs DE_MIGHT_IGNORE, PMD EmptyCatchBlock, errorprone EmptyCatch",
        "(catch_clause body: (block) @hit)", empty_block),
    q!("java-string-eq", Sev::Warn, JAVA, "== compares references: a string literal on one side wants equals()", "SpotBugs ES_COMPARING_STRINGS_WITH_EQ, errorprone ReferenceEquality",
        "(binary_expression operator: [\"==\" \"!=\"] right: (string_literal)) @hit (binary_expression left: (string_literal) operator: [\"==\" \"!=\"]) @hit"),
    q!("java-sql-concat", Sev::Error, JAVA, "SQL text built with + and passed to a statement call: use PreparedStatement parameters", "SpotBugs SQL_NONCONSTANT_STRING_PASSED_TO_EXECUTE, CWE-89",
        "(method_invocation name: (identifier) @m (#any-of? @m \"executeQuery\" \"executeUpdate\" \"execute\" \"prepareStatement\" \"createQuery\" \"createNativeQuery\") arguments: (argument_list . (binary_expression) @hit))"),
    // ---- C# ----
    q!("cs-empty-catch", Sev::Warn, CS, "empty catch block swallows the exception", "CA1031, Roslyn analyzers, sonar S108",
        "(catch_clause body: (block) @hit)", empty_block),
    q!("cs-sql-concat", Sev::Error, CS, "SQL text built with + and assigned to CommandText: use parameters", "CA2100, CWE-89",
        "(assignment_expression left: (member_access_expression name: (identifier) @n (#eq? @n \"CommandText\")) right: (binary_expression) @hit)"),
    // ---- Kotlin ----
    q!("kt-not-null-assert", Sev::Info, KT, "!! throws NullPointerException where the value is null", "detekt UnsafeCallOnNullableType, ktlint",
        "(unary_expression) @hit", kt_bang),
    // ---- PHP ----
    q!("php-eval", Sev::Error, PHP, "eval and friends run text as code", "phpcs Generic.PHP.ForbiddenFunctions, psalm TaintedEval, CWE-95",
        "(function_call_expression function: (name) @f (#any-of? @f \"eval\" \"create_function\" \"assert\")) @hit"),
    q!("php-sql-concat", Sev::Error, PHP, "SQL text built by concatenation or interpolation and passed to a query call: use prepared statements", "psalm TaintedSql, CWE-89",
        "(function_call_expression function: (name) @f (#any-of? @f \"mysql_query\" \"mysqli_query\" \"pg_query\" \"sqlite_query\") arguments: (arguments (argument [(binary_expression) (encapsed_string)] @hit)))", php_dynamic),
    // ---- Ruby ----
    q!("rb-eval", Sev::Error, RB, "eval runs text as code", "rubocop Security/Eval, brakeman, CWE-95",
        "(call !receiver method: (identifier) @m (#any-of? @m \"eval\" \"instance_eval\" \"class_eval\")) @hit"),
    q!("rb-system-interp", Sev::Warn, RB, "a command string with #{...} interpolation goes through the shell", "brakeman Command Injection, CWE-78",
        "(call !receiver method: (identifier) @m (#any-of? @m \"system\" \"exec\" \"spawn\") arguments: (argument_list (string (interpolation)))) @hit"),
    // ---- Lua ----
    q!("lua-load-string", Sev::Warn, LUA, "loadstring and load run text as code", "luacheck, CWE-95",
        "(function_call name: (identifier) @n (#any-of? @n \"loadstring\" \"load\" \"dostring\")) @hit"),
    q!("lua-execute-concat", Sev::Warn, LUA, "a command built with .. goes through the shell", "CWE-78",
        "(function_call name: (dot_index_expression table: (identifier) @t (#any-of? @t \"os\" \"io\") field: (identifier) @f (#any-of? @f \"execute\" \"popen\")) arguments: (arguments (binary_expression) )) @hit"),
    // ---- Swift ----
    q!("swift-try-bang", Sev::Warn, SWIFT, "try! crashes when the call throws", "SwiftLint force_try",
        "(try_expression (try_operator) @op (#eq? @op \"try!\")) @hit"),
    q!("swift-force-unwrap", Sev::Info, SWIFT, "! crashes when the optional is nil", "SwiftLint force_unwrapping",
        "(postfix_expression operation: (bang)) @hit"),
    // ---- Zig ----
    q!("zig-ptr-cast", Sev::Info, ZIG, "@ptrCast and @alignCast are unchecked in ReleaseFast and ReleaseSmall", "zig safety docs, CWE-704",
        "(builtin_function (builtin_identifier) @b (#any-of? @b \"@ptrCast\" \"@alignCast\" \"@intFromPtr\" \"@ptrFromInt\")) @hit"),
    // ---- walks ----
    Def { id: "dup-definition", sev: Sev::Warn, langs: DUP, msg: "second definition of a function in the same scope replaces the first", refs: "ruff F811, pylint E0102, eslint no-redeclare", body: Body::Walk(dup_definition) },
    Def { id: "complex-function", sev: Sev::Info, langs: CX, msg: "function has more branches than the limit", refs: "clang-tidy readability-function-cognitive-complexity, clippy::cognitive_complexity, lizard CCN", body: Body::Walk(complexity) },
];

// ---------------------------------------------------------------------------------------------------------------------
// helpers

/// the `argument` children of a command: `child_by_field_name` gives only the first one
fn args_of<'a>(n: Node<'a>) -> Vec<Node<'a>> {
    (0..n.child_count()).filter(|i| n.field_name_for_child(*i as u32) == Some("argument")).filter_map(|i| n.child(i as u32)).collect()
}

fn kids<'a>(n: Node<'a>) -> Vec<Node<'a>> {
    let mut c = n.walk();
    n.children(&mut c).collect()
}

fn field_is(parent: Node, field: &str, n: Node) -> bool {
    parent.child_by_field_name(field).is_some_and(|c| c.id() == n.id())
}

fn ancestor_kind<'a>(n: Node<'a>, kinds: &[&str]) -> Option<Node<'a>> {
    let mut p = n.parent();
    while let Some(x) = p {
        if kinds.contains(&x.kind()) {
            return Some(x);
        }
        p = x.parent();
    }
    None
}

fn some() -> Option<String> {
    Some(String::new())
}

// ---------------------------------------------------------------------------------------------------------------------
// shell

/// `name` of `$name` or `${name}`; None for `$1`, `$@`, `${x:-y}`, `${a[@]}`
fn plain_var(t: &str) -> Option<&str> {
    let n = t.strip_prefix('$')?;
    let n = n.strip_prefix('{').and_then(|x| x.strip_suffix('}')).unwrap_or(n);
    (!n.is_empty() && !n.starts_with(|c: char| c.is_ascii_digit()) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then_some(n)
}

fn literal_safe(ctx: &Ctx, v: Node, allow_empty: bool) -> bool {
    let t = ctx.t(v);
    let plain = |s: &str| (allow_empty || !s.is_empty()) && !s.contains(|c: char| c.is_whitespace() || matches!(c, '*' | '?' | '[' | '$' | '`' | '\\'));
    match v.kind() {
        "number" | "arithmetic_expansion" => true,
        "word" => plain(t),
        "raw_string" => plain(t.trim_matches('\'')),
        "string" => plain(t.trim_matches('"')),
        "simple_expansion" => matches!(t, "$?" | "$#" | "$$"),
        "expansion" => t.starts_with("${#"),
        _ => false,
    }
}

/// shellcheck stays quiet about `$dry` when every assignment to `dry` in the script is a short literal or a number.
/// Same rule here, by name and over the whole file: an assignment from a command, a `read`, or a `for` makes it unsafe.
fn sh_var_is_literal(ctx: &Ctx, n: Node, name: &str, allow_empty: bool) -> bool {
    let mut root = n;
    while let Some(p) = root.parent() {
        root = p;
    }
    let (mut stack, mut seen) = (vec![root], 0);
    while let Some(x) = stack.pop() {
        match x.kind() {
            "variable_assignment" if x.child_by_field_name("name").is_some_and(|v| ctx.t(v) == name) => {
                seen += 1;
                if !x.child_by_field_name("value").map_or(allow_empty, |v| literal_safe(ctx, v, allow_empty)) {
                    return false;
                }
            }
            "for_statement" if x.child_by_field_name("variable").is_some_and(|v| ctx.t(v) == name) => return false,
            "command" if x.child_by_field_name("name").is_some_and(|c| matches!(ctx.t(c), "read" | "getopts" | "mapfile" | "readarray")) && ctx.t(x).split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|w| w == name) => return false,
            _ => {}
        }
        stack.extend(kids(x));
    }
    seen > 0
}

fn sh_unquoted(ctx: &Ctx, n: Node) -> Option<String> {
    let t = ctx.t(n);
    // $?, $#, $$, $!, $- are numbers or flags, ${#x} is a length: no splitting problem
    if matches!(t, "$?" | "$#" | "$$" | "$!" | "$-" | "$0") || t.starts_with("${#") {
        return None;
    }
    if let Some(tc) = ancestor_kind(n, &["test_command"])
        && ctx.t(tc).starts_with("[[")
    {
        return None;
    }
    if n.parent().is_some_and(|p| p.kind() == "string") {
        return None;
    }
    // `${flag:+--flag}` and `${arr[@]+"${arr[@]}"}` are the idioms for an optional word or a possibly empty array
    if t.contains(":+") || t.contains("[@]+") || t.contains("[*]+") {
        return None;
    }
    // as a command argument an empty value just vanishes, which is how `off=""; [ x ] && off=--offline; cmd $off` works;
    // inside `[ ]` an empty value breaks the test, so there it does not count as safe
    let as_argument = n.parent().is_some_and(|p| p.kind() == "command" || p.kind() == "concatenation");
    if plain_var(t).is_some_and(|v| sh_var_is_literal(ctx, n, v, as_argument)) {
        return None;
    }
    Some(if t == "$@" || t == "${@}" || t.starts_with("${@") || t.contains("[@]") { "use \"$@\"".into() } else { String::new() })
}

fn sh_cmdsub(ctx: &Ctx, n: Node) -> Option<String> {
    if ancestor_kind(n, &["test_command"]).is_some_and(|t| ctx.t(t).starts_with("[[")) {
        return None;
    }
    // `echo $(cmd)` prints the same text either way for one-line output, but shellcheck still reports it: so do we
    some()
}

fn sh_backtick(ctx: &Ctx, n: Node) -> Option<String> {
    ctx.t(n).starts_with('`').then(String::new)
}

/// is `set -e` (or `-o errexit`) in effect before this line: then a failing `cd` already stops the script
fn sh_errexit_before(ctx: &Ctx, n: Node) -> bool {
    ctx.text.lines().take(n.start_position().row).any(|l| {
        let l = l.trim();
        l.starts_with("set ") && (l.contains("errexit") || l.split_whitespace().any(|w| w.starts_with('-') && !w.starts_with("--") && w[1..].chars().all(|c| c.is_ascii_alphabetic()) && w.contains('e')))
    })
}

fn sh_cd(ctx: &Ctx, n: Node) -> Option<String> {
    if sh_errexit_before(ctx, n) {
        return None;
    }
    let p = n.parent()?;
    match p.kind() {
        "list" => {
            // `cd x && ...` and `cd x || ...`: the operator consumes the status. `... && cd x` as the last element does not.
            let next = n.next_sibling()?;
            if matches!(next.kind(), "&&" | "||") { None } else { some() }
        }
        "negated_command" | "pipeline" => None,
        "if_statement" | "while_statement" | "elif_clause" => if field_is(p, "condition", n) { None } else { some() },
        _ => some(),
    }
}

fn sh_rm_rf(ctx: &Ctx, n: Node) -> Option<String> {
    let args: Vec<&str> = args_of(n).into_iter().map(|c| ctx.t(c)).collect();
    let recursive = args.iter().any(|a| (a.starts_with('-') && !a.starts_with("--") && a[1..].chars().any(|c| c == 'r' || c == 'R')) || *a == "--recursive");
    if !recursive {
        return None;
    }
    for a in args.iter().filter(|a| !a.starts_with('-')) {
        let a = a.trim_start_matches('"');
        if a.starts_with('$') && !a.contains(":?") && a.contains('*') {
            return some();
        }
    }
    None
}

fn sh_test_eq(ctx: &Ctx, n: Node) -> Option<String> {
    let t = ctx.t(n);
    if !t.starts_with("[ ") || !t.contains(" == ") {
        return None;
    }
    let first = ctx.text.lines().next().unwrap_or("");
    let posix = first.starts_with("#!") && (first.ends_with("/sh") || first.ends_with(" sh") || first.ends_with("/dash") || first.ends_with("/ash"));
    posix.then(String::new)
}

fn sh_useless_cat(ctx: &Ctx, n: Node) -> Option<String> {
    let args: Vec<&str> = args_of(n).into_iter().map(|c| ctx.t(c)).collect();
    (args.len() == 1 && !args[0].starts_with('-')).then(String::new)
}

fn sh_and_or(ctx: &Ctx, n: Node) -> Option<String> {
    let outer = kids(n);
    let inner = *outer.first()?;
    if outer.get(1).map(|o| ctx.t(*o)) != Some("||") || inner.kind() != "list" {
        return None;
    }
    let parts = kids(inner);
    if parts.get(1).map(|o| ctx.t(*o)) != Some("&&") {
        return None;
    }
    // shellcheck stays quiet when B is a test or an assignment (it cannot fail by accident), when B leaves the script
    // or never fails, and when C itself leaves: `[ a ] && [ b ] || die`, `a && b || return 1`
    let b = parts.get(2)?;
    let c = outer.get(2)?;
    let name = |x: &Node| x.child_by_field_name("name").map(|c| ctx.t(c)).unwrap_or("").to_string();
    if matches!(b.kind(), "test_command" | "variable_assignment" | "negated_command") || matches!(c.kind(), "test_command") {
        return None;
    }
    let leaves = |x: &Node| matches!(name(x).as_str(), "return" | "exit" | "continue" | "break" | "die" | "fail" | "usage" | "fatal" | "abort" | "err" | "error");
    // C that only prints (`... || echo "none"`) is a fallback message, which shellcheck leaves alone as well
    let prints = |x: &Node| matches!(name(x).as_str(), "echo" | "printf");
    (!matches!(name(b).as_str(), "true" | ":") && !leaves(b) && !leaves(c) && !prints(c)).then(String::new)
}

fn sh_read(ctx: &Ctx, n: Node) -> Option<String> {
    let has_r = args_of(n).into_iter().any(|c| {
        let t = ctx.t(c);
        t.starts_with('-') && !t.starts_with("--") && t[1..].contains('r')
    });
    (!has_r).then(String::new)
}

// ---------------------------------------------------------------------------------------------------------------------
// C and C++

fn c_format(ctx: &Ctx, n: Node) -> Option<String> {
    let f = ctx.t(n.child_by_field_name("function")?);
    let args = n.child_by_field_name("arguments")?;
    let mut c = args.walk();
    let a: Vec<Node> = args.named_children(&mut c).filter(|x| x.kind() != "comment").collect();
    let idx = match f {
        "printf" => 0,
        "fprintf" | "sprintf" | "dprintf" | "syslog" => 1,
        "snprintf" => 2,
        _ => return None,
    };
    // the format is the last argument: nothing follows it, so `%n` or `%s` in the data is read as a directive
    if a.len() != idx + 1 {
        return None;
    }
    let fmt = a[idx];
    (!matches!(fmt.kind(), "string_literal" | "concatenated_string")).then(String::new)
}

fn c_switch(_ctx: &Ctx, n: Node) -> Option<String> {
    fn has_default(n: Node) -> bool {
        for c in kids(n) {
            match c.kind() {
                "case_statement" if kids(c).first().is_some_and(|f| f.kind() == "default") => return true,
                "switch_statement" => {}
                _ => {
                    if has_default(c) {
                        return true;
                    }
                }
            }
        }
        false
    }
    let body = n.child_by_field_name("body")?;
    // a switch over an enum with every case listed is fine without default; the tree cannot tell, so only
    // switches that have a `case` of a number or character literal are reported
    let has_literal_case = kids(body).into_iter().any(|c| c.kind() == "case_statement" && c.child_by_field_name("value").is_some_and(|v| matches!(v.kind(), "number_literal" | "char_literal")));
    (!has_default(body) && has_literal_case).then(String::new)
}

/// copying a string literal is bounded by the literal; the unknown is the destination, but clang-tidy stays quiet there too
fn c_unsafe(ctx: &Ctx, n: Node) -> Option<String> {
    let name = ctx.t(n.child_by_field_name("function")?);
    if matches!(name, "strcpy" | "strcat" | "stpcpy") {
        let args: Vec<Node> = kids(n.child_by_field_name("arguments")?).into_iter().filter(|c| c.is_named()).collect();
        if args.get(1).is_some_and(|a| a.kind() == "string_literal") {
            return None;
        }
    }
    Some(String::new())
}

fn c_return(ctx: &Ctx, n: Node) -> Option<String> {
    let t = ctx.t(n.child_by_field_name("type")?);
    let decl = n.child_by_field_name("declarator")?;
    // `NAME(args) { ... }` with a macro name in the type slot parses as a definition without a function declarator
    let mut d = decl;
    while matches!(d.kind(), "pointer_declarator" | "reference_declarator" | "attributed_declarator") {
        d = d.child_by_field_name("declarator").or_else(|| kids(d).into_iter().find(|c| c.kind().ends_with("declarator")))?;
    }
    if d.kind() != "function_declarator" {
        return None;
    }
    let ptr = ctx.t(decl).contains('*') && decl.kind() == "pointer_declarator";
    if (t == "void" && !ptr) || matches!(t, "auto" | "decltype(auto)") || t.contains("noreturn") {
        return None;
    }
    let name = ctx.t(decl);
    if name.starts_with("main") || name.contains("operator") {
        return None;
    }
    let body = ctx.t(n.child_by_field_name("body")?);
    // no return anywhere, and no way the function ends otherwise: an endless loop, exit, abort, a jump, assembly
    let escapes = ["return", "while (1)", "while(1)", "for (;;)", "for(;;)", "exit(", "abort(", "longjmp", "unreachable", "asm", "__builtin_trap", "panic", "die(", "fatal", "BUG(", "throw"];
    (!escapes.iter().any(|e| body.contains(e))).then(String::new)
}

fn rs_transmute(ctx: &Ctx, n: Node) -> Option<String> {
    let f = n.child_by_field_name("function")?;
    let t = ctx.t(f);
    let last = t.split("::<").next().unwrap_or(t).rsplit("::").next().unwrap_or("");
    (last == "transmute" && !rs_in_test(ctx, n)).then(String::new)
}

fn rs_raw_parts(ctx: &Ctx, n: Node) -> Option<String> {
    let t = ctx.t(n.child_by_field_name("function")?);
    (t.ends_with("from_raw_parts") || t.ends_with("from_raw_parts_mut")).then(|| "length and pointer are not checked".to_string()).filter(|_| !rs_in_test(ctx, n))
}

/// `_ = f()` with a single blank on the left
fn go_discard(ctx: &Ctx, n: Node) -> Option<String> {
    let left = n.child_by_field_name("left")?;
    (left.named_child_count() == 1 && ctx.t(left).trim() == "_").then(String::new)
}

/// a block with no statement and no comment: a comment says the silence is on purpose
fn empty_block(_ctx: &Ctx, n: Node) -> Option<String> {
    (n.named_child_count() == 0).then(String::new)
}

fn kt_bang(ctx: &Ctx, n: Node) -> Option<String> {
    ctx.t(n).trim_end().ends_with("!!").then(String::new)
}

/// a string with a variable in it: `"..." . $x` or `"... $x"`
fn php_dynamic(ctx: &Ctx, n: Node) -> Option<String> {
    let t = ctx.t(n);
    (t.contains('$') && (n.kind() == "binary_expression" || t.contains('$'))).then(String::new)
}

fn c_empty(ctx: &Ctx, n: Node) -> Option<String> {
    (ctx.t(n).trim() == ";").then(String::new)
}

fn c_alloc(ctx: &Ctx, n: Node) -> Option<String> {
    // the variable the result is stored in
    let mut cur = n.walk();
    let mut var = None;
    let mut stack = vec![n];
    while let Some(x) = stack.pop() {
        if x.kind() == "identifier" || x.kind() == "field_expression" {
            var = Some(ctx.t(x).to_string());
            break;
        }
        for c in x.children(&mut cur).collect::<Vec<_>>().into_iter().rev() {
            if matches!(c.kind(), "init_declarator" | "pointer_declarator" | "assignment_expression" | "identifier" | "field_expression") {
                if c.kind() == "assignment_expression" || c.kind() == "init_declarator" || c.kind() == "pointer_declarator" {
                    // left side first
                    if let Some(l) = c.child_by_field_name("left").or_else(|| c.child_by_field_name("declarator")) {
                        stack.push(l);
                    }
                } else {
                    stack.push(c);
                }
            } else if c.kind() == "declaration" || c.kind() == "expression_statement" {
                stack.push(c);
            }
        }
        if stack.len() > 16 {
            break;
        }
    }
    let var = var?;
    // the statements after the allocation: a check of the variable before its first use clears it
    let mut next = n.next_sibling();
    let mut seen = 0;
    while let Some(s) = next {
        if s.kind() == "comment" {
            next = s.next_sibling();
            continue;
        }
        if seen >= 3 {
            break;
        }
        let t = ctx.t(s);
        if t.contains(&var) {
            if s.kind() == "if_statement" {
                let cond = s.child_by_field_name("condition").map(|c| ctx.t(c)).unwrap_or("");
                return if cond.contains(&var) { None } else { some() };
            }
            let low = t.to_ascii_lowercase();
            // assert(p), CHECK(p), if_unlikely, xmalloc-style helpers and `p || die()` count as a check
            if ["assert", "check", "die", "oom", "fatal", "panic", "abort", "must", "require", "verify", "expect", "nonnull", "unlikely", "?"].iter().any(|w| low.contains(w)) || t.contains("||") || t.contains("&&") {
                return None;
            }
            return some();
        }
        seen += 1;
        next = s.next_sibling();
    }
    // allocation whose value is never touched in the next statements: returned, passed on, or stored: not this rule's business
    None
}

// ---------------------------------------------------------------------------------------------------------------------
// Rust

/// is the node inside a test: a `#[test]` or `#[cfg(test)]` item above it, or a test file
fn rs_in_test(ctx: &Ctx, n: Node) -> bool {
    if ctx.test_file {
        return true;
    }
    let mut p = Some(n);
    while let Some(x) = p {
        if matches!(x.kind(), "function_item" | "mod_item" | "impl_item") {
            let mut s = x.prev_sibling();
            while let Some(a) = s {
                match a.kind() {
                    "attribute_item" => {
                        let t = ctx.t(a);
                        if t.contains("test") && !t.contains("not(test)") {
                            return true;
                        }
                    }
                    "line_comment" | "block_comment" => {}
                    _ => break,
                }
                s = a.prev_sibling();
            }
        }
        p = x.parent();
    }
    false
}

fn rs_not_test(ctx: &Ctx, n: Node) -> Option<String> {
    (!rs_in_test(ctx, n)).then(String::new)
}

fn rs_unsafe(ctx: &Ctx, n: Node) -> Option<String> {
    if rs_in_test(ctx, n) {
        return None;
    }
    let row = n.start_position().row;
    let lo = row.saturating_sub(3);
    let end = (n.end_position().row).min(row + 2);
    let near: String = ctx.text.lines().skip(lo).take(end + 1 - lo).collect::<Vec<_>>().join("\n").to_ascii_lowercase();
    (!near.contains("safety")).then(String::new)
}

fn int_bits(t: &str) -> Option<u32> {
    Some(match t {
        "u8" | "i8" => 8,
        "u16" | "i16" => 16,
        "u32" | "i32" => 32,
        "u64" | "i64" | "usize" | "isize" => 64,
        "u128" | "i128" => 128,
        _ => return None,
    })
}

/// the type a value has when the code states it: a method known to return a size, or a parameter or `let x: T`
fn rs_source_type(ctx: &Ctx, v: Node) -> Option<String> {
    match v.kind() {
        "parenthesized_expression" => rs_source_type(ctx, v.named_child(0)?),
        "call_expression" => {
            let f = v.child_by_field_name("function")?;
            if f.kind() != "field_expression" {
                return None;
            }
            match ctx.t(f.child_by_field_name("field")?) {
                "len" | "count" | "capacity" => Some("usize".into()),
                "as_secs" => Some("u64".into()),
                "as_millis" | "as_micros" | "as_nanos" => Some("u128".into()),
                _ => None,
            }
        }
        "identifier" => {
            let name = ctx.t(v);
            let f = ancestor_kind(v, &["function_item"])?;
            let mut stack = vec![f];
            while let Some(x) = stack.pop() {
                let hit = match x.kind() {
                    "parameter" => x.child_by_field_name("pattern").filter(|p| ctx.t(*p) == name).and_then(|_| x.child_by_field_name("type")),
                    "let_declaration" => x.child_by_field_name("pattern").filter(|p| ctx.t(*p) == name).and_then(|_| x.child_by_field_name("type")),
                    _ => None,
                };
                if let Some(t) = hit {
                    return Some(ctx.t(t).to_string());
                }
                // do not look into other functions
                for c in kids(x) {
                    if c.kind() != "function_item" || c.id() == f.id() {
                        stack.push(c);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn rs_narrow(ctx: &Ctx, n: Node) -> Option<String> {
    if rs_in_test(ctx, n) {
        return None;
    }
    let target = ctx.t(n.child_by_field_name("type")?);
    let to = int_bits(target)?;
    let src = rs_source_type(ctx, n.child_by_field_name("value")?)?;
    let from = int_bits(&src)?;
    (to < from).then(|| format!("{src} as {target}"))
}

fn rs_let_underscore(ctx: &Ctx, n: Node) -> Option<String> {
    let t = ctx.t(n);
    let rest = t.strip_prefix("let")?.trim_start();
    if !rest.starts_with('_') || rest[1..].trim_start().starts_with(|c: char| c.is_alphanumeric() || c == '_') {
        return None;
    }
    if rs_in_test(ctx, n) {
        return None;
    }
    let v = n.child_by_field_name("value")?;
    let v = if v.kind() == "await_expression" { v.named_child(0)? } else { v };
    const FALLIBLE: &[&str] = &[
        "send", "try_send", "write_all", "write", "flush", "read_to_string", "read_to_end", "shutdown", "sync_all", "set_len", "remove_file", "remove_dir", "remove_dir_all", "create_dir", "create_dir_all", "rename", "copy", "write_fmt", "join", "set_permissions", "kill", "wait", "persist",
    ];
    match v.kind() {
        // `let _ = write!(string, ..)` is the usual way to ignore an error that cannot happen, so macros are not reported
        "call_expression" => {
            let f = v.child_by_field_name("function")?;
            let name = match f.kind() {
                "field_expression" => ctx.t(f.child_by_field_name("field")?),
                "scoped_identifier" => ctx.t(f.child_by_field_name("name")?),
                _ => return None,
            };
            FALLIBLE.contains(&name).then(|| format!("{name}()"))
        }
        _ => None,
    }
}

fn rs_len_zero(ctx: &Ctx, n: Node) -> Option<String> {
    let args = n.child_by_field_name("left")?.child_by_field_name("arguments")?;
    if ctx.t(args).trim() != "()" {
        return None;
    }
    let op = ctx.t(n.child_by_field_name("operator")?);
    let lit = ctx.t(n.child_by_field_name("right")?);
    let bad = matches!((op, lit), ("==", "0") | ("!=", "0") | (">", "0") | (">=", "1") | ("<", "1"));
    (bad && !rs_in_test(ctx, n)).then(String::new)
}

/// is the expression a bool by its shape: `!x`, a comparison, `&&`/`||`, a literal, or a call named like a predicate.
/// A plain identifier or an index (`v["ok"] == true` on a JSON value) could be anything, so those are left alone.
fn rs_is_bool_shape(ctx: &Ctx, e: Node) -> bool {
    match e.kind() {
        "boolean_literal" => true,
        "unary_expression" => ctx.t(e).starts_with('!'),
        "parenthesized_expression" => e.named_child(0).is_some_and(|c| rs_is_bool_shape(ctx, c)),
        "binary_expression" => e.child_by_field_name("operator").is_some_and(|o| matches!(ctx.t(o), "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||")),
        "macro_invocation" => e.child_by_field_name("macro").is_some_and(|m| ctx.t(m) == "matches"),
        "call_expression" => {
            let name = e.child_by_field_name("function").map(|f| if f.kind() == "field_expression" { f.child_by_field_name("field").map(|x| ctx.t(x)).unwrap_or("") } else { ctx.t(f) }).unwrap_or("");
            let name = name.rsplit("::").next().unwrap_or(name);
            name.starts_with("is_") || name.starts_with("has_") || matches!(name, "contains" | "contains_key" | "starts_with" | "ends_with" | "eq" | "ne" | "any" | "all" | "exists")
        }
        _ => false,
    }
}

fn rs_bool_cmp(ctx: &Ctx, n: Node) -> Option<String> {
    let op = ctx.t(n.child_by_field_name("operator")?);
    if !matches!(op, "==" | "!=") || rs_in_test(ctx, n) {
        return None;
    }
    let (l, r) = (n.child_by_field_name("left")?, n.child_by_field_name("right")?);
    let other = if l.kind() == "boolean_literal" { r } else { l };
    (other.kind() != "boolean_literal" && rs_is_bool_shape(ctx, other)).then(String::new)
}

fn rs_collapsible(ctx: &Ctx, n: Node) -> Option<String> {
    // outer: no else, no `let` in the condition (if-let chains are a language edition away); body holds only an inner if
    if n.child_by_field_name("alternative").is_some() {
        return None;
    }
    let cond = n.child_by_field_name("condition")?;
    if ctx.t(cond).contains("let ") {
        return None;
    }
    let body = n.child_by_field_name("consequence")?;
    let mut c = body.walk();
    let stmts: Vec<Node> = body.named_children(&mut c).filter(|x| !matches!(x.kind(), "line_comment" | "block_comment")).collect();
    if stmts.len() != 1 {
        return None;
    }
    let inner = if stmts[0].kind() == "expression_statement" { stmts[0].named_child(0)? } else { stmts[0] };
    if inner.kind() != "if_expression" || inner.child_by_field_name("alternative").is_some() || ctx.t(inner.child_by_field_name("condition")?).contains("let ") {
        return None;
    }
    // the outer if must not be the else-if of another if, and a comment between them means the author separated them on purpose
    (!ctx.t(body).contains("//")).then(String::new)
}

// ---------------------------------------------------------------------------------------------------------------------
// Python

fn py_bare(_ctx: &Ctx, n: Node) -> Option<String> {
    // `except:` has the block as its only named child; `except E:` has the type first
    (n.named_child(0).is_some_and(|c| c.kind() == "block")).then(String::new)
}

fn py_is_literal(ctx: &Ctx, n: Node) -> Option<String> {
    let has_is = kids(n).iter().any(|c| !c.is_named() && ctx.t(*c).starts_with("is"));
    if !has_is {
        return None;
    }
    // `x is "a"` is wrong; `"a" is x` as well. A string used as a type annotation or docstring is not a comparison.
    let lit = kids(n).into_iter().any(|c| matches!(c.kind(), "string" | "integer" | "float"));
    lit.then(String::new)
}

fn py_shell(ctx: &Ctx, n: Node) -> Option<String> {
    let f = ctx.t(n.child_by_field_name("function")?);
    let name = f.rsplit('.').next().unwrap_or(f);
    let module_ok = f.starts_with("subprocess.") || f == "Popen" || f == "check_output" || f == "check_call";
    (module_ok && matches!(name, "run" | "call" | "check_call" | "check_output" | "Popen")).then(String::new)
}

// ---------------------------------------------------------------------------------------------------------------------
// JavaScript, TypeScript

fn js_loose(ctx: &Ctx, n: Node) -> Option<String> {
    let (l, r) = (n.child_by_field_name("left")?, n.child_by_field_name("right")?);
    let is_null = |x: Node| matches!(x.kind(), "null") || ctx.t(x) == "undefined";
    let typeof_cmp = |a: Node, b: Node| a.kind() == "unary_expression" && ctx.t(a).starts_with("typeof") && b.kind() == "string";
    if is_null(l) || is_null(r) || typeof_cmp(l, r) || typeof_cmp(r, l) {
        return None;
    }
    some()
}

fn js_empty_catch(_ctx: &Ctx, n: Node) -> Option<String> {
    let b = n.child_by_field_name("body")?;
    // a comment inside the braces says the author meant it
    (b.named_child_count() == 0).then(String::new)
}

fn ts_any(ctx: &Ctx, n: Node) -> Option<String> {
    (ctx.t(n) == "any").then(String::new)
}

// ---------------------------------------------------------------------------------------------------------------------
// walks

fn name_of(ctx: &Ctx, n: Node) -> String {
    if let Some(x) = n.child_by_field_name("name") {
        return ctx.t(x).to_string();
    }
    // C and C++: the name is inside the declarator
    let mut d = n.child_by_field_name("declarator");
    while let Some(x) = d {
        match x.kind() {
            "identifier" | "field_identifier" | "qualified_identifier" | "destructor_name" | "operator_name" => return ctx.t(x).to_string(),
            _ => d = x.child_by_field_name("declarator").or_else(|| x.named_child(0)),
        }
    }
    String::new()
}

fn dup_definition(ctx: &Ctx, root: Node, out: &mut Vec<Raw>) {
    let (fn_kind, containers): (&str, &[&str]) = match ctx.lang {
        Python => ("function_definition", &["module", "block"]),
        Bash => ("function_definition", &["program"]),
        _ => ("function_declaration", &["program"]),
    };
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        let mut c = n.walk();
        let children: Vec<Node> = n.named_children(&mut c).collect();
        if containers.contains(&n.kind()) {
            let mut seen: HashMap<String, u32> = HashMap::new();
            for ch in &children {
                if ch.kind() != fn_kind {
                    continue;
                }
                let name = name_of(ctx, *ch);
                if name.is_empty() {
                    continue;
                }
                let line = ch.start_position().row as u32 + 1;
                match seen.get(&name) {
                    Some(first) => out.push(Raw { line, text: name.clone(), note: format!("first at line {first}"), ..Raw::default() }),
                    None => {
                        seen.insert(name, line);
                    }
                }
            }
        }
        stack.extend(children);
    }
}

const FN_KINDS: &[&str] = &["function_item", "function_definition", "function_declaration", "method_declaration", "method_definition", "constructor_declaration", "method", "singleton_method", "function", "fun_declaration"];

fn branch_kind(k: &str) -> bool {
    matches!(
        k,
        "if_statement" | "if_expression" | "elif_clause" | "else_if_clause" | "for_statement" | "for_in_statement" | "for_expression" | "foreach_statement" | "enhanced_for_statement" | "while_statement" | "while_expression" | "do_statement" | "loop_expression" | "case_statement" | "switch_case" | "case_clause" | "match_arm" | "catch_clause" | "except_clause" | "conditional_expression" | "ternary_expression" | "case_item" | "when_entry" | "if" | "elsif" | "when" | "for" | "while" | "rescue" | "switch_label" | "expression_case" | "type_case" | "communication_case" | "switch_block_label"
    )
}

fn complexity(ctx: &Ctx, root: Node, out: &mut Vec<Raw>) {
    let mut funcs = vec![root];
    let mut found: Vec<Node> = Vec::new();
    // every named function, nested ones included
    while let Some(n) = funcs.pop() {
        if FN_KINDS.contains(&n.kind()) && !name_of(ctx, n).is_empty() {
            found.push(n);
        }
        funcs.extend(kids(n));
    }
    for f in found {
        let mut score = 1u32;
        let mut stack: Vec<Node> = kids(f);
        while let Some(n) = stack.pop() {
            if FN_KINDS.contains(&n.kind()) || n.kind() == "arrow_function" || n.kind() == "lambda" || n.kind() == "closure_expression" {
                continue;
            }
            let k = n.kind();
            // an arm that only yields a literal or a name is a table row (`A => "a"`), not a decision
            let table_row = k == "match_arm" && n.child_by_field_name("value").is_some_and(|v| matches!(v.kind(), "string_literal" | "integer_literal" | "float_literal" | "boolean_literal" | "char_literal" | "identifier" | "scoped_identifier" | "unit_expression" | "negative_literal"));
            if table_row {
                // not counted
            } else if branch_kind(k) {
                score += 1;
            } else if matches!(k, "binary_expression" | "boolean_operator" | "logical_expression") && kids(n).iter().any(|c| !c.is_named() && matches!(ctx.t(*c), "&&" | "||" | "and" | "or" | "??")) {
                score += 1;
            }
            stack.extend(kids(n));
        }
        if score > ctx.limits.max_complexity {
            out.push(Raw { line: f.start_position().row as u32 + 1, text: name_of(ctx, f), note: format!("complexity {score}"), ..Raw::default() });
        }
    }
}
