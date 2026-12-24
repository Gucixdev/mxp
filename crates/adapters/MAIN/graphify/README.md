# graphify

A map of your code. The model asks "who calls this?" and gets three lines back instead of reading ten files. It also
runs a small set of static checks from the same parse, with no other program installed.

**For everyone.** When an AI assistant works on a project it has to find things: where a function lives, what breaks if
it changes, how two files are connected. Without help it reads files until it finds out, and every file read costs
time and money. graphify reads the project once, remembers the pieces and the links between them in a small database,
and answers those questions from the database. Nothing leaves your machine.

**For engineers.** Tree-sitter parses 84 languages into symbols and edges (calls, imports, extends, implements,
references, type use) and stores them in one SQLite file per project. Seven tools query it, or you write one read-only
SQL `SELECT`. `map view=check` reports 93 rules (pattern rules for shell, C and C++, Rust, Python, JS and TS, Go, Java, C#, Kotlin,
PHP, Ruby, Lua, Swift and Zig; graph rules; and flow analyses for integer ranges, memory state and taint in C, C++ and
Rust) and your own rules from `.graphify/rules.toml`.

## Tools

| Tool | What it does |
|---|---|
| `find` | symbols by name, ranked (`q`, `kind`, `near`, `n`) |
| `show` | source and members of a symbol, or the outline of a file (`target`, `n`) |
| `links` | who uses a target and what breaks if it changes; `dir=out` for what it uses; `to=` for the chain between two |
| `map` | project views: `overview`, `arch`, `flow`, `report`, `god`, `surprising`, `questions`, `env`, `diagram`, `secrets`, `check` |
| `sql` | one read-only `SELECT`; empty `q` prints the schema |
| `history` | commits that touched a target, the target at an older commit, or what changed between two |
| `projects` | list indexed projects with a number and a name (any tool's `project` takes the number, the name or a path), `path` indexes a folder (others index on first use), `remove` takes one off the list: its index moves to `removed/` in the data folder, nothing is deleted; `action=discover` lists the git repositories under the configured roots that have no graph (`path` replaces the roots, `force` walks again), `action=index path=...` indexes one of them unless it is over the size cap (see Projects page) |

The tool list the model has to read is 3997 bytes (a test caps it at 4000). Values of secrets are masked in every
tool. The first call of a project indexes it; later calls only reparse files that changed. Files without an extension
whose first line is a `#!` line (sh, bash, python, node, ruby, perl, lua) are indexed as well.

`sql` cuts its answer at about 6000 characters (`n` caps the rows, 40 by default). `chars` moves that cut, up to 160000;
it costs 97 bytes of the tool list. Behind the MXP gateway a text answer over its inline limit (24 KB by default) is
moved to a file, so keep `chars` under that.

**Hidden view.** `map view=graph.json` is not in the tool schema; the dashboard uses it. It returns the symbol graph as
`{project, focus, total{nodes,edges}, cut{nodes,edges}, communities[{id,name,files}], nodes[{id,name,kind,file,line,
end_line,community,degree}], edges[{s,t,kind,conf}]}`. `focus` is a folder prefix, a file path, a symbol name or a node
id (omit it for the whole project); `n` is the node limit (default 400, at most 1500), `depth` the hops around the
focus (default 1, at most 2), `kinds` a comma list (default `fn,method,struct,class,trait,enum,module`). `depth` and
`kinds` are accepted but left out of the schema. Nodes are ranked by their number of links and cut to `n`; the focus
always stays. At most 6000 edges. An unknown focus is a one-line error. Over MCP the JSON is in `structuredContent`
and the text is one line, because the gateway cuts long text. From a shell: `graphify map graph.json src/arch.rs 200 depth=2`.

## check

`map view=check` (shell: `graphify check -p PROJECT [focus] [n]`) runs the rules below on the files in the index and
prints findings grouped by rule. Everything comes from the syntax tree of each file and from the graph already in the
index. It runs no external program and uses no network.

```
map view=check                       warn and error findings, 5 hits per rule
map view=check focus=src/net         only that file or folder
map view=check focus=info n=20       info findings, 20 hits per rule
map view=check focus=rs-unwrap       one rule, every severity
map view=check focus=rules           the rule table (id, severity, origin, languages, what it corresponds to)
map view=check focus=all             every severity
map view=check focus=int             flow analysis: integer ranges (overflow, truncation, shifts, division, index)
map view=check focus=mem             flow analysis: use after free, double free, leak, null, uninitialised, buffer copy
map view=check focus=taint           flow analysis: outside input reaching a command, SQL text, path, format, size or eval
map view=check focus=maybe           the low-confidence flow findings too
map view=check focus=#1a2b3c4d       the trace of one finding
```

A real run on this repository (`graphify check -p . crates/mxp-core error`, from the repo root):

```
72 findings in 14 files, 50 rules (warn and error)
rs-unwrap	warn	68	.unwrap() outside tests panics on None and Err
  crates/mxp-core/src/audit.rs:32 #5ee14a84  self.file.lock().unwrap()
  crates/mxp-core/src/bin/mxp.rs:12 #bf21beaf  hub.catalog.read().unwrap()
  crates/mxp-core/src/child.rs:76 #3f04d869  self.kill.lock().unwrap()
  crates/mxp-core/src/child.rs:167 #b1a90650  self.meta.lock().unwrap()
  crates/mxp-core/src/child.rs:172 #d9f116cf  self.meta.lock().unwrap()
  ... 63 more (n=20 shows more, or focus=rs-unwrap for this rule only)
rs-as-narrowing	warn	4	`as` to a smaller integer from a value the code shows is wider
  crates/mxp-core/src/child.rs:425 #fbbbe0be  t0.elapsed().as_millis() as u64  [u128 as u64]
  crates/mxp-core/src/child.rs:478 #ab1e092a  t0.elapsed().as_millis() as u64  [u128 as u64]
  crates/mxp-core/src/hub.rs:345 #2d0296fe  t0.elapsed().as_millis() as u64  [u128 as u64]
  crates/mxp-core/src/hub.rs:622 #b9f0f6f4  d.as_millis() as i64  [u128 as i64]
70 info findings hidden (focus=info)
```

Each finding is `file:line #id  text`. The id is 8 hex digits from the rule, the file, the text of the hit and how many
identical hits came before it in the file, so it survives edits elsewhere in the file. A clean result says
`clean: N files, M rules`. The default severity filter is warn and above; `info` rules are hidden until asked for.
`map view=check.json` returns the same data as JSON (`files`, `rules`, `counts`, `findings[{id, rule, sev, file, line,
text, note, msg}]`, `warnings`) for the dashboard.

Speed of the 50 pattern and graph rules alone, index already built: 0.76 s for this repository (109 files), 0.6 s for 24 C files, 0.9 s for a
folder of 47 files that holds 40 shell scripts. The machine was under load.

### Flow analyses: `int`, `mem`, `taint`

On top of the pattern rules there is a small abstract interpreter. It lowers each function of a C, C++ or Rust file
from the tree-sitter tree into a control-flow graph (`src/check/flow/`) and runs a worklist fixpoint over it. It is a
`may` analysis: it reports what the code allows on some path, with a confidence and a trace, and it is not a proof.

| Language | Pattern rules | int | mem | taint |
|---|---|---|---|---|
| C, C++ | yes | yes | yes | yes |
| Rust | yes | yes | libc-style `malloc`/`free` in `unsafe` only; no borrow or ownership model | yes |
| Go, Java, C#, Kotlin, PHP, Ruby, Lua, Swift, Zig | yes (a few rules each) | no | no | no |
| Python, JS, TS, shell | yes | no | no | `py-eval-exec`, `js-eval`, `py-shell-true` only, as patterns |

Go, Java, C#, Kotlin, PHP, Ruby, Lua, Swift and Zig have no control-flow lowering yet. Their rules are patterns on the
syntax tree, so they do not follow a value from a source to a sink.

**What each value carries.** An integer interval (widened at loop heads, clamped at 2^62) with the declared width and
signedness; a set of memory states for pointers (null, heap, stack, static, uninitialised, other); an allocation token
(live, freed, escaped); and a taint mask (outside text, outside number, which parameter it came from). A branch such as
`if (n < 10)` narrows the interval on each side. `min`, `max`, `clamp`, `saturating_*`, `wrapping_*`, `checked_*`,
`try_from`, `abs_diff` and `rem_euclid` are modelled as bounded, so they are not reported.

**Function summaries.** Each function gets a summary: which parameters it frees, whether it returns allocated or
possibly null memory, which parameters reach a sink, what taint its result carries, whether it never returns and the
range of its result. Call sites use the summary of a function found in the same file or through the call-graph edges of
the index. Outside C the lookup is strict (same file, `Type::name` through the `impl` type, or a call-graph edge) so
that `Db::open` is not confused with `File::open`.

**Rules** (all have `origin flow`; see `map view=check focus=rules`):

| Family | Rule | Reports |
|---|---|---|
| int | int-overflow, int-underflow | `+ - * ++ -- <<=` whose interval leaves the type; unsigned wrap; signed overflow in C is undefined behaviour; in Rust a panic in debug and a wrap in release |
| int | int-trunc, int-sign | narrowing, and signed to unsigned conversion, of a value whose interval does not fit; also implicit conversions on assignment in C |
| int | int-shift | shift count that can be negative or at least the width |
| int | div-zero | `/` or `%` where the divisor interval contains 0 and the divisor is not known to be non-zero |
| int | int-size-wrap | a value that may have wrapped is used as an allocation size, copy length or index |
| int | idx-oob, idx-unchecked | constant or ranged index outside an array of known size; index from outside with no upper bound |
| mem | mem-uaf, mem-double-free, mem-free-nonheap | use after `free`; second `free`; `free` of a stack, static or non-heap address |
| mem | mem-leak | allocated memory neither freed nor handed on before a return |
| mem | mem-null-deref | dereference of an allocator or null-returning result with no check |
| mem | mem-uninit, mem-stack-escape | use of an uninitialised local; return of the address of a local |
| mem | mem-overflow | copy into a buffer of known size from a length or string that can be larger |
| taint | taint-command, taint-sql, taint-path, taint-format, taint-size, taint-eval | outside input reaching `system`/`popen`/`exec`, a SQL string built by formatting, a path used to open a file, a format string, an allocation or copy size, `eval` |

**Confidence.** `certain`: every value on the path is outside the range. `likely`: part of the range is outside and the
operands are constrained by a branch or come from outside input. `maybe`: the operand is unconstrained (a parameter, a
value of unknown origin); these are hidden in the default view and shown with `focus=maybe`, `int`, `mem` or `taint`.
`focus=#id` prints the short trace, for example:

```
#f17fe0e8 int-overflow cwe190_size_alloc_mul_bad.c:11  n * 4000000000u
confidence: likely
10: n in [0,4294967295]  11: n * 4000000000u in [0,inf] > u32 max
```

**Sources** are `getenv`, `gets`/`fgets`/`getline`/`fread`, `read`/`recv`/`recvfrom`/`readlink`, `scanf`, `getchar`; Rust
`std::env::var`/`args`/`current_dir`, `read_line`, `read_to_string`, `fs::read`; and a few Go calls (`os.Getenv`,
`FormValue`, `Query::Get`) that are used only when Go lowering exists (it does not yet). **Sanitisers** are the calls named
in `sanitizer()` in `src/check/flow/facts.rs`: `basename`, `realpath`, `canonicalize`, `escapeshellarg`, `shlex::quote`,
`mysql_real_escape_string`, `htmlspecialchars` and names starting with `sanitize`, `escape`, `validate` or
`shell_quote`. A number parsed from text (`atoi`, `strtol`, `parse`, `from_str_radix`) is no longer outside text for the
command, SQL, path and format sinks, but stays an outside number for the size and index rules. The length of a value
(`.len()`) is not outside input. A syntax error in the function, more than 20000 syntax nodes or 3000 blocks,
more than 400,000 block-by-variable cells or 400 ms of analysis skips the function and is named as `! flow: skipped file:line fn name (reason)`
in the warnings; the run goes on.

**Limits.** These are the cases that cost real misses or noise in the measurement below.

- No relation between two variables. `if (k > buf.len()) return; buf.len() - k` is reported (false positive,
  `rust/cwe191_sub_len_good.rs`); `v.push(x); v.len() - 1` and `while !s.is_char_boundary(h) { h -= 1 }` are reported
  although `len() >= 1` and index 0 is always a boundary.
- A guard on a call result is not a guard on the later call: `if n.count() >= 2 { n.count() as u32 - 1 }` is reported.
- A loop accumulator `s += i` is `maybe`, not `likely`: widening loses the bound, so it needs `focus=maybe`
  (`rust/cwe190_loop_acc_bad.rs` is the one missed fixture).
- Pointer aliasing is limited to simple copies (`q = p`). No heap shape: a freed list node reached through another
  node is found only when the walk is a plain `n = n->next` loop. Fields are not tracked as separate cells.
- Rust: no types beyond what is written (`let x: u32`, signatures, struct fields, literal suffixes); a value from a
  closure parameter or a destructured tuple has no known width. Ownership and borrowing are not modelled, so `mem`
  rules say nothing about safe Rust.
- Environment variables and command-line arguments count as outside input, so `taint-path` reports tools that open a path
  given on their own command line. On this repository 33 of the 35 `likely` taint findings are of this kind.
- Name-based summaries in C: two functions of one name in different files are told apart by file, then by call edge, then
  by line; a function pointer call has no summary.
- Loops are widened after a few rounds, not unrolled; arrays of structs and 2-D arrays are treated as one buffer size.

This analysis does not prove anything. It does not do path-sensitive symbolic execution or solve constraints, so it does
not replace the clang static analyzer, `gcc -fanalyzer` or CBMC where they apply, and it is not a formal verifier.

### Rules and what they correspond to

"Corresponds to" names the check in another tool that looks for the same pattern. It does not mean the same
results; see the measured comparison below.

| Rule | Sev | Looks for | shellcheck / clippy / clang-tidy / ruff / eslint |
|---|---|---|---|
| sh-unquoted-expansion | warn | unquoted `$var` as a command argument or in `[ ]` | shellcheck SC2086, SC2068 |
| sh-unquoted-cmdsub | warn | unquoted `$(...)` argument | SC2046 |
| sh-backticks | info | `` `cmd` `` | SC2006 |
| sh-cd-no-exit | warn | `cd` with no `\|\| exit`, in a script without `set -e` | SC2164 |
| sh-rm-rf-var | error | `rm -r $var/*` without `:?` | SC2115 |
| sh-test-eq | warn | `==` in `[ ]` of a POSIX sh script | SC3014 |
| sh-useless-cat | info | `cat f \| cmd` | SC2002 |
| sh-for-ls | warn | `for x in $(ls)` | SC2045 |
| sh-read-no-r | info | `read` without `-r` | SC2162 |
| sh-and-or-chain | info | `A && B \|\| C` | SC2015 |
| c-gets | error | `gets()` | clang-analyzer-security.insecureAPI.gets |
| c-unsafe-string | warn | `strcpy/strcat/sprintf` (not with a string literal source) | insecureAPI.strcpy, bugprone-unsafe-functions |
| c-unchecked-alloc | warn | `malloc`/`calloc`/`realloc`/`strdup` result used before any check | clang-analyzer-core.NullDereference |
| c-format-nonliteral | warn | `printf(var)` with no further arguments | clang-diagnostic-format-security |
| c-switch-no-default | info | `switch` on literal cases with no `default` | bugprone-switch-missing-default-case |
| c-missing-return | warn | non-void function with no `return` anywhere | clang-diagnostic-return-type |
| c-assign-in-condition | warn | `if (a = b)` | -Wparentheses, bugprone-assignment-in-if-condition |
| c-empty-body | warn | `if (x);` | -Wempty-body |
| rs-unwrap | warn | `.unwrap()` outside tests | clippy::unwrap_used |
| rs-expect | info | `.expect()` outside tests | clippy::expect_used |
| rs-unsafe-no-safety | warn | `unsafe` block with no `SAFETY` comment | clippy::undocumented_unsafe_blocks |
| rs-as-narrowing | warn | `as` to a smaller integer when the source type is visible | clippy::cast_possible_truncation |
| rs-todo | warn | `todo!`, `unimplemented!` | clippy::todo, unimplemented |
| rs-dbg | warn | `dbg!` | clippy::dbg_macro |
| rs-let-underscore-result | info | `let _ =` on a known fallible std call | clippy::let_underscore_must_use |
| rs-needless-return | warn | `return x;` as the last statement | clippy::needless_return |
| rs-len-zero | warn | `.len() == 0` | clippy::len_zero |
| rs-bool-comparison | warn | `x == true` where x is plainly a bool | clippy::bool_comparison |
| rs-collapsible-if | info | `if a { if b { .. } }` with no `else` and no `let` | clippy::collapsible_if |
| rs-transmute | warn | `transmute` outside tests | clippy::transmute_ptr_to_ptr, missing_transmute_annotations |
| rs-from-raw-parts | info | `slice::from_raw_parts(_mut)` outside tests | clippy::missing_safety_doc, miri |
| go-discarded-error | warn | `_ = f()` | errcheck, staticcheck |
| go-sql-concat | error | `db.Query("..." + x)` and the Exec forms | gosec G202 |
| go-weak-hash | warn | `md5.New`, `sha1.Sum` | gosec G401, G501 |
| java-empty-catch | warn | `catch (E e) { }` | SpotBugs DE_MIGHT_IGNORE, PMD EmptyCatchBlock |
| java-string-eq | warn | `==` against a string literal | SpotBugs ES_COMPARING_STRINGS_WITH_EQ |
| java-sql-concat | error | `executeQuery("..." + x)` and the update, prepare and create forms | SpotBugs SQL_NONCONSTANT_STRING_PASSED_TO_EXECUTE |
| cs-empty-catch | warn | `catch (E e) { }` | CA1031, sonar S108 |
| cs-sql-concat | error | `cmd.CommandText = "..." + x` | CA2100 |
| kt-not-null-assert | info | `x!!` | detekt UnsafeCallOnNullableType |
| php-eval | error | `eval`, `create_function`, `assert` | phpcs ForbiddenFunctions, psalm TaintedEval |
| php-sql-concat | error | `mysql_query("..." . $x)` and the mysqli, pg and sqlite forms | psalm TaintedSql |
| rb-eval | error | `eval`, `instance_eval`, `class_eval` without a receiver | rubocop Security/Eval |
| rb-system-interp | warn | `system("ls #{x}")`, `exec`, `spawn` | brakeman Command Injection |
| lua-load-string | warn | `loadstring`, `load`, `dostring` | luacheck |
| lua-execute-concat | warn | `os.execute("ls " .. x)`, `io.popen` | CWE-78 |
| swift-try-bang | warn | `try!` | SwiftLint force_try |
| swift-force-unwrap | info | `x!` | SwiftLint force_unwrapping |
| zig-ptr-cast | info | `@ptrCast`, `@alignCast`, `@intFromPtr`, `@ptrFromInt` | Zig safety docs |
| py-bare-except | warn | `except:` | ruff E722 |
| py-mutable-default | warn | `def f(x=[])` | ruff B006 |
| py-eq-none | warn | `== None` | ruff E711 |
| py-eval-exec | error | `eval(` / `exec(` | ruff S307, S102 |
| py-is-literal | warn | `x is "a"`, `x is 3` | ruff F632 |
| py-except-pass | info | `except ...: pass` | ruff S110 |
| py-shell-true | warn | `subprocess...(shell=True)` | ruff S602 |
| js-loose-eq | warn | `==`, `!=` (not against `null`, `undefined`, `typeof`) | eslint eqeqeq |
| js-empty-catch | warn | `catch {}` | eslint no-empty |
| js-eval | error | `eval`, `new Function` | eslint no-eval |
| js-debugger | warn | `debugger` | eslint no-debugger |
| js-cond-assign | warn | `if (a = b)` | eslint no-cond-assign |
| ts-any | info | `: any` | typescript-eslint no-explicit-any |
| dup-definition | warn | same function defined twice in one scope (python, js/ts, shell) | ruff F811, eslint no-redeclare |
| complex-function | info | more than 30 branch points | clippy::cognitive_complexity, clang-tidy readability-function-cognitive-complexity |
| unused-private | warn | private function nothing calls or names | rustc dead_code, clang -Wunused-function, shellcheck SC2329 |
| import-cycle | warn | files that import each other in a circle (python, js, ts) | pylint R0401, eslint import/no-cycle |
| unresolved-import | warn | relative import or `mod x;` pointing at a missing file | rustc E0583, tsc TS2307 |
| unresolved-include | info | `#include "x.h"` found nowhere in the project | clangd pp_file_not_found |
| long-function | info | more than 150 lines | clang-tidy readability-function-size |
| untested-public | info | public function no test reaches within 4 calls | coverage tools, by graph reachability |

A flat `match` whose arms only yield a literal or a name does not count towards `complex-function`. Rust test code
(`#[cfg(test)]`, `#[test]`, files under `tests/`) is exempt from the Rust rules. `unused-private` skips Rust names that
start with `_`, items under `#[allow(dead_code)]`, and functions whose name is built at run time (`"vm_$cmd"`).

### Silencing and tuning

- In code: `// graphify-ignore: rs-unwrap, rs-expect` on the line or the line above (`graphify-ignore` alone silences
  every rule there). In shell, an existing `# shellcheck disable=SC2086` also silences the rules that correspond to
  SC2086.
- A hit inside a region the grammar could not parse (an `ERROR` node) is dropped, not guessed. The output says how many
  files have syntax errors.

### Your own rules

`.graphify/rules.toml` in the project, and `~/.config/graphify/rules.toml` for all projects (the project file wins on
the same id). A rule is a tree-sitter query whose `@hit` capture marks the finding, or a `deny_call` list.

```toml
disable = ["rs-unwrap", "untested-public"]   # built-in ids to switch off

[severity]
rs-todo = "error"                            # change a built-in's severity

[limits]
max_fn_lines = 200
max_complexity = 40

[[rule]]
id = "no-println"
language = "rust"                            # a name or a list: ["c", "cpp"]
query = '(macro_invocation macro: (identifier) @m (#eq? @m "println")) @hit'
message = "use tracing, not println"
severity = "warn"                            # error | warn | info, default warn

[[rule]]
id = "no-system"
language = ["c", "cpp"]
deny_call = ["system", "popen"]
message = "run programs with exec*, not a shell"
```

`deny_call` entries: `name` is a plain call, `.name` a method call (cpp, rust, python, js, ts, go), `a.b` or `a::b` a
qualified call, `name!` a Rust macro. A problem in a rule is reported once as `.graphify/rules.toml:LINE: what is wrong;
rule skipped` and that rule is skipped. A TOML syntax error skips the whole file; the other rules still run. A rule id
equal to a built-in id is refused. Files over 256 KB are ignored.

### Measured against the real tools

Run on 2026-12-24 with shellcheck 0.11.0, cargo clippy from this repo's toolchain, and the installed clang-tidy. Lines
are `file:line` pairs; "shared" means both tools report the same line.

**Shell**, on 40 bash scripts (13 of them make tree-sitter-bash report parse errors on valid code):

| | shellcheck | graphify | shared |
|---|---|---|---|
| SC2086 unquoted variable / sh-unquoted-expansion | 23 | 4 | 3 |
| SC2015 `A && B \|\| C` / sh-and-or-chain | 49 | 4 | 3 |
| SC2329 unused function / unused-private | 17 | 0 | 0 |
| SC2016, SC2012, SC2317, SC2013, SC2001, SC1091 | 39 | no such rule | 0 |
| All findings | 129 (7.5 s) | 8 in the rules above | 6 |

graphify finds 6 of the 72 lines shellcheck reports for SC2086 and SC2015. It is not a replacement for shellcheck on
shell. Two causes. First, hits inside parse-error regions are dropped on purpose: with that filter off, the same
rule reported 202 unquoted variables where shellcheck reported 23, and the ones I read were false (`"$@"` inside
quotes, plain assignments). Second, shellcheck follows data flow: it knows `dry=0` makes `$dry` safe, or that `set -e`
makes a failing `cd` stop the script. graphify imitates three of those cases (a variable only ever assigned a literal
or a number, `${x:+--flag}` and `${a[@]+"${a[@]}"}`, `set -e` before a `cd`), by name across the file, not by scope.
Of the 8 graphify hits, 2 are not in shellcheck's list. One is `$d` in a function with a local `d=0`, reported because
another function assigns `d` from a variable: the check works by name, so that is a false positive.

**Rust**, on this repository (`cargo clippy --workspace` with the matching lints turned on; 108 files):

| Rule / clippy lint | graphify | clippy | shared |
|---|---|---|---|
| rs-unwrap / unwrap_used | 105 | 108 | 104 |
| rs-expect / expect_used | 1 | 1 | 1 |
| rs-unsafe-no-safety / undocumented_unsafe_blocks | 7 | 7 | 7 |
| rs-as-narrowing / cast_possible_truncation | 24 | 99 | 24 |
| rs-let-underscore-result / let_underscore_must_use | 35 | 99 | 31 |
| rs-collapsible-if / collapsible_if | 0 | 26 | 0 |
| complex-function (over 30) / cognitive_complexity (over 25) | 51 | 15 | 15 |
| long-function (over 150) / too_many_lines (over 100) | 11 | 18 | 10 |

The `gitlab` crate was being edited between the clippy run and the graphify run, so the 1 `unwrap` and 4 `let _ =` lines
graphify reports there, and the 1 `long-function` in a `.js` file, are not comparable. Without them graphify has no extra hits. For unwrap, expect and unsafe, graphify has 112 of the 116 lines clippy
reports; the other 4 are inside macro arguments (`writeln!`, `bail!`, `json!`), which graphify does not parse. clippy
knows types: for `as` it reports 99 casts and graphify only the 24 where the source type shows in the same expression
or a nearby `let`. `rs-collapsible-if` misses all 26: in edition 2024 clippy joins `if a { if let .. }` with a let
chain, and graphify handles plain boolean conditions only. Branch counts are not the same measure as clippy's
cognitive complexity, so only "shared" says something there: every function clippy flags is also flagged here. The
repo has no `todo!`, `dbg!`, `return x;` or `len() == 0` that either tool reports, so those four rules are tested on
fixtures only.

**C**, on 14 `.c` files of a C project (fzf): clang-tidy took 28.9 s, graphify 0.6 s. `bugprone-switch-missing-default-case`
reports 3 switches and `c-switch-no-default` 2: it only looks at switches with literal `case` labels, so the one on
enum names is missed. clang-tidy's `insecureAPI.strcpy` reports 0; graphify reported 1 (`strcpy(o->scheme, "default")`)
until strcpy of a string literal was exempted, now 0. `clang-analyzer-core.NullDereference` reports 1 (it follows
paths); graphify reports none, because `c-unchecked-alloc` does not follow paths. clang-tidy's
`insecureAPI.DeprecatedOrUnsafeBufferHandling` reports 62 times on `snprintf`, `memcpy` and `memset` (a C11 Annex K
advice); graphify has no rule for that on purpose.

**Python and JS/TS** were not measured: ruff and eslint are not installed here. Those rules have fixtures only.

**False positives**, from reading a random sample of 20 findings (fixed seed, taken from this repo and the shell folder,
all rules except `untested-public`): 17 were right, 1 was right but deliberate (`let _ = w.send(..)` on a channel whose
receiver may be gone, an info rule), 2 were wrong, a 10 percent rate. The 2 were a flat `match` with dozens of arms counted as
complexity 85, and `list_build $rr` where `rr` is empty or `-r`. Both are fixed and have fixtures. Reading unfiltered
output during development found more noise that is also fixed and tested: `c-missing-return` reported 69 functions
that a macro (`S(name) { ... }`) defines, `rs-let-underscore-result` reported dozens of `write!` calls into a `String`, and
`rs-bool-comparison` reported `json["ok"] == true`.

### Flow analyses measured

**Corpus.** `src/check/corpus/` holds 189 small fixtures in Juliet style, written for this crate: 140 C files (64 bad, 76
good) and 49 Rust files (24 bad, 25 good). A bad file carries `// expect: rule-id`; its good twin has the check, the
bound or the fix. The test `corpus_recall_and_false_positives` runs the engine on each file alone and fails if any
bad file is missed or any good file is flagged (it allowed one of each before the precision pass below). A file counts as found when the expected rule fires with
confidence `likely` or `certain`; a `maybe` finding does not count. Before the engine existed the same test found 0 of 65
bad fixtures (the count of the first corpus version), the red state that came first.

| CWE | Topic | bad | found | good | false positives |
|---|---|---|---|---|---|
| 120 | copy without size check | 3 | 3 | 3 | 0 |
| 121, 122, 125 | stack and heap buffer, read after end | 8 | 8 | 8 | 0 |
| 129 | index from outside | 3 | 3 | 3 | 0 |
| 134 | format string | 3 | 3 | 3 | 0 |
| 190 | overflow | 10 | 10 | 10 | 0 |
| 191 | underflow | 6 | 6 | 6 | 0 |
| 195, 197 | sign, truncation | 10 | 10 | 11 | 0 |
| 22 | path | 3 | 3 | 3 | 0 |
| 369 | divide by zero | 6 | 6 | 6 | 0 |
| 401 | leak | 5 | 5 | 5 | 0 |
| 415 | double free | 4 | 4 | 4 | 0 |
| 416 | use after free | 5 | 5 | 5 | 0 |
| 457 | uninitialised | 3 | 3 | 4 | 0 |
| 476 | null dereference | 6 | 6 | 7 | 0 |
| 562, 590 | return of stack address, free of non-heap | 3 | 3 | 3 | 0 |
| 78 | command injection | 4 | 4 | 4 | 0 |
| 787, 789 | out-of-bounds write, size from outside | 3 | 3 | 3 | 0 |
| 89 | SQL injection | 3 | 3 | 3 | 0 |
| total | | 88 | 88 | 101 | 0 |

By language: C 64 of 64 found, 0 of 76 good flagged; Rust 24 of 24 found, 0 of 25 good flagged. Before the precision pass: Rust 22 of 23 found, 1 of 23 good flagged, 86 of 87 and 1 of 97 over both. The Rust fixtures cover
`+ - *` on parsed values, loop accumulators, `as` truncation and sign change (with `try_from` as the good twin), index
from outside and out of constant bounds, division and `%` by a parsed value, `from_raw_parts` with an outside length,
`libc::malloc`/`free` use after free, double free, leak and null, `Command::new("sh")` with a formatted string, SQL by
`format!`, a path from `env::args`, and `Vec::with_capacity` from an outside number. The bad fixture that was missed before the precision pass,
`cwe190_loop_acc_bad.rs` (`s += i` on a `u8` in a loop, then only `maybe`), is found since counted loops are iterated
late with exact values; the false positive, `cwe191_sub_len_good.rs` (the check `k > buf.len()` relates two variables),
is gone since the engine keeps `a <= b` relations between two variables. These fixtures were written together with
the engine, so the numbers say that the cases it was built for work, not what recall is on code it has not seen.

**On this repository** (408 files in the index, 2026-12-24, `--release` with fat LTO, index built, the CLI process, not the
daemon). The corpus files are part of the index and give the `mem` findings and most of the `certain` ones, so the
counts below leave `/corpus/` out.

| Focus | Findings in the repository code | Of which likely or certain |
|---|---|---|
| int | 87 (int-overflow 45, int-underflow 24, int-trunc 11, idx-oob 3, int-sign 3, int-shift 1) | 0 (3 before the precision pass) |
| mem | 0 | 0 |
| taint | 35 (taint-path 33, taint-command 2) | 35 (37 before) |

Time and memory of `graphify check -p . [focus] 400`, five runs: 1.2 to 1.5 s wall (2.8 s once after the index
changed), 140 to 160 MB peak resident, 5.6 to 6.4 s of CPU on several cores, with `maybe` findings included. Indexing the 34 files
that had changed took 8.4 s. Under the 3 s and 300 MB I aimed at; the daemon
(`serve`) was not measured, only the CLI.

Examples with traces (`focus=#id`):

```
#f17fe0e8 int-overflow cwe190_size_alloc_mul_bad.c:11   n * 4000000000u        likely
10: n in [0,4294967295]  11: n * 4000000000u in [0,inf] > u32 max
#19ba1531 mem-uaf       cwe416_uaf_write_bad.c:13       p[0] = 'x'              certain
10: allocated  12: freed  13: used
#1ebf51dc mem-leak      cwe401_leak_error_path_bad.c:10 malloc() at line 10     certain
10: malloc() allocates  13: returns without freeing
#64cbd3d6 mem-overflow  cwe120_memcpy_tainted_len_bad.c:12  memcpy(dst, src, n)  likely
11: n in [0,4294967295]  12: memcpy() copies up to 4294967295 bytes into a buffer of 16 bytes
```

The `exp + 1` finding in `external/src/sys/mod.rs` that this README showed here before the precision pass is a
`maybe` now: the exponent comes from a parsed string and nothing bounds it, so it was never a `likely` case.

**Hand check of 30 findings** on the repository code (4 `likely` int, the 2 non-path `taint` findings, 6 random
`taint-path`, 18 random `maybe` int, fixed seed). 8 true, 8 false, 14 unclear. "True" means the finding describes real
behaviour of the code, not that it is a bug: the 6 `taint-path` hits that I read take a path from an environment variable,
an argument or the project directory, which is what those programs are for. "Unclear" is `i as u32 + 1` and `x.count() as u32`, which
overflow only with more than 4 Gi lines or items. The 8 false ones:

- `h -= 1` in `while !text.is_char_boundary(h)` (two files, reported `likely`): index 0 is always a boundary.
- `out.syms.len() - 1` after a `push`, and `self.cfg.blks.len() - 1` after `len() > limit`: a relation between a length and a count.
- `named_child_count() as u32 - 1` inside `if named_child_count() >= 2`: the guard is on a call result.
- `db.search(&q, ..)` as `taint-sql`: the SQL text is made of constants and `?`, the values are bound; the taint came
  through the function's summary into a `format!` that only holds placeholders.
- Two more were fixed after this reading and are gone from the final run: `g[(d + 6) % 7]` (a Rust index is a usize, the
  negative half of the interval came from a lost type) and `Vec::with_capacity(p.syms.len())` (a length is bounded by the
  memory that holds it).

So, at the time of that reading, the `likely` tier on real Rust code was not precise: of its 4 int findings 3 were false (the precision pass below followed). The `maybe` tier is a list of
places where an unconstrained value feeds arithmetic, and is useful as a review list, not as a defect list.

**Precision pass** (2026-12-24, `likely` and `certain` hits on three real projects, before and after; tests written red
first, then fixed at the cause, no suppression list). Projects: this repository (Rust, all crates, 408 files), finedesktop
(Rust, 464 files) and the NetworkManager `libnm-core-impl` directory (C, 72 files, plus its `tests/`). Each run is
`graphify check -p DIR int|mem|taint 20000`, release build, index built; "before" is the binary built before the pass.

| Project | likely+certain before | after | removed after reading the code | moved or new |
|---|---|---|---|---|
| this repository | 42 (0 certain) | 35 (0 certain) | 4 false (`exp + 1`, two `h -= 1`, one `taint-sql`), 4 in test code | 1 moved line (the file changed), 1 new `taint-command` (not traced) |
| finedesktop | 42 (2 certain) | 31 (0 certain) | 4 false (2 leaks, 2 truncations), 11 in test code (7 read, 4 not), 1 `HashMap::remove` taken for `fs::remove_file` | 5 new `taint-path` lines (not traced) |
| NetworkManager libnm-core-impl | 66 (35 certain) | 8 (0 certain) | 58, of them 15 in `tests/`; the others are the six classes below | none |

Read by me, in the code: this repository 7 of the 35 remaining and the 8 removed; finedesktop 4 of the 31 remaining (the
`int` and `int-size-wrap` ones) and 14 of the 17 removed lines; NetworkManager 8 of the 8 remaining and between 25 and 35
of the 58 removed (two readings that overlap in a way I did not track), every one of them false. Not read: the other
remaining `taint-path` lines of this repository (28) and finedesktop (27); they have the same shape in the trace (text
from outside reaches a file call), but I did not check each source. Classification of what is left:

| Project | true | false | unclear |
|---|---|---|---|
| this repository, 35 | 35 flows into a path or command; the 7 I read start at `env`, `args` or a home directory and none is a defect, that is what those tools do | 0 found | 0 |
| finedesktop, 31 | 27 path flows of the same shape (unread), 3 `int-overflow` on `x * font.w` where the width comes from a font file (a corrupt font could overflow it) | 0 found | 1 `int-size-wrap` (`buf.len() - self.len` for `read`: the invariant `len <= buf.len()` is not visible) |
| NetworkManager, 8 | 0 | 8: two loops over `priv->options_idx_cache` that the same function checked for NULL a few lines before, one `b ? b_priv->x : NULL` (a pointer and the flag it was made from), one `a_gendata ? a : b`, three counts taken through a helper call or inside a macro argument (`n = a ? a->len : 0` as `NM_CMP_DIRECT(n, ..)`), one `ranges_a` through `nm_g_ptr_array_len()` | 0 |

No real defect was found by the three runs in the code I read; the true or unclear lines above are inputs reaching sinks,
not bugs. So there is no true positive to count in the `likely` tier of these projects, and the table says how many of
its hits were false, not how many true defects it finds. What it keeps is recall on the corpus (88 of 88).

Root causes fixed (each has a test in `src/check/flow/precision.rs`, 36 tests, and two corpus fixtures where it fits):

1. Test code is not analysed: paths with `test`, `tests`, `_test.`, `_tests.`, `.spec.` and Rust `#[cfg(test)]` modules.
2. A relation between two variables is kept (`a <= b` from a guard, `k > buf.len()`), and for pointers a relation
   "this count is not 0, so that pointer is not NULL" (`n = p ? p->len : 0; if (n > 0) p->..`), also through a copy of the count.
3. Loop counters: an exact interval is used only outside loops or in a loop that counts from one constant to another
   (`for i in 0..8`); such loops get a second, late-widened pass, which finds the `u8` accumulator that was only `maybe`.
4. Out-parameters: a pointer given as `&x`, `(void *) &x` or through a callee of the same file that writes it is
   initialised afterwards; `GError **` out-parameters and arrays whose size is a macro are not read as uninitialised.
5. Assertion macros: `g_return_if_fail`, `g_return_val_if_fail`, `g_assert`, `assert` are guards, and
   `g_return_*_reached`, `g_assert_not_reached` end the path. An upper-case call that takes a pointer (`NM_CMP_SELF(a, b)`)
   may test it inside the macro, so a pointer that is NULL on some paths loses that state there; a pointer that is
   NULL for certain keeps it.
6. Rust: tuple results (`(String, Vec<String>)` where only one part was text from outside) carry a
   `part` taint and are `maybe` at sinks; a closure or function pointer named like a sink (`let exec = |p| ..`) is not
   the library call; `HashMap::remove`, `Vec::truncate` are not file calls; a sum that only may have wrapped does not
   make the following `as u8` a `likely` truncation; `x.len()` is a variable that a guard and a later subtraction share;
   element types of slices, arrays and `Vec<u8>` are known.

Two things were demoted, not made exact. A tuple result of a project function keeps its outside taint only as `maybe`
at the sink, so a real flow through a `(String, X)` return is now reported at a lower tier. The count that `read`
returns is still an outside number, so `buf.len() - self.len` after `self.len += n` stays a `likely` finding in
finedesktop (`qlogin.rs:864`).

Tests: 119 passed, 0 failed, 2 ignored before; 158 passed, 0 failed, 2 ignored after (39 new, 36 of them in
`precision.rs`; the corpus test now demands 88 of 88 and 0 of 101). Time for the three checks of the table, same machine, same build profile:
this repository 5.4 s before and 5.0 s after, finedesktop 2.6 s and 2.4 s, NetworkManager 4.3 s and 4.1 s. The five dead-code
warnings in `src/check/flow` are gone (`Op::sym`, `Fam::Other`, the `lang` field and parameter, `B::at`, `rule_index`). The
tool-list size test is untouched (no tool field was added).

**Compared with clippy on the same Rust code** (clippy 0.1.100, `cargo clippy --offline`, restriction lints
`arithmetic_side_effects`, `indexing_slicing`, `cast_possible_truncation`, `cast_sign_loss`, `cast_possible_wrap`, counted
per file and line; graphify at all tiers including `maybe`, and at `likely` or `certain` only):

| Class | project | clippy lines | graphify all tiers | both | only graphify | only clippy | graphify likely+certain |
|---|---|---|---|---|---|---|---|
| arithmetic overflow or underflow | this repository | 682 | 69 | 69 | 0 | 613 | 0 |
| arithmetic overflow or underflow | finedesktop | 1001 | 101 | 100 | 1 | 901 | 3 |
| indexing | this repository | 723 | 3 | 3 | 0 | 720 | 0 |
| indexing | finedesktop | 421 | 9 | 7 | 2 | 414 | 0 |
| narrowing cast | this repository | 126 | 11 | 11 | 0 | 115 | 0 |
| narrowing cast | finedesktop | 258 | 25 | 19 | 6 | 239 | 0 |
| sign change | this repository | 47 | 3 | 3 | 0 | 44 | 0 |
| sign change | finedesktop | 452 | 6 | 6 | 0 | 446 | 0 |

The restriction lints fire on every operation of the class, so graphify's `maybe` list is almost a subset of clippy's
and its `likely` list is a handful of lines out of hundreds; what the table shows is how selective each is, not which is
right. The few "only graphify" lines are casts and indexes that clippy does not flag, such as a macro expansion or an
`as` that clippy treats as lossless. clippy has no memory-state, use-after-free, leak, uninitialised or taint rules, so
`mem` and `taint` have no counterpart. clippy's default lints found one thing in this crate: an `x & 0` term in
`src/check/flow/eng.rs` (`erasing_op`, a deny-by-default error), which was dead code and is now removed. Not run: clippy on C
(none exists), `cargo clippy --all-targets` for finedesktop (not needed for the comparison), and the daemon.

**Compared with the tools on this machine** (clang 23.1.5, gcc 16.2.1, clang-tidy, clippy 0.1.100, go 1.27.4), on the same
corpus files, counted per file (a tool "found" a bad file when it printed any warning from the checks named, not
necessarily the right defect). The fixtures are mine and aimed at what graphify models, so this favours graphify.

| Tool, C corpus (64 bad, 74 good) | bad files with a warning | good files with a warning |
|---|---|---|
| graphify (int, mem, taint) | 64 | 0 |
| `clang --analyze` | 23 | 0 |
| `gcc -fanalyzer` | 13 | 0 |
| clang plus gcc analyzers together | 25 | 0 |
| `clang -Wall -Wextra -Wconversion -Wsign-conversion -Warray-bounds -Wformat-security` | 15 | 7 |
| `clang-tidy` clang-analyzer, bugprone and cert checks | 50 | 24 |

Overlap with the two analyzers: 25 bad files found by both graphify and an analyzer, 39 by graphify only, 0 by an analyzer
only. The 39 are mostly integer cases (190, 191, 195, 197, 369, 129, 121), taint (78, 89, 22, 134) and constant-size
buffer copies; the analyzers found the memory-state cases (401, 415, 416, 457, 476) that graphify also finds. clang-tidy
flags 24 good files because `bugprone-` and `cert-` checks fire on the call, not on the defect, so its number says little.

| Tool, Rust corpus (23 bad, 23 good) | bad files with a warning | good files with a warning |
|---|---|---|
| graphify | 22 | 1 |
| `clippy -W arithmetic_side_effects, cast_possible_truncation, cast_sign_loss, cast_possible_wrap, indexing_slicing, unwrap_used, missing_safety_doc, mem_forget` plus rustc `arithmetic_overflow`, `unconditional_panic` | 22 | 23 |

clippy's restriction lints fire on every `+` and every index, in the good file too, so they cannot say which one is wrong;
graphify reports the one whose interval leaves the range. rustc's own `arithmetic_overflow` and `unconditional_panic`
lints, which catch constant cases, were counted in the same column.

| Go (one file, 5 patterns) | found |
|---|---|
| graphify: `_ = os.Remove`, `db.Query("..." + name)`, `md5.New()` | 3 |
| `go vet` | 1 (`Printf("%d", s)` with a string, which graphify has no rule for) |

graphify does not report `n, _ := strconv.Atoi(s)` (the blank in a two-value assignment).

**What it now does and does not do.** graphify finds, with a confidence and a short trace, the defects of the kinds in
the corpus table in C, C++ and Rust, without a compiler, a build or a compile database, in about a second for a
repository of 400 files. It replaces a first pass of `clang --analyze`/`gcc -fanalyzer` for the memory-state cases and
adds integer, size and taint cases they do not look for. It does not replace them where a path through several branches
or a relation between variables decides the answer: it does not do path-sensitive symbolic execution, it does not solve
constraints, and it does not prove the absence of a defect, so it does not replace CBMC or Frama-C (neither is installed
here; cppcheck, infer, semgrep, codeql, ruff and eslint are not installed either and were not compared). It does not
replace clippy for lints or the borrow checker for Rust memory safety, `go vet` for Go, or shellcheck for shell.

### What it does not do

It reads syntax and the graph. It does not have:

- **Types.** No type inference, so no "this value may be None", no overload or trait resolution, no borrow checking.
  `rs-as-narrowing` works only when the source type is written next to the cast.
- **Flow analysis outside C, C++ and Rust.** The flow analyses above cover those three languages only. Go, Java, C#,
  Kotlin, Python, JS/TS and the rest have pattern rules, no data flow. Shell rules cover the three fixed cases above,
  by name.
- **Relations through a call or a macro argument.** `n = a ? a->len : 0` followed by `if (n > 0) a->x` is understood when
  nothing unknown sits between the two; a helper call (`n = len_of(a)`), a function-like macro in between, or a pointer
  made as `b_priv = b ? f(b) : NULL` is not, and the NULL dereference after it is reported `likely` although it is false.
- **Macro expansion.** A call inside `println!(..)` or a C macro body is not parsed as a call; a macro that defines a
  function looks like a function with no return type.
- **Cross-file inference** of the kind clangd does (headers, templates, compile flags). `unresolved-include` only checks
  that a quoted header exists somewhere in the project.
- **Unresolved calls.** There is no rule for "this call has no definition": without builtin tables for every language it
  was noisier than useful.
- **The compiler's own checks** (unused variable, unused import, unreachable code, lifetimes). `unused-private` covers
  whole functions only.
- **A complete shell grammar.** tree-sitter-bash reports a parse error on 13 of 40 scripts in the sample, mostly around
  here-documents and long `&&` chains. Findings inside those regions are not reported, so a broken region looks clean.

So graphify is a fast first pass that needs no installation and gives the dashboard a list to link to. Keep
shellcheck, clippy and clang-tidy for what they check.

## Good to know

- **Honest limits.** No type inference and no macro expansion. A call with several candidates is marked `local`,
  `unique` or `ambiguous` in `links`, so you can see how sure the graph is.
- **Against the Python graphify** (safishamsi/graphify): it reads code and text structure only; documents go to
  `markitdown`.
- **`map view=flow`** shows folders as nodes for a project of more than 45 files. When no two folders use each other that
  view has no edge at all (it came back empty); it then draws files, the 90 strongest links.
- **Data.** One shard per project in `~/.local/share/mxp/graph` (override: `MXP_GRAPH_DIR`).
- **What is indexed.** The walk follows `.gitignore` (also in a folder that is not a git work tree) and skips `.git`,
  `node_modules`, `__pycache__`, `.venv`, `venv`, `graphify-out`, `.cache`, `dist`, `vendor`, `third_party`, every folder
  called `target` and every folder whose name starts with `target-` (`target-lint`, `target-dev`, ...). A folder called
  `targets` or `targetish` is indexed.
- **Several callers at once.** One process at a time writes a shard (a lock file next to it, `NAME.db.lock`; the OS
  drops it if the process dies). A second `index` waits up to ten minutes, then refreshes only what changed. A tool call
  on a project that was indexed before does not wait: it reads the index as it is. On a project that was never indexed
  it waits 25 s and then answers "is being indexed by another call and is not ready yet". Before this, the second
  caller failed with "database is locked" within a second (3 of 4 parallel `graphify index` runs on this repository).
- **From a shell.** `graphify index|sql|overview|find|outline|trace|read|path|diagram|projects|schema|check ...`; `graphify projects discover [folder] [--force]` and `graphify projects index FOLDER` are the two actions.
- **Build and test.** `cargo test -p graphify`. Every built-in syntax rule has one fixture that must fire and one that
  must stay quiet (`check::tests`); `every_language_has_a_case` fails when a language has no test case.

## Projects page: what the server does

`projects action=discover` walks the roots and lists the git repositories (a `.git` folder or file) that have no graph.
It reads directory entries and file times only, never a file; it does not enter a repository, follow a link, enter a
hidden folder or one of `node_modules`, `target`, `target-*`, `vendor`, `build`, `out` and the ignore list; an unreadable
folder is skipped; a walk stops after 300000 folders or 30 s and says so. Output: a header `path name state touched`, one
row per repository, then one `#` line with the roots, depth, counts, folders walked and `fresh` or `cached N s old`. The
walk is cached for 10 minutes in `discover-*.json` in the data folder (one file per set of roots); the indexed state is
checked on every call, so a repository you just indexed leaves the list without a new walk.

Roots, in this order: `roots` in `~/.config/graphify/projects.toml`; `$MXP_GRAPH_ROOTS` (a colon list); the common parent
of the indexed projects when it is at least two folders deep; `~/dev`; the home folder. The file takes `roots`, `depth`
(default 6), `ignore` (names, a trailing `*` is a prefix), `cap_files` (default 20000) and `cap_mb` (default 300); a file
that does not parse is ignored. Set `roots` once for the folders you really use.

`projects action=index path=FOLDER` measures the source files an index would read (the same walk and filters as the
index) and refuses before parsing when there are more than `cap_files` or more than `cap_mb` MiB of them, with both
numbers in the message; a refused folder leaves no shard. `projects path=FOLDER` without an action is unchanged and has no cap.

`projects` rows keep their first seven columns (root first) and add `symbols secrets at bytes commit`: the nodes that are
not files, masked secret places, the epoch second of the last index, the shard size with its log files, and the commit the
index was built from. The `secrets` column stands where the roadmap asked for check findings: `check` runs the rule set
over the whole project and is not cheap enough to run for every row of a list, so it is not in the list.

Not built: remote projects (GitHub or GitLab through gitforge). `forge.forge` has no action that lists an owner's
repositories (`info|tree|log|contributors|issues|issue|prs|pr|ci|job|releases` only), a widget's `own.call` reaches only
this server's tools, and graphify has no gateway client, so the `forge.grab` of a tree into a cache folder has to be
called by something that reaches both servers (a codemode snippet) and the grabbed folder then indexed with
`projects action=index`. The cache cap and the remote state in the list wait for that.

## Dashboard widget

`widget.js` is the graphify tab of the MXP dashboard. Open it at `#w-graphify/PROJECT|graph` (a folder path or an
indexed name). Tabs: `projects`, `graph`, `overview`, `architecture`, `flow`, `search`, `sql`, `diagram`. With no
project in the link (`#w-graphify`, or `#w-graphify/projects|WORDS` to start with a search) the widget opens `projects`.

- **projects.** Every project in one list: the indexed ones with files, symbols, edges, masked secrets, size on
  disk, age of the index and commit, and the git repositories on disk that have no graph yet. Each project is a card
  (a table of eight columns does not fit 360 px); search words must all match the name or the path, a select filters
  indexed, not indexed or remote, another sorts by state, name, last indexed, last changed, files or size. `open` shows
  the graph, `index` parses one repository, `index all (N)` asks twice, then indexes the repositories in the view one at
  a time, at most 60 per run, with a `stop` button; a refused or failed one keeps its message on its card and the run
  goes on. `scan` walks again; the folder box next to it replaces the configured roots for one scan. Counted:
  11 widget tests (`deno test --no-check --allow-all widget.test.ts`).

- **graph.** A force-directed canvas, no library and no network. Files are nodes (size = links, colour = module),
  links are calls, imports and references. Drag a node, wheel to zoom, drag the background to pan. Hover shows a
  node and its neighbours and dims the rest. Click opens the outline, who it uses and who uses it. "its symbols"
  draws the functions of one file with their callers and callees. Search by path, sliders for centre, repel, link
  strength, distance and size, a legend that hides a module, pause physics.
- **search.** Pick a symbol to get a small graph of its callers and callees (1 or 2 hops) above the source and
  the text answers.
- **Limit.** At most 400 nodes are drawn (select 200 to 1500). Above that, folders are drawn and a double click
  zooms into one.
- **How it reads.** The file graph (the `graph` tab itself) still uses `sql`, in pages of 1000 rows with
  `chars=20000`, because one answer is cut near 6000 characters by default. The symbols of a file ("its symbols") and
  the graph in the `search` tab come from `map view=graph.json`, one call each, read from `structuredContent`; an older
  graphify that answers in text gets a smaller `n` when the gateway cut the text. The first call of a project indexes
  it; give the server `call_timeout_s` of a few minutes for a project with thousands of files.
- **Measured** (headless Chromium, software canvas, machine under load): 400 nodes 2 ms per frame, 800 nodes
  5 ms, 1500 nodes 13 ms (tick plus draw). The layout stops by itself after about 200 ticks (alpha decay, then no more frames are scheduled).
- **graph.json measured** (release build, machine under load, one call from the shell including opening the shard): this
  repository (113 files) 13 ms and 141559 bytes at the default 400 nodes, 21 ms and 425934 bytes at 1500 (the whole
  graph: 1507 nodes, 4084 edges); the graphify crate alone (24 files) 9 ms and 136904 bytes; a 1183-file project 45 ms
  and 114628 bytes. The old SQL path was not timed. The gateway code moves only text blocks to a file, so `structuredContent` is not cut; not run end to end through the gateway.
- **Check hook.** `map view=check.json` gives the findings as JSON; a widget tab can list them and link
  `file:line` and the `#id` of each finding.
