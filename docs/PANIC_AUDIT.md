# Panic audit: what can abort an adapter on data from disk or network

Written 2026-12-24, read-only: no code changed, no cargo run (the workspace manifest was being moved), no adapter started. Every
number comes from `rg`, `awk` and a counting script (`target-dev/panic-audit/count2.py`, not committed) plus reading the code at the
sites named. How sure: the five "panics today" rows (1 to 5) were traced by hand and the offset arithmetic of row 4 was replayed in Python, so
high (about 90%) but not compiled; counts are regex counts, medium (+-15%); everything marked NOT CHECKED was not read.

Why it matters: release builds use `panic = "abort"` (root `Cargo.toml`), so one panic in a tool call ends the whole adapter
process with SIGABRT, and every call in flight on it fails. On 2026-12-24 `graphify.projects` died three times that way: `one()` in
`crates/adapters/MAIN/graphify/src/tools.rs` unwrapped a query on an index shard from 2026-12-21 that has no `secrets` table (fixed in
tree, see the ROADMAP row); 168 tests were green because none of them opened an old shard.

## 1. What aborts and what does not

| Event | Release result | Note |
|---|---|---|
| `unwrap`, `expect`, `panic!`, `unreachable!`, failed `assert!` | abort | the only kind a hook can still report |
| Index or slice out of range, `str` slice off a char boundary, `HashMap[&k]` with a missing key | abort | `serde_json::Value["k"]` does not panic (gives Null) |
| Integer `+ - *` overflow | wraps, no panic | `overflow-checks` is off in release; the wrapped value then breaks an index (row 2) |
| Division or `%` by zero (integers) | abort | float division never panics |
| `Instant + Duration` overflow, `Duration::from_secs_f64` of NaN or negative | abort | row 5 |
| `Mutex::lock().unwrap()` | cannot fail | a poisoned lock needs an unwinding panic; with abort there is none (109 sites, ignored below) |
| Stack overflow, allocation failure | abort (SIGSEGV or SIGABRT), no hook | `child.rs` reads adapter output with `lines()` and no cap (rows 17, 18) |

The test harness unwinds and has overflow checks on, so a test sees a panic where release wraps or aborts. A test cannot see an
abort at all: only a test that runs the release binary can (test 8).

## 2. Counts per crate, non-test code

Outside `#[cfg(test)]` blocks, `#[test]` fns, `tests.rs`, `*_tests.rs`, `check/corpus/` and test-only `mod x;` files. Source:
`count2.py`. `panics.sh` (section 5) gives nearly the same numbers (graphify 21 hard vs 15, gitforge 8 vs 6: it also counts strings and
test helpers), so a CI count is within about +-6 of this table.

| Crate | unwrap | expect | panic! | `lock().unwrap()` | str/slice `[a..b]` | index `[i]` | narrowing `as` | int `/` `%` |
|---|---|---|---|---|---|---|---|---|
| mxp-core | 3 | 2 | 0 | 88 | 17 | 80 | 6 | 0 |
| codemode | 4 | 0 | 1 | 14 | 32 | 202 | 11 | 2 |
| graphify | 14 | 1 | 0 | 0 | 115 | 686 | 127 | 8 |
| gitforge | 6 | 0 | 0 | 0 | 81 | 180 | 8 | 8 |
| external | 7 | 0 | 0 | 0 | 21 | 48 | 7 | 10 |
| mem0 | 4 | 0 | 0 | 7 | 0 | 12 | 0 | 1 |
| dcc | 1 | 0 | 0 | 0 | 11 | 44 | 1 | 0 |
| bstruct | 0 | 1 | 0 | 0 | 5 | 10 | 1 | 0 |
| llmwiki | 0 | 0 | 0 | 0 | 5 | 0 | 1 | 0 |
| Total | 39 | 4 | 1 | 109 | 287 | 1262 | 162 | 29 |

Reading the table: "index" counts `x[...]` with any key, so it includes `Value["key"]` and `HashMap[&k]`; mxp-core's 80 are mostly
`Value` and cannot panic. The "int `/` `%`" column includes float divisions (a regex cannot tell), so read it as an upper bound.
The 44 hard sites (unwrap, expect, panic) are the ones to read first; I read all 44. One aborts on a tool call today (row 3,
`omni.rs:453`); a few more need a race or a broken build-time file (rows 8, 9); the rest are guarded or invariants (for example
`ch.stdout.take().unwrap()` right after `Stdio::piped()` in child.rs:256, codemode `exec.rs:230`, gitforge `gate.rs:144`, a static regex
in codemode `db.rs:247`). Rows 1, 2, 4, 5 are not in the 44: they are slice, overflow and `Instant` bugs, which the unwrap grep cannot see.
I read about 120 of the 1549 index and slice sites (8%); the other 92% are NOT CHECKED, and the larger part of them sit in four
files (rows 19 to 22).

## 3. Top 25 by risk

Risk = input comes from disk or network, a tool call reaches it, no guard before it. "Sure": H = traced by hand to a concrete input,
M = real path, trigger needs a race or odd config, L = guarded or not reachable as far as read, NC = NOT CHECKED.

| # | Where | Hostile input | One-line fix | Sure |
|---|---|---|---|---|
| 1 | mxp-core `daemon.rs:81,88` `unchunk` | Chunked answer from the daemon cut after the chunk data: `5\r\nhello` gives `i = size + 5 + 2` past the end, then `b[i..]` panics. Truncated TCP read, daemon killed mid-answer | `i = (i + size + 2).min(b.len())`, and `while i < b.len()` | H |
| 2 | mxp-core `daemon.rs:84,87` | Chunk size `ffffffffffffffff`: `i + size` wraps in release, passes the `> len` test, `b[i..i+size]` has start > end | `i.checked_add(size).filter(\|e\| *e <= b.len())` | H |
| 3 | codemode `omni.rs:453` (`http`) | Provider with auth `basic` and the key variable unset or the key file unreadable: `key("env").unwrap()`. The three sibling arms use `if let Some` | `let Some(k) = key("env") else { return Err(format!("{}: key {} not set", ...)) }` | H |
| 4 | external `lean.rs:223-231` `replace_ci` (tool `terse`) | The guard compares only byte lengths of `s` and `s.to_lowercase()`, but `U+212B` (3 bytes to 2) and `U+0130` (2 to 3) cancel out: `"\u{212B}in order to \u{0130}"` has equal lengths and the match offset 2 is inside the first char, so `s[0..2]` panics | search on `s` itself with an ASCII-case-insensitive compare, or `s.is_char_boundary(at)` check and return `s` | H |
| 5 | codemode `omni.rs:387` (`bearer`) | Token endpoint answers `"expires_in": 18446744073709551615`: `Instant::now() + Duration::from_secs(ttl)` panics on overflow. `saturating_sub(60).max(30)` has no upper bound | `.min(86_400)` and `checked_add` | M |
| 6 | graphify `tools.rs:555` `t_members` | Second query by id returns no row (the shard was refreshed between `pick` and `SELECT ... WHERE id=?`, or the id came from a stale view): `meta[0][0]` | `let Some(m) = meta.first() else { bail!(...) }` | M |
| 7 | graphify `api.rs:40` | Same race: `is_file()` true, then the second query returns no row: `p[0][0]` | `.first().ok_or_else(...)` | M |
| 8 | mem0 `store.rs:283,307,325,368` | `get_in(..)?.unwrap()` right after an UPDATE or INSERT; a second process deleting that id between the two statements (the mutex is per process only) | `.ok_or_else(\|\| anyhow!("memory {id} vanished"))?` | M |
| 9 | codemode `adapters.rs:51` | `unwrap_or_else(\|e\| panic!("adapters/{id}/adapter.json: {e}"))` on first use of any adapter: a hand edit of one of the 30 embedded manifests aborts every `codemode.run` that names an adapter. Build-time data, not runtime | return the error list through `validate()` and skip the adapter | M |
| 10 | external `sys/state.rs:29` `parse_stat` | `/proc/PID/stat` text where the last `)` comes before the first `(`: `line[a+1..b]` has start > end. The kernel does not write that; a fixture or a test root can | `line.get(a+1..b)?` | L |
| 11 | gitforge `pick.rs:171` | `rev-list --parents` printing nothing: `count() - 1` is `usize` underflow: wraps in release, panics in a test | `.saturating_sub(1)` | L |
| 12 | external `usage.rs:54,75`, `state.rs:69`, `mod.rs:163` | `partial_cmp().unwrap()` sorts: a NaN size or score aborts. Sizes come from `metadata().len() as f64`, `idle_ranking` gets a fixed tau of 30.0 (`usage.rs:150`); a user `tau=0` gives NaN in `scan.rs:103 loss()`, but no sort compares `loss` with `partial_cmp`. Not reachable as far as read | `total_cmp` (4 one-token edits) | L |
| 13 | graphify `check/user.rs:282` | `expect("checked when the rule was read")` for a user rule in a language with no grammar; the check is 107 lines away in another function | return the warning instead of expect | L |
| 14 | mxp-core `rules.rs:165` | `expect("a rule that compiled once compiles again")` on a rule read from `rules.json`; true while compile is deterministic | keep, or `?` | L |
| 15 | graphify `store.rs:121,145` | `p.parent().unwrap()`: a shard path with no parent (`MXP_GRAPH_DIR` empty and an empty name) | `p.parent().ok_or_else(...)` | L |
| 16 | mxp-core `child.rs:256`, codemode `exec.rs:230`, gitforge `gate.rs:144` | `take().unwrap()` of piped handles after `spawn` | keep | L |
| 17 | mxp-core `child.rs:284,313` | An adapter that prints one huge line without a newline: `lines().next_line()` grows a `String` until allocation fails, which aborts the gateway itself, not the adapter | `read_until` in a bounded buffer, drop the rest of the line | NC |
| 18 | graphify `index.rs:133` | Not a panic: `std::fs::read` is capped at 1 MiB by `MAX_FILE` (index.rs:16, 78). Listed because it is the guard that makes the 686 index sites in extract.rs less exposed | keep the cap, test it with a 1 MiB + 1 file | L |
| 19 | graphify `extract.rs` (47 index, 26 slice, 60 narrowing `as`) | Any source file up to 1 MiB under an indexed root, hostile or just odd (CRLF, BOM, `\0`, invalid UTF-8, 100k nested brackets). A panic inside `par_iter` aborts the index run. The 6 sites I read (809, 1675, 3301, 3306, 3358, 3517) are guarded; `visit` stops at `MAX_DEPTH` 160 | fuzz test (section 4, test 7) | NC |
| 20 | graphify `check/flow/eng.rs` (100 index), `lower_c.rs`, `lower_rust.rs`, `check/graph.rs` (73 index) | The `check` tool on a source with unusual shapes: empty function, label with no target, goto into nothing | same fuzz, per language | NC |
| 21 | graphify `extra.rs` (53 index, 21 slice) | Text formats scanned by hand (COBOL, Delphi forms, Clojure, Prolog). Read 4 sites (62, 570, 650, 394): guarded | fuzz with random bytes per extension | NC |
| 22 | graphify `arch.rs` (109 index), `insight.rs` (63) | Index values come from the shard's own rows through a map built in the same call (arch.rs:37-48, insight.rs:181-185), so a bad row is dropped, not indexed. Read 10 sites | test 7 on a shard with dangling edges | L |
| 23 | codemode `history.rs` (22 slices of `Vec<char>`) | The redaction runs on every command before it is stored. Read `mask_pem`, `mask_pairs`, `mask_bearer`, `mask_urls`: every index is checked against `len()` first | random-string test, 10k cases | L |
| 24 | gitforge `text.rs`, `scan.rs`, `change.rs`, `blame.rs`, `rebase.rs` (81 slices) | `&sha[..7]` (21 sites) takes hashes from `git`, which are 40 or 64 hex digits; `backup.rs:173` runs only after `cur == e.sha`, and `cur` is the output of `rev-parse HEAD`. Cut helpers walk to a char boundary first. Read 25 sites | keep; add `short(sha)` helper so the pattern has one home | L |
| 25 | llmwiki `main.rs:103-119`, bstruct `doc.rs:22,88`, dcc `bridge.rs:265`, `text.rs` | Front matter, `[[link]]`, heading and quote cutters on files from disk. Read all 9: `find` result is always used with the length of the needle added | keep | L |

Checked and dropped from the list (so nobody reads them twice): `external/sys/mod.rs:52-53` (`fmt_g` returns early for 0 and for
non-finite values, so `{:e}` always has an `e`), `codemode/exec.rs:55` (`MAX_OUT - keep.len()` is behind `keep.len() < MAX_OUT` at
line 54), `blame.rs:294` (empty case returned five lines above), `daemon.rs:31` (all `?`), `stats.rs:76` (range-checked at 75),
`hub.rs:692` (char boundary loop), `rest.rs:182` (length checked first), `rules.rs:136` (`len >= 2` checked).

## 4. The tests that are red today

Names and setups only; nothing is written in `crates/`. "Red today" is by reading, not by running.

| # | Test (name) | Setup | Expected | Red today |
|---|---|---|---|---|
| 1 | `unchunk_of_a_body_cut_at_every_byte` (mxp-core, `daemon.rs`) | the valid body `5\r\nhello\r\n0\r\n\r\n`; call `unchunk` on each of its 19 prefixes | returns without panic; the full body gives `hello` | yes, prefix 8 panics with range start 10 |
| 2 | `unchunk_with_a_size_that_wraps` | `ffffffffffffffff\r\nx\r\n`, also `8000000000000000` | empty vec, no panic | yes (overflow panic in debug, slice panic in release) |
| 3 | `basic_auth_without_a_key_is_an_error` (codemode, `omni.rs`) | a provider row `{"auth":{"t":"basic","env":"NO_SUCH_KEY_X"}}`, `cfg.key` returning None, call `http` | `Err` that names `NO_SUCH_KEY_X` | yes, panic at 453 |
| 4 | `terse_survives_case_folding_that_changes_lengths` (external, `lean.rs`) | `terse("\u{212B}in order to \u{0130}")`, then 5000 random strings over `{U+212B, U+212A, U+0130, U+023A, 'x', ' ', "in order to ", "just "}` | no panic; text is unchanged or shortened | yes, first case panics at 226 |
| 5 | `a_token_that_expires_in_u64_max_is_clamped` (codemode) | token endpoint stub (one-shot `TcpListener`, as gitforge `fake.rs`) answering `expires_in` 18446744073709551615, 0, 59 | `bearer` returns the token, stored lifetime is between 30 s and 86400 s | yes, panic at 387; needs the stub, so first extract `ttl_of(&Value)` |
| 6 | `members_of_a_symbol_that_vanishes` (graphify, `tools.rs`) | build a shard; a thread deletes and re-inserts the nodes in a loop while the test calls `t_members` 2000 times. Deterministic form: split out `members_of(c, id)` and call it with an id that is not in `nodes` | `Err`, never a panic | flaky today; deterministic once split |
| 7 | `every_tool_survives_every_broken_shard` (graphify) | a matrix of shards: 0 bytes; first 4096 bytes of a good one; each table dropped in turn (loop over `sqlite_master`); each column dropped (`ALTER TABLE .. DROP COLUMN`); `user_version` 0 and LAYOUT-1; a second connection holding `BEGIN EXCLUSIVE`; a dangling edge row. Run `projects`, `find`, `show`, `links`, `outline`, `members`, `sql`, `check` on each, in-process | `Ok` or `Err` for every cell (about 8 tools x 40 shards), never a panic; own `MXP_GRAPH_DIR` per case | red on the commit before the 12-24 fix; unknown now, NOT run. This is the test that would have caught `one()` |
| 8 | `no_tool_aborts_its_adapter` (one per adapter, runs the release binary) | start the adapter over stdio, read `tools/list`, call every tool with: `{}`, every argument as `null`, `""`, `-1`, `18446744073709551615`, `1e308`, a 64 KiB string, `"../../x"`, a lone surrogate escape, `"\u0000"` | after each call the process is still alive and the next `tools/list` answers; exit status is never signal 6 | unknown; this is the only kind that sees an abort, because the test profile unwinds |
| 9 | `every_state_file_loader_survives_every_prefix` (mxp-core, codemode, mem0, gitforge) | for `rules.json`, the daemon info file, `servers.toml`, `audit.jsonl`, `backups.jsonl`, `keys` file, the graph discover cache: write the good file, then each prefix, then each file with one byte flipped to `0xFF` | loader returns default or `Err`, no panic | unknown; the loaders I read use `.ok()` on parse, expect green |
| 10 | `mem0_update_of_a_memory_deleted_by_another_connection` (mem0) | two `Store`s on one file; delete on the second between the `UPDATE` and the read by calling the inner step with a hook | `Err("vanished")` | flaky today; needs a seam |

The technique behind them, for new tests: (a) every prefix of a valid input; (b) every table and column dropped from a valid schema;
(c) characters whose lowercase has a different byte length (`U+0130`, `U+212A`, `U+212B`, `U+023A`); (d) numbers at the edge (0, -1,
`u64::MAX`, `1e308`) for every numeric argument; (e) every credential missing, for every auth kind; (f) a writer running while the
reader reads; (g) the release binary, not the unwinding test build.

## 5. A mechanical gate

**Lints.** In the root `Cargo.toml` (needs the manifest settled first) and `[lints] workspace = true` in each crate:

```toml
[workspace.lints.clippy]
unwrap_used = "warn"
expect_used = "warn"
panic = "warn"
unreachable = "warn"
indexing_slicing = "warn"
string_slice = "warn"
```

plus `clippy.toml` with `allow-unwrap-in-tests`, `allow-expect-in-tests`, `allow-panic-in-tests`, `allow-indexing-slicing-in-tests`
set to `true` (key names from memory, NOT CHECKED against the current clippy book; context7 not asked). CI runs
`cargo clippy --workspace --all-targets -- -D warnings`; `-D` only after the allow-list below is in.

Estimated warnings (NOT CHECKED, cargo cannot run; from section 2): `unwrap_used` 39 + 109 lock sites = 148; `expect_used` 4;
`panic` 1; `unreachable` 0; `string_slice` at most 287 (it flags only `&str`, so fewer); `indexing_slicing` at most 1262 + part
of the 287, probably 700 to 1000 because it ignores `Value` and `HashMap` keys. Total about 900 to 1450 warnings, 85% of them
`indexing_slicing`.

Allow-list to start with: `indexing_slicing` allowed in the files of rows 19 to 22 and `check/flow/` (about 700 of the warnings), written
as `#![allow(clippy::indexing_slicing)]` at the top of each such module with the date, so the allow-list is greppable and shrinks by
hand; the 109 lock unwraps allowed once through a helper `fn lock<T>(m: &Mutex<T>) -> MutexGuard<T> { m.lock().unwrap_or_else(PoisonError::into_inner) }`
(gitforge `net.rs:294` already uses `unwrap_or_else(|e| e.into_inner())`). That leaves about 40 unwrap/expect/panic and 200 to 300 index warnings to fix or justify.

**Count snippet.** `panics` (tested here as a script, 0.8 s on 167 files; to register as a codemode snippet by the owner):
`target-dev/panic-audit/panics.sh` prints one row per crate and exits 1 when a crate is over its limit in `docs/panic-limits.tsv`
(`crate<TAB>max hard<TAB>max index`, ratchet: lower the number in the same commit that removes a site). Output today:

```
crate     hard  unwrap  expect  panic  lock  index
bstruct   1     0       1       0      0     15
codemode  5     4       0       1      14    105
dcc       3     3       0       0      2     6
external  7     7       0       0      0     58
gitforge  8     8       0       0      2     212
graphify  21    17      2       2      0     771
llmwiki   0     0       0       0      0     5
mem0      4     4       0       0      7     2
mxp-core  5     3       2       0      86    35
```

It cuts each file at its first `#[cfg(test)]` or `#[test]`, which is right for the 9 crates here (files end with their tests) and
wrong for a file with code after its test module (NOT CHECKED: 0 such files found by `rg`, but not proven). The astq variant
(`unwrap()` call expressions only, immune to strings and comments) is NOT built; the awk one over-counts by the `panic!` inside strings
(graphify 2).

## 6. A panic hook that names the adapter

Today `std`'s default hook already prints `thread 'x' panicked at file:line:col:` and the message to stderr before the abort, and
`child.rs` keeps the last 20 stderr lines (300 chars each) in `Meta.stderr_tail`; whether the 2026-12-24 tail still held that line was
NOT CHECKED. What is missing is a stable one-line form with the adapter name, so [CRASHLOG.md](CRASHLOG.md) can parse it, and a
sanitised path (the default message carries the build path of dependency code, which holds a home directory).

```rust
/// Call first in main(). In a release build (panic = "abort") the hook runs, then the process aborts.
pub fn install_panic_hook(adapter: &'static str) {
    std::panic::set_hook(Box::new(move |i| {
        let at = i.location().map(|l| format!("{}:{}", short(l.file()), l.line())).unwrap_or_else(|| "?".into());
        let p = i.payload();
        let msg = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
        let msg: String = msg.chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect();
        eprintln!("mxp-panic adapter={adapter} at={at} msg={msg}");
    }));
}
fn short(f: &str) -> String { f.rsplit('/').take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/") }
```

One line, under 300 chars, so it survives the `child.rs` cut. It goes in a tiny shared crate (about 15 lines, one `use` per
`main`; 8 mains: codemode, graphify, mem0, external, llmwiki, bstruct, gitforge, dcc) or is copied; the CRASHLOG collector then
matches `^mxp-panic adapter=(\w+) at=(\S+) msg=(.*)$` on the stderr tail and stores the three fields with the `signal: 6` exit text it
already records. Cost: one allocation-free path on a dying process; risk: a panic inside the hook aborts at once, which is what
would have happened anyway. Option NOT CHECKED: build adapters with `panic = "unwind"` and let the tool handler turn a panic into an
error result, so one bad call no longer kills the process; whether `rmcp` catches handler panics was not looked at.

## 7. Order of work

1. Rows 1 to 4 (about 15 lines of fix, tests 1 to 4): three of them are one-token guards.
2. Row 5, row 3's siblings, then rows 6 to 9.
3. Test 7 and test 8: they are the ones that find what this audit did not read (rows 19 to 22 hold 92% of the unread sites).
4. The hook (section 6), then the lint gate with the allow-list, then ratchet `docs/panic-limits.tsv` down.
