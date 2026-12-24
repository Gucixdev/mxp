# Crash log: why an adapter broke, kept in one place

A design, nothing in it is built. Written 2026-12-24 from the code (`crates/mxp-core/src/child.rs` 563 lines, `hub.rs`, `audit.rs`,
`stats.rs`, `rest.rs`, `dashboard.html`, `config.rs`), `audit.jsonl` and `calls.db` read read-only (ts, server, tool, ok, ms and the
error class only, never arguments or outputs), and `coredumpctl list` (metadata). No code was compiled or run; the workspace manifest
was being moved while this was written. How sure: the facts about today's behaviour are read from code and logs, high; sizes and
timings of the new parts are estimates and say so, medium to low. Row: "Error log collector for every adapter" in [ROADMAP.md](ROADMAP.md).

The user's wish, 2026-12-24: a better log of why adapters break, a collector (bucket), and self-repair when something hangs.

## 1. What exists today

| Question | Answer today | Source |
|---|---|---|
| Who starts an adapter | The first call (`Child::live`), lazily; `idle_s` 300 s stops it again (state `cold`) | child.rs `live`, `tick` |
| Who watches it | `Hub::start_background` ticks every 1 s; each idle child gets a heartbeat every 20 s (`server/discover` or `ping`), 5 s to answer | hub.rs 251-265, config.rs 105-110 |
| Deadline of a call | `call_timeout_s` per server (default 60) or `timeout_s` of the call, clamped 1..3600. There is no per-tool deadline | config.rs 177, hub.rs `dur` |
| On no answer | `CallErr::Timeout`, process killed (SIGKILL through tokio `kill`), state `hung`, next call starts it again | child.rs `request` |
| On exit by itself | waiter task takes `ExitStatus` text (`signal: 6 (SIGABRT) (core dumped)`), fails every waiting call with `Gone`, state `dead`, `last_error` = `exited: ...` | child.rs `on_exit` |
| Restart | None of its own: the next call spawns again at once. `restarts` counts only a start after `hung` or `dead` | child.rs `live` |
| Back-off, give-up, loop guard | None. A start that hangs costs `start_timeout_s` 20 + 5 s = 25 s on every call | child.rs `live` |
| stderr | A task keeps the last 20 lines, each cut to 300 chars, in memory only (`Live.stderr`). On exit the 20 lines are copied to `Meta.stderr_tail`, which the next exit overwrites. Unmasked | child.rs `spawn_process` |
| Where it shows | Dashboard card: last 5 lines. `mxp.status` text: 3 lines, only while state is `hung` or `dead`. `restarts` is in the JSON, not in the text | dashboard.html 100, hub.rs `status_text` |
| stdout that is not JSON | Dropped silently (`continue` after a failed parse) | child.rs reader task |
| Existing masking | `activity::secret_key`: argument names containing token, secret, password, passwd, apikey, api_key, authorization, credential, private_key give `***`. It is applied to call arguments only, not to stderr | activity.rs 43-65 |
| Audit | One line per call in `audit.jsonl` (0600, moved aside at 8 MB, nothing deleted), error text 200 chars, `[req N]` | audit.rs, hub.rs `note_call` |
| `calls` table | ts, server, tool, ms, ok, bytes. No error text, no pid | stats.rs `SCHEMA` |

### 1.1 Numbers from the logs (2026-12-24, read-only)

`audit.jsonl` holds 608 lines and 19.1 hours (2026-12-24 01:20 to 20:26 UTC), not 7 days, so the 7-day count cannot be made from it.
`calls.db` holds 3008 rows from 2026-12-21 (3.9 days) but has no error text. Both are given.

| Error class (audit, 19.1 h, 38 failed of 608) | Count | Servers |
|---|---|---|
| `process went away` | 2 (one event, see below) | graphify 2 |
| `no answer within N s` (timeout) | 0 | none |
| `start failed` | 0 | none |
| tool error with text (`tool not found`, codemode calling itself) | 6 | codemode 1, others 5 |
| tool error answered as `isError` result (error field empty) | 30 | graphify 21, llmwiki 5, codemode 4 |

`calls.db`, failed rows (`ok=0`) over its 3.9 days: codemode 108 of 2341, graphify 37 of 217, mem0 21 of 206, forge 12 of 148, llmwiki 8 of 16,
mediactx 5 of 20, context7 1 of 3; total 192. The two sources disagree on volume (audit 608 lines against 2718 `calls` rows in the same
window); the cause is NOT CHECKED. The audit is therefore not a complete record of calls, and a crash log must not depend on it.

The incident, from the same sources: `coredumpctl` lists 3 graphify SIGABRT cores on 2026-12-24 (19:56:26, 20:05:15, 20:05:33 GMT; stored
sizes 341.6 KB, 15 KB, 14.4 KB). `audit.jsonl` has the first one only, as 2 lines with the same second and `ms` 567: two calls were in
flight, one crash made two errors that nothing links. The other two crashes are in no audit line (NOT CHECKED why: a call that is
not audited, such as `tools/list` for the catalog or a heartbeat, is the likely path). So the log showed 1 of 3 crashes, and the
stderr that held the panic message was already gone after the next start. The cores existed all the time and nobody was told.

## 2. The record

One record per death of a child process or per kill by the gateway for a hang. A record is written by the code that learns about it
(`on_exit`, `stop` for a hang, `fail_start`), never by the audit.

| Field | Type | Meaning |
|---|---|---|
| `id` | ms timestamp, unique | key for `GET /v1/crashes?id=` |
| `ts` | seconds | when the gateway noticed |
| `server` | text | adapter name |
| `kind` | `signal`, `exit`, `exit0`, `hang`, `hang_beat`, `start_failed` | `exit0` = code 0 that nobody asked for; `hang` = deadline of a call; `hang_beat` = heartbeat |
| `pid`, `uptime_s` | numbers | of the dead process |
| `exit_code`, `signal`, `signal_name`, `core` | numbers, text, bool | from `ExitStatusExt::signal()` and `core_dumped()`; names for 12 signals (1 HUP, 2 INT, 4 ILL, 6 ABRT, 7 BUS, 8 FPE, 9 KILL, 11 SEGV, 13 PIPE, 15 TERM, 5 TRAP, 31 SYS) |
| `raw` | text | the `ExitStatus` text as shown today, so nothing is lost |
| `stderr` | up to 20 lines x 300 chars | masked, see 2.1 |
| `panic` | up to 600 chars | the first line that looks like a panic, pinned outside the 20-line ring (see 5) |
| `stderr_lines`, `stdout_garbage` | numbers | all lines the child wrote; lines on stdout that were not JSON (first 3 kept, masked) |
| `inflight` | list | per running request: `req` (the hub's `[req N]`), `tool`, `running_s`, `fp` (16 hex of the argument hash, see 4.2) |
| `last_ok` | seconds ago | when this process last answered a call, so a crash on the first call is told from a crash after an hour |
| `streak`, `restarts` | numbers | crashes in a row without 120 s of healthy life; restarts since the gateway started |
| `action` | text | `restart in 4 s`, `down`, `none (stopped by request)` |
| `tier`, `protocol`, `core_hint` | text | `core_hint` = `coredumpctl debug PID` when `/proc/sys/kernel/core_pattern` starts with `|/usr/lib/systemd/systemd-coredump` (one file read at startup) |
| `hang` (hang kinds only) | object | `state` letter and `utime+stime` ms from `/proc/PID/stat` at the deadline and 100 ms later: R and growing CPU is a spin, S and flat is a wait or deadlock |

Under `tier = untrusted` the child is `bwrap`, so the status is bwrap's. Whether bwrap passes a signal through as 128+n is NOT CHECKED;
the record then keeps `exit_code` over 128 and sets `signal_inferred = true` instead of guessing a name with confidence.

A stop by idle (`cold`) or by request is not a crash and writes no record. A kill of the gateway itself writes nothing (nobody is left to write).

### 2.1 Masking

Today's mask covers argument names only. The tail gets its own `mask_line`, applied when a record or a snapshot is made, not per line
while the child writes (a flood then costs nothing extra). Rules, in order, on every line:

1. `key=value`, `key: value`, `"key":"value"` where the key matches `secret_key` becomes `key=***`.
2. Token shapes become `***`: `sk-` and `sk-ant-` 20+ chars, `ghp_ gho_ ghu_ ghs_ github_pat_` 20+, `xox[abprs]-`, `AKIA` + 16, `AIza` + 35, three dotted base64url
   parts starting `eyJ` (JWT), `Bearer ` + 16+, a `-----BEGIN ... PRIVATE KEY-----` block line.
3. Any run of 32+ of `[A-Za-z0-9_-]` that holds a digit and a letter becomes `***`. This also hides 40-hex git hashes in a backtrace; kept on purpose.
4. `$HOME` becomes `~`, so a record pasted into an issue carries no login name.

The `regex` crate is already a dependency of `mxp-core` (1.13.2), so no new crate. Cost: 20 lines x 300 chars = 6 KB per record; about 0.3 ms
by estimate, NOT MEASURED. Masking is by shape, so it will miss a secret in an unknown shape; the file is 0600 like `audit.jsonl`.

## 3. Storage: `crash.jsonl`, not a table

| | `crash.jsonl` (chosen) | `crash` table in `calls.db` |
|---|---|---|
| Write path | one `write` plus `sync_data` on the crash path, in the thread that saw the death | `Stats::record` uses `try_send` on a 4096-slot channel and drops rows when full; a crash record must never be dropped, so a second channel type is needed (+60 lines) |
| Reuse | `audit.rs` rotation (rename, 0600) and `RevLines` (45 lines, newest first, 64 KB blocks) are reused: `RevLines` becomes `pub(crate)`, +2 lines | new schema, writer thread, read-only reader |
| Size on disk | 2 MB live file, then moved aside as `crash-<ts>.jsonl`; nothing is deleted | `calls.db` is 143 KB with a 4.1 MB WAL today, so the file already carries more journal than data |
| Ring of 50 per adapter | a view: memory keeps the 50 newest headers per adapter (about 350 B each, 23 adapters, 400 KB at most); `GET` reads the file from its end | a ring needs `DELETE`, which this project avoids |
| Query by adapter or time | scan from the end, stop at the limit: same as `audit.page` | SQL, simpler |

Size by estimate: a typical record 2 KB (20 lines x 80 chars + fields), worst 8 KB (20 x 300 + 1.2 KB panic line + 8 requests). Rotation at
2 MB is about 1000 typical or 250 worst records. Observed rate: 3 graphify crashes in 7 days (`coredumpctl`), all within 10 minutes, so 2 MB lasts months at that rate;
the worst case is a crash loop, which the back-off below limits to 6 records per episode. The limit is `limits.crash_file_mb`, default 2.
At gateway start the records of the last 10 minutes are read back, so the poison state (4.2) and `streak` survive a gateway restart.

## 4. Self-repair

One state machine per adapter; the existing states stay and two are added: `backoff` and `down`. `hung` and `dead` become moments, not resting states.

```
cold -> starting -> ready <-> busy
                      |
   crash or hang -----+--> backoff (wait 1,2,4,8,16 s) --> starting
   6th crash in a row, or 5 failed starts ------------> down (reason kept, manual restart only)
```

### 4.1 Restart with back-off, then `down`

- After crash number n of a streak the next start is allowed after `[1, 2, 4, 8, 16][n-1]` s. A call that arrives inside the wait sleeps the
  remainder when it is 2 s or less, otherwise it fails at once with `graphify crashed 9 s ago (SIGABRT), retry in 7 s` (under 50 ms, against 25 s
  for a start that hangs today).
- The 6th crash of a streak (after the 16 s step) sets `down`. A `down` adapter starts nothing by itself: no call, no heartbeat, no idle logic. A call to it
  fails in under 50 ms with the reason (`graphify is down: 6 crashes in 31 s, last SIGABRT in projects; the user must restart it in the dashboard`).
- A failed start (spawn error, handshake timeout) counts as a crash with kind `start_failed`; 5 of them in a row set `down` (a broken command does not
  need a 6th try).
- The streak resets when a process lives 120 s (twice the default call deadline) and has answered at least 1 call. Config per server:
  `restart_backoff_s = [1,2,4,8,16]`, `crash_reset_s = 120`; tests use millisecond values (`restart_backoff_ms`).
- Manual restart: `POST /v1/servers/{name}/restart` (same auth as `stop`) clears `down`, `streak` and every refusal of that adapter, then starts it
  and reads its tool list. The dashboard button asks twice (`ask:true`). A change of the server's entry in `servers.toml` should also clear `down` (`sig` in hub.rs decides what a reload rebuilds; the exact clearing is NOT CHECKED). A model cannot restart: `mxp.crashes` is read-only. Default, see 8.
- Lazy start stays: a crashed adapter that nobody calls is not restarted by a timer. The back-off only gates the next call.

### 4.2 Hang detection, poison request, circuit breaker

- Hang: a call without reply by its deadline is already killed today. New: a record `hang` is written before the kill (with the `/proc` sample), the
  kill is `SIGKILL` as today (a hung process cannot print a backtrace; a `SIGQUIT` first is rejected, a Rust adapter would not catch it). The same for the heartbeat
  (`hang_beat`, 5 s). Other calls waiting in the same process get `Gone`; all of them are listed in `inflight` of that one record. A hang counts in the streak.
- Poison: `fp` = 64-bit hash of `(tool, canonical arguments)`, kept in memory only, 16 hex in the record. A request is a strike when it was in flight at a
  crash. If 2 or more requests were in flight, a strike counts for a fingerprint only when it was in flight at both crashes (so two innocent parallel calls
  are not both blamed by one crash). Two strikes for one `fp` within 10 minutes: the call is refused for 10 minutes with
  `refused: graphify.projects with these arguments crashed graphify twice (SIGABRT, req 85 and 91); refused until 20:15, mxp.crashes server=graphify` (145 bytes).
  The refusal ends early on a manual restart or a config change.
- Tool breaker, the case of the incident (`projects` crashed on an old index whatever the arguments): 3 strikes for the same tool with at least 2 different
  `fp` within 10 minutes refuse that tool, not the server, for 10 minutes. `graphify.find` keeps working while `graphify.projects` is refused.
- Server level: the back-off and `down` of 4.1 are the circuit breaker; there is no half-open probe, the manual restart is the probe.
- A refusal is checked in `Hub::call_inner` before `c.call_tool`, with the rule check, so it costs 1 hash lookup; it is audited like a rule refusal.

### 4.3 What the model sees

One line, 200 bytes at most, cut at a character border, shown once per crash per gateway session (`who.id`), then quiet. On a successful call it is the
same extra text block `nudge::attach` adds today; on an error result `attach` does nothing, so the line is appended to the error text.

```
hint: graphify restarted after SIGABRT in projects (req 85, 4 s ago), 3 crashes in 10 min; details: mxp.crashes server=graphify      127 bytes
graphify is down: 6 crashes in 31 s, last SIGABRT in projects; the user must restart it in the dashboard; details: mxp.crashes server=graphify
```

`mxp.crashes` is a new built-in tool next to `agents` (`call_builtin`, read-only): `server`, `limit` (default 5, max 20); it returns records with
the stderr lines. The result goes through `spill` (24 KB inline limit) like any other output.

## 5. Core dumps and a backtrace without them

Fact: release builds use `panic = "abort"` and `strip = true` (Cargo.toml). The three graphify aborts left systemd-coredump cores of 341.6 KB, 15 KB
and 14.4 KB (stored, compressed); `core_pattern` here is `|/usr/lib/systemd/systemd-coredump`, so a core is not in the working directory and the user did not see it.

| Measure | Cost | Gives | Default |
|---|---|---|---|
| Read `core` and `signal` from `ExitStatus`, add `core_hint` to the record | 0 at runtime, +15 lines | the user learns that `coredumpctl debug PID` has the full stack | on |
| Panic hook in the adapter: one line `MXP-PANIC v1 bin=NAME at=FILE:L:C msg="..." base=0xADDR bt=0xOFF,0xOFF,...` to stderr, then `abort` | 0 until a panic; `Backtrace::force_capture` once, about 1 ms (estimate); about 1.2 KB line; +25 lines in `mxp-core`, +1 line per Rust adapter (8 in the workspace manifest) | a backtrace in one line, so the 20-line tail cannot cut it; offsets are resolved later with `addr2line` against the unstripped build, so `strip = true` stays | on |
| `RUST_BACKTRACE=1` in the child env | free until an error is made; an `anyhow` error then captures a backtrace (tens of microseconds each, NOT MEASURED) | the default hook prints 30 to 60 lines, which pushes the panic message out of a 20-line tail | off |
| `strip = "debuginfo"` instead of `true` | larger binary (NOT MEASURED, a guess of 10 to 30 percent) | function names in the default hook; whether std resolves names from the symbol table alone is NOT CHECKED | off |
| `RLIMIT_CORE=0` in the child (needs `libc` and an unsafe `pre_exec`) | a core of a 2 GB process is seconds of dying time and disk | no core, so no gdb | off, open question 4 |

The collector needs no hook to be useful: it pins the first stderr line that contains `panicked at` or starts with `MXP-PANIC` into `panic`
(600 chars), outside the ring, so a flood or a long backtrace after it cannot push it out. A panic message can contain data of the request; it is
masked like every other line and cut at 600 chars.

## 6. Dashboard, `mxp.status`, REST

- Overview, status colour per adapter. Today `dashboard.html` has CSS classes `ready`, `busy`, `dead`, `cold`; a rule for `hung` and `starting` was not found by
  a grep for a rule block (NOT CHECKED further). New: a strip of one chip per adapter above the server cards: `ready` green, `busy` blue, `cold` grey,
  `starting` grey with text, `backoff` amber with `retry in N s`, `down` red and bold with the reason and a Restart button. The state word is always in the
  chip: colour is never the only signal. 23 adapter folders in the tree on 2026-12-24 (10 MAIN, 11 apps, 2 API; the folders were being moved) fit one row on a phone only when folded; the strip wraps.
- Overview, Crashes list: a section under Servers: time, adapter, kind, signal or exit, uptime, request (tool, `req`), streak. A row opens to the masked
  stderr, the pinned panic line, the in-flight list and `core_hint`. A select filters by adapter; 50 rows, older ones by `before`. Today's `dashboard.html` gets
  about 45 lines for it (estimate); the same view is rebuilt on `lazywebui` after its step 7.
- Primitives for [LAZYWEBUI.md](LAZYWEBUI.md), checked against its table of 25 nodes: `table` with `more`, `chip` with `tone`, `button` with `ask`, `select`, `kv`,
  `text` and `log` exist. Two small additions: `table` rows need a `tone` (a red row for a crash; columns have a tone, rows do not), and `log` needs the kind
  `crash` next to `start end err gap` for the Live page. No new node type.
- Live page: the hub's event channel already carries `{state, detail}`; it gets one more event `crash` with `id` and `server`, so `/v1/events` shows a crash in
  the Events section at once and the Live `log` draws it.
- `mxp.status` text: one added field per server line, `crashes 7d N, last SIGABRT 3 h ago`, and `restarts` (in the JSON today, missing in the text). A `down`
  server gets two lines: the reason and the last panic line. The JSON gets `last_crash` and `crashes_24h`.
- REST: `GET /v1/crashes?server=&limit=&before=&id=` (newest first, same paging as `/v1/audit`), `POST /v1/servers/{name}/restart`. Both use the existing
  token or cookie check and the Host check.

## 7. Tests

A fake adapter, `crates/mxp-core/tests/fake_adapter.sh`: a bash loop over JSON-RPC lines, mode from `FAKE=` (abort with `kill -ABRT $$`, sleep, garbage, exit 0,
flood, abort only when the arguments contain `poison`); about 70 lines. Timings use millisecond config values. Each test names the failure it shows today.

| # | Test | Failure today |
|---|---|---|
| 1 | `abort_writes_signal_record`: abort on a call; one record with `kind=signal`, `signal_name=SIGABRT`, `core`, pid, uptime, the request | No record: the cause is one `audit.jsonl` line, `status` shows an error count |
| 2 | `two_inflight_one_record`: 2 parallel calls, one abort | 2 error lines with the same second and no link (seen at `ms` 567) |
| 3 | `tail_survives_restart`: crash, next call restarts, tail of the crash still readable | `Meta.stderr_tail` is overwritten by the next exit; the new process starts with an empty tail |
| 4 | `stderr_is_masked`: the fake prints `token=abc`, an `sk-ant-` key, 40 hex, `Bearer ` + 20 chars, the home path | Dashboard and `status` show the raw 300-char lines |
| 5 | `hang_is_recorded_and_killed`: deadline 2 s, `kind=hang`, `/proc` sample present, pid gone within 1 s | Process killed, error text only, nothing recorded |
| 6 | `backoff_then_down_and_streak_reset`: exit right after handshake; start gaps 1,2,4,8,16 (scaled), 6th crash gives `down`; a healthy run resets | Each call spawns at once: N calls make N crashes with no gap; a hanging start costs 25 s per call |
| 7 | `down_refuses_fast_until_restart`: call to `down` fails in under 50 ms with the reason; `POST /restart` revives it and clears refusals | No `down`; no restart route; every call tries again |
| 8 | `garbage_stdout_is_counted`: 40 non-JSON lines then a reply; `stdout_garbage=40`, 3 kept | Dropped without a trace |
| 9 | `exit0_early_is_recorded`: exit 0 after the handshake, and exit 0 during a call | `last_error = exited: exit status: 0`, no history, next call restarts silently |
| 10 | `stderr_flood_is_bounded`: 200 MB on stderr in 5 s including one 50 MB line without newline; gateway RSS grows under 32 MB; `stderr_lines` counted | `lines()` has no length cap, so one endless line grows memory (NOT CHECKED how far; same for stdout) |
| 11 | `poison_two_strikes`: abort when arguments contain `poison`; the 2nd identical call crashes, the 3rd is refused, other arguments pass, 10 min by a test clock | The same request crashed graphify 3 times on 2026-12-24 |
| 12 | `tool_breaker_by_tool`: 3 crashes of one tool with different arguments; that tool refused, a second tool of the same adapter answers | A crashing tool takes the whole adapter down each time |
| 13 | `hint_once_200_bytes`: next ok call has one extra text block of at most 200 bytes, shown once per session; an error result carries it in its text; a multibyte name is cut at a border | The model sees `process went away` or nothing; no hint after a restart |
| 14 | `ring_rotation_and_rest`: 60 crashes; `GET /v1/crashes` gives 50 per adapter, file moved aside past the limit, mode 0600, nothing deleted; state reloaded after a gateway restart | No store, no route |
| 15 | `panic_line_is_pinned`: the fake prints a 60-line backtrace after a `panicked at` line, then aborts; `panic` holds that line though the ring holds the last 20 only; the hook line stays under 1500 bytes | A 20-line tail would hold the end of the backtrace and not the message |

## 8. Phases

| Phase | Content | Lines (estimate) | Tests |
|---|---|---|---|
| 1 | `crash.rs`: record, `mask_line`, signal names, writer, ring; hooks in `on_exit`, `stop`, `fail_start`; `mxp.crashes`; `status` field | about 330 (crash.rs 230, child.rs 70, hub.rs 25, audit.rs 5) | 1, 2, 3, 4, 8, 9, 10, 14, 15: about 220 plus the fake, 70 |
| 2 | Back-off, `down`, `restart` route, `GET /v1/crashes`, config keys | about 140 (child.rs 70, hub.rs 20, rest.rs 35, config.rs 15) | 6, 7: about 60 |
| 3 | Hang record with `/proc` sample, poison, tool breaker, the hint line | about 170 (crash.rs 80, hub.rs 55, nudge.rs 20, child.rs 15) | 5, 11, 12, 13: about 100 |
| 4 | Dashboard strip, Crashes section, `mxp.status` column, events; later the `lazywebui` view | about 45 now, about 40 later | browser check on the dashboard, by hand |
| 5 | Panic hook in `mxp-core`, `core_hint`, one line per Rust adapter; optional `strip` and core limit | about 40 | the hook test of 15 |

Total about 725 lines of code plus about 450 of tests and fake. The order is by value: phase 1 alone should have shown all 3 aborts of 2026-12-24 with
their causes (`on_exit` fires whether or not a call was running; not tested); phase 2 and 3 would have stopped the repeats. Phases 1 and 2 touch `child.rs`, which the gateway work of other agents also touches: one owner at a time.

## 9. Open questions, with defaults

1. Does the first crash restart at once (back-off 1 s) or only on the next call? Default: next call (lazy, as today), 1 s gate.
2. Strikes for a poison request: 2 in 10 minutes, tool breaker 3. Default: as written; a higher number lets a crash repeat more.
3. May a model restart a `down` adapter (`mxp.restart`)? Default: no; the dashboard, REST and a user command only.
4. `RLIMIT_CORE=0` for children? Default: no, cores stay (3 cores of 14 to 342 KB cost little and held the answer); revisit if a core passes 100 MB.
5. Mask a 40-hex git hash with the generic rule? Default: yes; an offset is enough to resolve a frame.
6. Rotate at 2 MB or longer? Default: 2 MB, `limits.crash_file_mb`; files moved aside are never deleted.
7. Is an idle stop of an adapter that crashed while idle (heartbeat) shown as a crash? Default: yes, `hang_beat`, same streak.
8. Should hang detection use a per-tool deadline (today only per server and per call)? Default: no; `timeout_s` of a call already exists.
9. Where do records of the user-run (untrusted) tier differ? Default: same file, `tier` field; the bwrap exit code question stays NOT CHECKED until a test runs one.

What was not checked: no code compiled, no test run; the bwrap exit code; the cause of the audit versus `calls` volume gap; `strip` and symbol names; the cost of masking and of
`force_capture`; whether `lines()` grows without a limit on one endless line.
