# bstruct widget and on/off switches

Design only (2026-12-24), nothing in `crates/` is changed. Row: "bstruct widget and on/off switches (skill, hook, eval,
task)" in [ROADMAP.md](ROADMAP.md). Sources read today: `crates/adapters/MAIN/bstruct` (985 lines), `rest.rs` (1,076),
`hub.rs`, `catalog.rs`, the codemode switch `switch.rs` (176), `dashboard.html` (223), [PUSH.md](PUSH.md),
[LAZYWEBUI.md](LAZYWEBUI.md), and `calls.db` for counts only (server, tool, ok; no arguments, no text).

User wish, 2026-12-24: bstruct has no widget, so nothing shows that it is used. He wants to switch a skill, hook, eval or
task off and on in the dashboard, so that the agent never needs to edit code to block one; the model must not flip these
flags itself. Also braindumps with category, time, status (open, done, dropped) and search, as a kind inside bstruct.

## 0. Decisions in one table

| Question | Decision | Sure? |
|---|---|---|
| Where does the flag live | Own table `switches` (key: name) plus append-only `switch_log`; not a column on `recs` | sure (section 2) |
| What the model sees of an off record | Not in `find` lists; `get` and `put` answer one line `off by user`; `find` adds a footer only when an off record matched | likely |
| Who may write | New tool `bstruct.switch`, flagged `ui_only`: the hub refuses it unless the call came with the dashboard cookie session | sure for the token and bridge doors, NOT CHECKED against a script with network (section 3) |
| How hooks honour it | bstruct writes `off.json` next to the database at every flip; a 25-line guard script and one PreToolUse hook read it | likely |
| Widget | `crates/adapters/MAIN/bstruct/widget.js`, plain like the codemode widget now, a lazywebui tree later | likely |
| Tasks and braindumps | Kinds in bstruct, state in the side table `tasks` of PUSH.md section 7, plus `category`; `gone` there is renamed `dropped` | likely |
| Size | about 1,800 lines in 5 phases (section 7); phases 1 and 2 need no UI | guess |

## 1. What bstruct holds today

Tools: 4 (`find`, `get`, `put`, `rate`; `tools.json`). The brief and the ROADMAP name a `bstruct.sql`: it is not in the
live gateway (1 call in `calls.db`, 1 failed, `tool not found`) and `main.rs` has 4 tool handlers, so the schema below is
read from `store.rs` (const `SCHEMA`), not from `bstruct.sql`.

| Table | Columns | Note |
|---|---|---|
| `recs` | id, name, version, kind, about, tags, requires, priority, body, hash, deleted, ts (12); UNIQUE(name, version) | one row per version; delete is a marker row with `deleted=1` |
| `rec_fts` | FTS5 over name, about, tags, body | current version only |
| `rates` | id, name, score, note, who, ts | 0 ratings today (ROADMAP row, same day) |

Rows per kind, from `bstruct.find kind=X` on the live store (current records, each name once): `skill` 177, `hook` 0,
`eval` 0, `playbook` 0. `task` and `braindump` are not kinds yet (`KINDS` has 4 entries; `put` refuses others). Of the 177,
about 129 are parts `name/part` of priority 9 (PUSH.md count on a copy of 178 rows; not re-counted).

Who reads it: `hooks/` holds 2 scripts (`prefer-mxp` 6,884 B, `subagent-mxp` 2,033 B); 0 read the database, 1 line of
`prefer-mxp` names `bstruct.find` as advice text. `crates/mxp-core/src` has 0 mentions of bstruct. The user's
`session-start` hook (outside this repo, per PUSH.md) tells the model to load priority-0 skills with Claude Code's own
Skill tool, which never asks bstruct. So today a switch stored in bstruct would change nothing for that path: a hook
must carry it (phase 3).

Usage, `calls.db`, 3,058 rows over 3.94 days (2026-12-20 to 2026-12-24):

| Tool | Calls | Failed |
|---|---|---|
| bstruct.find | 22 | 0 |
| bstruct.put | 4 | 0 |
| bstruct.get | 0 | 0 |
| bstruct.rate | 0 | 0 |
| bstruct.sql | 1 | 1 |

That is 27 of 3,058 calls (0.88 percent), against 210 for mem0 (6.9 percent). Nobody loaded a digest through `get` in
3.94 days: this is the number the widget exists to show. `calls.db` has no record name (columns ts, server, tool, ms, ok,
bytes), so "last used per record" cannot come from it; bstruct has to count its own uses (section 4).

## 2. The data change: a `switches` table, not a column

Two options, one chosen.

| | A. `recs.enabled INTEGER DEFAULT 1`, `enabled_by`, `enabled_at` | B. table `switches` + `switch_log` |
|---|---|---|
| Unit | a row of `recs` is one VERSION (UNIQUE(name, version)) | a NAME |
| New version | `put` inserts a row with 9 listed columns (`store.rs`, `put`); a new column defaults to 1, so the next `put` of an off skill silently turns it on (4 `put` calls in 3.94 days) | untouched, the name stays off |
| Delete marker | copies 9 listed columns, same loss | untouched |
| Old database | `ALTER TABLE ... ADD COLUMN` has no `IF NOT EXISTS` in SQLite: the second start fails with "duplicate column" unless guarded, and `Store::open` returns that error, so the adapter does not start | `CREATE TABLE IF NOT EXISTS` runs every start, idempotent; an old binary ignores the table |
| History | needs a second table anyway | the log is the table |
| Hooks and tasks | a hook seen only on disk has no `recs` row; a task lives in the side table `tasks` (PUSH.md 7) | one key space for skill, hook, eval, task, braindump |

Choice: B. Sure, because the version problem is in the code as read.

```sql
CREATE TABLE IF NOT EXISTS switches(
  name TEXT PRIMARY KEY, kind TEXT NOT NULL, enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
  by TEXT NOT NULL, at TEXT NOT NULL, why TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS switch_log(
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL, enabled INTEGER NOT NULL, by TEXT NOT NULL,
  at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')), why TEXT NOT NULL DEFAULT '', via TEXT NOT NULL DEFAULT 'dashboard');
CREATE INDEX IF NOT EXISTS switch_log_name ON switch_log(name, id);
CREATE TABLE IF NOT EXISTS uses(name TEXT NOT NULL, ts INTEGER NOT NULL, how TEXT NOT NULL);  -- get, hook, push
CREATE INDEX IF NOT EXISTS uses_name ON uses(name, ts);
```

No row means on. `by` is the first 8 characters of the dashboard session (what `rest.rs` `by()` already puts in the
audit), `at` the time, `why` the optional line the user typed. A flip is one transaction: upsert `switches`, insert
`switch_log`; a flip to the state it already has writes nothing. A part `name/part` is off when its own row or its
parent's row says off.

Rule that comes from the graphify crash (release builds use `panic = "abort"`, `CRASHLOG.md`, so any panic is a
SIGABRT): every query on `switches`, `switch_log`, `uses` and `tasks` goes through one helper that returns the default
(everything on, no history, zero uses) when the statement fails, and no `unwrap` or `expect` on `prepare`. The existing
reads in `store.rs` already swallow errors (`let Ok(..) else`); the new ones keep that shape.

How an off record looks to the model:

| Door | Today | After |
|---|---|---|
| `find` | lists it | not listed. If an off record matched the words, one footer: `off by user: rules/identity` (at most 120 B, at most 3 names) |
| `get NAME` | digest, outline | `NAME is off by user (2026-12-24). Not loaded. Do not re-create it; ask the user to switch it on in the dashboard.` (about 130 B, no text of the record) |
| `put` on that name | saves a new version | refused with the same line. The name stays off after a new version either way |
| `push` / `triggers` (PUSH.md) | not built | rows with an off name are left out of the table |
| `task next`, `list` | not built | an off task is skipped by `next` and by the start block; `list` shows it with `off` |

Reason for a stub instead of silence: a model that finds nothing re-creates the record with `put`, or reads the same
file from disk. One line costs about 130 B and only when it is asked for. The skill file on disk stays; the PreToolUse
hook (phase 3) denies Claude Code's own Skill tool for an off name, with the same line.

For hooks that do not go through MXP: at every flip bstruct writes `off.json` (`{"v":1,"at":"...","off":["rules",
"hook:prefer-mxp","t12"]}`, temporary file then rename, same as `adapters-off.json`) into its data folder. The guard
`hooks/mxp-switch NAME` exits 1 when NAME is in it. A hook script gets one first line `mxp-switch hook:NAME || exit 0`
(one-time edit; the user keeps 35 hook files outside this repo per the ROADMAP, not counted by me). An eval runner
skips a `.case` the same way; the runner is in the skills repo and NOT CHECKED. A file that is missing or unreadable
counts as all on, like `adapters-off.json`.

## 3. The write path: who may flip

What the code does today (read, not run):

- The widget runs in a frame, calls `own.call(tool, args)`, the shell posts `/v1/call` with the HttpOnly session cookie
  and the `x-mxp-csrf` value, and no `x-mxp-token` (`dashboard.html` lines 199 to 218; a widget may only call its own server).
- `rest.rs` `call`: a request with a token header goes to `call_via` (user = false, the block list applies); without it,
  `call_user` (user = true, the block list does not). A wrong token is not rescued by a cookie (test at line 762).
- The gateway of a model client sends the token, so every `mcp__mxp__call` is `user = false`. Trusted children and
  codemode's bridge call with `via`, also `user = false`.
- Precedent: the block list is writable only without a token header (`user_only`, "a token, a script or a tool cannot").
- Finding: the codemode switch `adapters action=set` and `tool action=set` is an ordinary tool. A model can reach it
  through the gateway; the only barrier is the sentence "prefer the dashboard" in its description. Whether a rule
  blocks it is NOT CHECKED. Not changed here (open question 7).

Design: a flag `ui_only` on the tool, in the tool object bstruct prints (`annotations`; `catalog.rs` keeps the whole
tool object, so no manifest format changes; that the key survives the cached manifest file is NOT CHECKED).
`call_inner` in `hub.rs`: `if ui_only(server, tool) && !user { refuse }`, checked before the block list, also when `via` is
set. `search` and `describe` leave the tool out for a non-user caller. For a user call the hub sets the argument `by`
from the cookie prefix and overwrites any value sent, since a stdio child cannot know who called. About 65 lines.

Why not the other two:

| Option | Verdict |
|---|---|
| A token only the dashboard holds | the page must then carry a secret; `rest.rs` has a test that the page never contains the token. The cookie session is already that credential |
| Own REST route `/v1/bstruct/switch` like `/v1/rules` | `rest.rs` would know bstruct (0 mentions today); every later switch (tasks dropped, adapters) needs another route. The flag is one line per tool |

Can a model forge it? By door:

| Door | Credential | `user` | Flip? |
|---|---|---|---|
| `mcp__mxp__call`, any gateway | token | false | refused (test 5) |
| codemode bridge, trusted child | `via` | false | refused (test 6); `judged()` counts a script of a user call as the user's for the block list, the flag must not copy that |
| codemode run with `net` off | none reachable (`--unshare-net`, ISOLATION.md) | n/a | cannot reach the port |
| codemode run with `net` on, a script that does `GET /` and `POST /v1/call` itself | `GET /` hands a cookie and the CSRF value to any local client; `Origin` is a header the script sets | true | would work. NOT CHECKED in a live run, reasoned from the `rest.rs` header comment. The block list has the same hole |
| the model's own Bash, Edit or sqlite on the database file | file rights of the user | n/a | not stopped by the gateway at all; `prefer-mxp` is advice, whether it denies is NOT CHECKED |

So `ui_only` stops the normal door and slips, and is not a boundary against a model that scripts the browser handshake or
writes the file. Two cheap additions: the widget compares `switches.at` with the last `switch_log` row of each name and
shows `changed outside the dashboard` on a mismatch (about 15 lines, catches a direct file write); and an optional rule
that refuses cookie calls to `ui_only` tools while a non-user run with `net` on is in flight (`hub.rs` already keeps
that list in `flight()`; about 20 lines; open question 3).

## 4. The widget, in lazywebui terms

A bstruct tab appears when the server config names `widget = ".../bstruct/widget.js"` (one line the user adds to the
live config; not touched here). Until lazywebui exists it is plain JavaScript in the style of the codemode widget
(405 lines, test file 454 lines, 10 fake-DOM tests per the ROADMAP); the tree below is what the port to `lw.widget` builds.
It needs one new read tool, `list` (not `ui_only`): `kind`, `q`, `tag`, `state` (on, off, all), `page`, `as=json`, one
call per tab, rows with name, kind, priority, tags, about, enabled, by, at, uses 7 d, last use.

```
topbar tabs=[skills 177, hooks 0, evals 0, tasks 0, braindumps 0, log]   badge = count, chip "off 3" when any is off
  tiles   [records 177] [on 174] [off by you 3] [used in 7 d 0] [never used 177]
  search  ph="name, about, tag" act=find wait_ms=300        select state (all, on, off)  select tag  select sort (name, last use, priority)
  table   cols=[switch, name, p, uses 7 d, last use, about]
    row k=rules/identity   switch on=true act=flip arg=rules/identity      "never" for last use when uses is empty
      more: tags, requires and what is missing, version, by and at of the last flip, the line `why`
  panel "switch many"  select tag  button "switch off 12 with tag #x" ask=true (press twice)   note "one log row per name, at most 50"
  note tone=dim "Off by you: the model sees one line, not the text. Hooks read off.json."
```

| Need | How |
|---|---|
| Tabs by kind | `topbar` tabs, one `list` call per tab; the `log` tab is `switch_log` newest first (name, on or off, by, time, why) |
| Counts | `tiles`; counts are over current records only, deleted markers excluded |
| Last used | `uses(name, ts, how)`: `get` writes `how=get`; the PostToolUse hook for Claude Code's Skill tool calls `bstruct.touch` (token door, not `ui_only`: it only counts) with `how=hook`; push (PUSH.md) writes `how=push`. Hooks have no last use in phase 4 (shown `-`), a guard that writes per hook call would add one row per tool call |
| Switch per row | `switch` node (`role=switch`, `aria-checked`); `act=flip` calls `bstruct.switch {name, enabled}`; a failed call turns the switch back and shows the refusal text |
| Bulk off by tag | the `tag` filter of `find` expands to names; the preview count comes from `list`; `ask: true` makes the user press twice; `switch tag=X` is one transaction, one log row per name, refuses more than 50 |
| 44 px | `lw-t` gives `min-height:44px;min-width:44px` to every node with `act`; the switch is the first cell; the plain version uses the codemode widget's `TOUCH` style |
| 360 px | one column, `table` folds each row into a card under 480 px, tiles use `repeat(auto-fit,minmax(min(100%,140px),1fr))`, no fixed width above 360 px. NOT CHECKED in a browser; the test asserts the style strings |
| Read-only look | an off row is dimmed with the chip `off by you`, never hidden in the widget; `by` and `at` in the detail |

The widget cannot call another server (`dashboard.html` line 217), which fits: every call is `bstruct.*`.

## 5. Braindumps and tasks

Both are kinds in `recs` (versioned text) plus the side table `tasks` from PUSH.md section 7 (state that changes without
a new version). Added to that design: `category`, a `created` that the widget shows, and the word `dropped`.

```sql
CREATE TABLE IF NOT EXISTS tasks(
  name TEXT PRIMARY KEY,                       -- t12 (task) or d7 (braindump), also the recs name
  kind TEXT NOT NULL CHECK(kind IN ('task','braindump')),
  status TEXT NOT NULL DEFAULT 'open' CHECK(status IN ('candidate','open','doing','blocked','done','dropped')),
  category TEXT NOT NULL DEFAULT '', project TEXT NOT NULL DEFAULT '', created TEXT NOT NULL, updated TEXT NOT NULL,
  due TEXT, closed TEXT, parent TEXT, blocked_by TEXT, owner TEXT NOT NULL DEFAULT '', ref TEXT NOT NULL DEFAULT '',
  split_into TEXT NOT NULL DEFAULT '');
CREATE INDEX IF NOT EXISTS tasks_state ON tasks(kind, status, created);
```

| Field | Braindump | Task |
|---|---|---|
| status | `open`, `done`, `dropped` (PUSH.md `raw` is `open` with `split_into` empty, `split` is `open` with `split_into` set and a chip `split 3`) | the six values; `candidate` (written by `split`) is never pushed |
| category | one of `idea`, `bug`, `question`, `design`, `chore`, `other`, free text allowed, taken from a `#cat-X` tag when imported | same |
| created, updated | set by the store, UTC, shown local | same |
| due | not used | `YYYY-MM-DD`, sorts `next` |
| search | `find kind=braindump` over the whole text (FTS5 already indexes `body`) | `find kind=task` |

Views (tabs `tasks`, `braindumps`): status chips (default `open`), category select, sort `created` newest first or `due`
first, the search box, tiles `open N`, `due in 7 d N`, `braindumps not split N`. A row shows created date, category chip,
status chip, first line. Who may change what: the model may add, set `open`, `doing`, `blocked`, `done` (with `ref` to the
commit or row); `dropped` and the switch are `ui_only` (open question 5). A braindump text is stored whole and never
pushed (PUSH.md 7).

Migration from the current notes (a dry run first, nothing written until the user says so):

| Source | Today | Plan |
|---|---|---|
| `docs/ROADMAP.md` | 5 tables, about 92 rows (97 lines start with `\| `, 5 are headers; not parsed, counted by grep); 8 lines contain "braindump" | `put action=import path=docs/ROADMAP.md as=task dry=true` prints counts and 5 samples. Section P0 to P3 gives priority 0 to 3; status word `running` to `doing`, `ready` to `open`, `waiting` and `decide` to `open` plus tag `decision`, `later` to `open`; a row with "braindump" becomes kind `braindump`, category `idea`; the Done section becomes `done`. Each gets `ref=roadmap:<hash of the first 40 characters>` so a second run changes nothing |
| `todo.md`, `questions.md` | named in PUSH.md; 0 of 2 exist in the repo root | same import, skipped when the file is absent |
| mem0 facts that are braindumps | NOT CHECKED, count unknown | not moved in bulk; the user picks in the widget later |
| notts boards | NOT CHECKED | not touched |

ROADMAP.md stays the human list. Whether it is generated from the store is the open row in PUSH.md.

## 6. Tests, each with the failure it has today

Rust unless named. "Today" = what happens on the current code.

| # | Test | Failure today |
|---|---|---|
| 1 | `find_leaves_out_an_off_name_and_adds_the_footer` | no `switches` table; `find` lists every record, 177 of 177 |
| 2 | `get_of_an_off_name_is_one_line_without_text` | `get` returns the digest (1,485 B for `code`) |
| 3 | `put_on_an_off_name_is_refused` | `put` writes a new version (4 `put` calls in the log, all accepted) |
| 4 | `a_new_version_keeps_the_switch` | with a column on `recs` the new row would be on; pins design B |
| 5 | `a_token_call_to_switch_is_refused` (hub, fake adapter) | no `ui_only`: any token call reaches the tool (the codemode `adapters set` is that case today) |
| 6 | `a_bridge_call_to_switch_is_refused` | a call with `via` is judged by the block list only, and a user-started script counts as the user's |
| 7 | `search_and_describe_hide_switch_from_a_token` | the catalog lists every tool of a server, 4 of 4 for bstruct |
| 8 | `a_cookie_call_flips_and_the_log_names_the_session` (REST, cookie plus CSRF) | no route to a flip; `by` would come from the client, so the test sends a forged `by` and expects the cookie prefix |
| 9 | `a_flip_writes_one_history_row_and_a_repeat_writes_none` | no history table; the codemode switch keeps the state in a file with no history |
| 10 | `concurrent_flips_end_in_the_last_logged_state` (8 threads, one name, 200 flips) | no table; a single connection behind a mutex plus `busy_timeout=2000` is expected to hold, NOT CHECKED with a second process |
| 11 | `an_old_database_without_the_new_tables_opens_and_everything_is_on` | a binary that needs a column or table that is not there fails at the first query; here `open` must create them and the 177 records must answer |
| 12 | `a_table_dropped_at_run_time_answers_instead_of_abort` (subprocess, exit status must not be 134) | the graphify class: release has `panic = "abort"`, a missing table or column became SIGABRT, 3 cores on 2026-12-24 |
| 13 | `the_guard_exits_before_the_hook_does_its_work` (bash, fake `off.json`) | no guard, no `off.json`; a hook runs whatever bstruct says |
| 14 | `the_skill_pretool_hook_denies_an_off_skill_with_the_one_line` (bash) | Claude Code's Skill tool never asks bstruct (`session-start` uses it directly) |
| 15 | `widget_switch_row_is_44px_fits_360px_and_bulk_off_asks_twice` (Deno, fake DOM) | no widget; the codemode widget has the same checks as style assertions, 10 tests |

Red first: each test is written and seen failing on the current code (no table, no flag) before the code goes in.

## 7. Phases

| Phase | Content | Lines (guess) | Tests |
|---|---|---|---|
| 1 | `switches`, `switch_log`, `uses`, `off.json`, the safe-query helper, `find`/`get`/`put` honour it, tool `list` with `as=json`, `touch` | `store.rs` +140, `main.rs` +110, `tools.json` +40, tests +180 = 470 | 1 to 4, 9 to 12 |
| 2 | `ui_only` in `hub.rs` and the catalog, `by` injection in `rest.rs`, tool `bstruct.switch` (name, tag, kind, enabled, why) | hub +30, rest +15, catalog +20, bstruct +60, tests +120 = 245 | 5 to 8 |
| 3 | `hooks/mxp-switch` guard, PreToolUse hook for the Skill tool, PostToolUse `touch` | 25 + 40 + 20, tests 70 = 155; plus one line per hook file the user keeps (35, NOT CHECKED) | 13, 14 |
| 4 | `widget.js`: tabs skills, hooks, evals, log; tiles, search, switch, bulk off, mismatch warning | 330, test 160 = 490 | 15 |
| 5 | `tasks` table, kinds `task` and `braindump`, `task` and `dump` tools (shared with the PUSH.md tasks phase), import with dry run, tabs tasks and braindumps | store +120, tools +90, widget +150, import +90 = 450 | 8 more (status, category, import twice is a no-op) |

Total about 1,810 lines. Order: 1, 2 (no UI, the model-proof part), then 3, 4, 5. Phase 2 also decides whether the codemode
switch gets the flag (open question 7).

## 8. Open questions, each with the default

| # | Question | Default |
|---|---|---|
| 1 | An off record: stub line or silence | stub line (section 2) |
| 2 | `put` of an off name: refuse, or save and stay off | refuse |
| 3 | Refuse cookie calls to `ui_only` tools while a non-user run with `net` on is in flight | no; measure first, add if a forged flip shows up in the audit |
| 4 | Does a switch on `rules` cover `rules/identity` and the other parts | yes, a part may also have its own row |
| 5 | `dropped` and the switch user only, `done` open to the model | yes |
| 6 | Bulk limit per call | 50 names |
| 7 | Give the codemode `adapters action=set` and `tool action=set` the same flag | yes; it changes live behaviour, so the user decides |
| 8 | Hooks and evals not yet in the store (0 rows today): import their names as records first (ROADMAP row on SQL over the skill base, step 3) | yes, name and first comment line only, scanned for secrets, never the script text |
| 9 | Retention of `uses` | 90 days, older rows moved to a `uses_old` table, not deleted |

## 9. Not checked

`ui_only` surviving the cached manifest; a script with `net` on forging the cookie handshake; whether `rest.json` is
masked inside codemode; whether the rules block `adapters action=set`; the hook files outside this repo and the eval
runner; concurrent flips from a second process; the widget in a real browser at 360 px; the count of mem0 facts that are
braindumps. Line counts of phases are guesses from the size of the codemode switch (176 lines) and widget (405).
