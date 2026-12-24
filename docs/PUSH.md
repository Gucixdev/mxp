# Push layer: bstruct hands skills, tasks and braindumps to the session by itself

A design, nothing in it is built. Measured on 2026-12-24 on one machine (12 cores, other agents running at the same
time, so timings are noisy); sources are the code in this repository, a copy of the live bstruct database taken
read-only, a temporary daemon on port 9293 with its own state folder (the live daemon and ports 9191 and 9192 were not
touched), the structured fields of the session transcripts (tool names and the `Skill` argument, no message text), and
the Claude Code, Codex, Qwen, Kimi and MCP docs read through `adapters.context7`. How sure: the measurements are firm
for what they measure (one run each, small samples); the design choices are my reading, medium. The usage measurement,
chunks and `find` quality are in [SKILLS.md](SKILLS.md); this file is about delivery. Rows: "bstruct push layer",
"tasks + braindumps" in [ROADMAP.md](ROADMAP.md).

The user's rule: the gateway pushes by itself for every client (Claude Code, Codex, Qwen, Kimi); hooks are an optional
control layer on top, off unless installed.

## 1. What exists today

| Piece | Where | State |
|---|---|---|
| `instructions` | `crates/mxp-core/src/gateway.rs:196`, an argument of the `#[tool_handler]` macro | one static string, 505 B, names codemode, graphify, gitforge, mem0; the word `bstruct` is not in it (0 hits in `gateway.rs`, `nudge.rs`) |
| `nudge.rs` | 119 lines; called at `hub.rs:437` (`nudge::hint`), attached at `hub.rs:459` | only `codemode.run` bash (grep, find, cat of source, curl, git); the throttle `SEEN` is one global map keyed by the hint text, 120 s, so it knows no session |
| Session start hook | `session-start` (SessionStart, 1 of 4 hooks on that event) | prints "Load the priority-0 skills now: claude code karpathy rules workflow", the built-in Skill tool; never mentions bstruct |
| MXP start text | `subagent-mxp` (SessionStart, SubagentStart) | under 1,500 B, lists codemode, graphify, forge, mem0, context7; no bstruct |
| Per prompt | `UserPromptSubmit` runs only the notts recorder | no skill delivery |
| bstruct | 4 tools, 934 lines | pull only. 178 rows in the copy: 7 of priority 0 (32,501 B body), 10 of priority 1, 129 parts of priority 9; no `private` flag, no triggers, no task or dump kind |

## 2. Findings that shape the design

### 2.1 The gateway sees calls, not the prompt and not the client's own tools

In 108 transcript files (2026-11-23 to 2026-12-24, subagents included) 3,904 of at least 40,062 tool calls went through
`mcp__mxp__call`: at most 9.7%. Bash alone was 28,986. Before the 82 loads of non-priority-0 skills the three previous
calls were Bash in 113 of 246 slots and a gateway call in 5. These sessions began before the ban on raw tools of
2026-12-24; for a session that obeys the ban the share should approach 100% (NOT CHECKED). Consequence: the gateway can
push on "the model is about to do X through MXP", never on "the user asked Y". Only a client hook sees the prompt.

### 2.2 Ranking free text taken from a call does not work

A copy of the live database, the real FTS5 index with the weights of `Store::find` (name 10, about 5, tags 3, text 1),
14 call patterns written from this repository's own work (forge commit and push, `pubcheck`, cargo test, graphify, mem0,
font edit, README write, context7, Blender, `bstruct.put`, deno test, web read, `rm`). The right record is my judgement
(`target-dev/push-design/score.py`, `score2.py`, not committed).

| Words taken from the call | Right record in top 3 | Top 1 |
|---|---|---|
| server and tool names only | 7 of 14 | 3 of 14 |
| plus argument words | 8 of 14 | 4 of 14 |
| plus project folder | 8 of 14 | 5 of 14 |

Those counts are inflated: they count records the session already has (priority 0 and `mxp-usage`). In the top 3 of the
second row `mxp-usage` is present in 11 of 14, because its text names codemode, graphify and the rest: a tool name
pulls the record about tools. Second pass, records already pushed are excluded and a call with nothing left to teach
should stay silent (9 calls with a right unseen record, 5 where silence is right):

| Words | Right push | Push where silence is right |
|---|---|---|
| argument values and project folder | 2 of 9 | 5 of 5 |
| plus a 10-entry tool-to-topic map | 3 of 9 | 5 of 5 |

The scores do not separate the cases (a wrong push scored 11.10, a right one 8.44). Decision: no free-text guess in the
gateway. A record is pushed because it carries a trigger (section 4.3). Free text stays for the hook, which has the
prompt, and for `bstruct.find`, measured in SKILLS.md at 9 of 10 phrases and 24 of 30 on an independent set.

### 2.3 Latency, temporary daemon, release build, loopback

| Step | Result |
|---|---|
| first `bstruct.find` after the daemon starts (child spawn, DB open) | 580 ms |
| warm `find`, `limit=3`, REST call with curl, n=20 | median 1.10 ms, max 1.33 |
| warm `get name=rules`, n=10 | median 0.70 ms, max 5.45 |
| a hook-shaped script (bash, 3 `jq`, 1 `curl`, one `find`), n=30 | median 30.0 ms, p95 50.4 |
| the same with `find` plus 3 `get` (4 calls), n=30 | median 105.1 ms, p95 151.5 |

A bstruct child stops after 300 s idle (`idle_s`), so a first prompt after a pause can pay the 580 ms. One `push` tool
call, not four, is the budget that fits (section 5). Claude Code runs a `UserPromptSubmit` hook before the model sees
the prompt (default timeout 30 s; a timed-out hook's output is discarded), so 3 s is set below.

### 2.4 Sizes against the caps

| Item | Bytes |
|---|---|
| `about` lines of the 6 current priority-0 records (claude 212, code 339, karpathy 392, rules 346, rules/only-mxp 164, workflow 294) | 1,747 (2,257 with `mxp-usage` 510) |
| their digests (324, 1,180, 385, 74, 132, 76) | 2,171 (2,501 with `mxp-usage` 330) |
| the "always" chunks proposed in SKILLS.md | 8,318 |
| Claude Code limit on server instructions | 4,096 characters (2,048 before v2.1.296); text after the cut is not seen |
| Claude Code limit on hook `additionalContext` and plain stdout | 10,000 characters each; over it the output goes to a file with a 2,000-character preview |
| Codex | instructions "alongside tool metadata", "keep the most important details in the first 512 characters" |

8,318 B does not fit in 4,096, so the gateway alone cannot push the full always set at connect. It pushes an index at
connect (about 2,000 B) and the chunk text in the first reply (section 4.2); a hook can push all of it.

## 3. Channels

| Channel | Fires when | Sees | Cap | Needs |
|---|---|---|---|---|
| `instructions` | the client connects (initialize) | project folder, client name | 3,600 B (limit 4,096) | gateway only |
| first-call block | the first call of a session | same, plus the call | 3,000 B once | gateway only |
| nudge line | any later call, after its result | server, tool, arguments, project, session history | 400 B per reply, one per reply | gateway only |
| `UserPromptSubmit` hook | the user sends a prompt | the prompt, project, session id | 3,000 B | client hook, optional |
| `SessionStart` hook | start, resume, clear, compact | project, session id | 9,000 B | client hook, optional |
| dashboard chat | the user types in the dashboard | the user's message | n/a | see section 10 |

## 4. Gateway push (design 0, no hook)

### 4.1 `instructions` built at connect

`gateway.rs:196` stops being a literal. The `#[tool_handler(..., instructions = "...")]` argument is replaced by a
hand-written `get_info` in `impl ServerHandler for Gateway`; whether `rmcp` lets the macro keep `call_tool` and
`list_tools` while `get_info` is written by hand is NOT CHECKED (the fallback is building the `ServerInfo` once in
`main` and passing it in). The text:

```
<the 505 B static text, one added sentence about bstruct, about 110 B>
bstruct (the user's skills, tasks): find words -> get NAME. Standing records:
- NAME vN: about line (one per priority-0 record, 1,747 B for six)
Open tasks, project NAME: tNN doing: title / tNN P0: title ... (at most 5, 700 B)
```

Cap 3,600 B for the whole string (config `[push] instructions_cap`, hard maximum 3,900), counted in bytes, which is at
least the character count, so the 4,096-character limit holds. Expected size with the six records and five tasks:
about 3,100 B (arithmetic, not built). The build asks the daemon (`GET /v1/push/start?project=&client=`), which asks
bstruct once (`bstruct.push event=start`). Budget 400 ms. Over it, or bstruct cold and slow (580 ms measured), the
string is the static 505 B plus the last good block from `push-start.txt` in the state folder, written after every
successful build. The proxy's own folder is the project (NOT CHECKED that Claude Code starts the MCP process in the
project folder; `Who.project` is documented as the client's folder).

Does a client refresh `instructions` after the start? Claude Code docs: a `list_changed` notification refetches tools,
prompts and resources (interactive sessions; only the tool list with `-p` and the Agent SDK); instructions are not
listed: NOT CHECKED. Codex: "the server sends instructions only in its initialize response; ... restart the server to
apply the new value". MCP spec 2025-06-18 puts `instructions` in the initialize result only. The 2026-07-28 spec drops
initialize for `server/discover`, which returns `instructions` with `ttlMs` and `cacheScope`, so a refresh by time is
possible there; no client of the four is known to speak it (NOT CHECKED). Design rule: instructions are a snapshot at
connect; whatever changes during a session (a task, a new record) travels by the nudge or a hook.

### 4.2 First-call block

On the first call of a session (not `status`, not `search`), `hub.rs` appends one text block: the always chunks that fit
3,000 B, from `bstruct.push event=first`. It closes the gap of 4.1 for clients without hooks (3,000 B against the
8,318 B set; the rest is reachable with `bstruct.get`). Config `[push] first_call = "on"|"off"`, default on; off for
the `client` names listed in `[push] hook_clients`, where a SessionStart hook already did it.

### 4.3 Nudge on any call, by triggers

A new column `triggers` on `recs` (and a `put` argument): space-separated words, set by the author.

| Trigger | Matches | Weight |
|---|---|---|
| `tool:forge.change`, `tool:forge.*` | server.tool, exact or glob | 10, 7 |
| `cmd:cargo`, `cmd:git` | first word of a command in `codemode.run` code (the `words()` of `nudge.rs`, and the parser behind the Commands tab) | 6 |
| `word:license` | a word in a string argument (the words of 2.2, stop words dropped) | 2 |
| `proj:mxp*` | the project folder | 3 |

A record is pushed when its summed weight is at least 6 and at least one `tool:` or `cmd:` trigger matched; `word:` and
`proj:` alone never push (2.2: they are what fails). Ties: lower priority number, then higher average rating, then
older. Free-text matching is off (`[push] free_text = "off"`), kept as a switch only so it can be measured later.

The gateway does not ask bstruct per call. It keeps a table in memory: one row per record that has triggers or flags
(id, version, `about` cut to 160 B, flags, triggers), loaded by a new tool `bstruct.triggers`, refreshed on the first
call of a session, after any `bstruct.put` the hub sees, and every 300 s while bstruct is running; a copy is kept in
`push-table.json` for a cold start. Matching is a loop over at most 200 rows (about 100 microseconds, estimated, not
measured), so the hot path adds no child call. Per session (`Who.id`, a random UUID per gateway process) the hub keeps
`seen` (record ids), `sent`, `off` and the time of the last push. A record is pushed once per session; one line per
reply; at most 6 per session (`[push] per_session`); at least 20 s between pushes. A `bstruct.get` or `find` the
session itself makes marks the record seen. Calls with `via` (codemode's own bridge) and calls made by the dashboard
(`user = true`) get nothing.

The line:

```
push [bstruct skill conventions v1 p1, 1a2b3c4d]: <about, at most 160 B> -> bstruct.get name=conventions
```

Budget 400 B. The marker carries the source, kind, record, version and the first 8 characters of its hash.

### 4.4 Off switches and counters

- Config: `[push] nudge`, `first_call`, `instructions` each `"on"` or `"off"`; `[push] allow = [client names]`;
  environment `MXP_PUSH=off` turns everything off for a daemon.
- Per session: a built-in tool `mxp.push action=off|on|status` (next to `mxp.agents`, `mxp.rules`; `hub.rs`
  `call_builtin`), keyed by `Who.id`.
- Counters: SQLite table `pushes(ts, session, client, project, channel, rec, version, bytes, trigger)` in `calls.db`,
  and a `push` object in `/v1/status`: sent, bytes, off, per channel, last 5. The Overview stats tile shows "pushed N,
  B bytes". The Commands tab belongs to the codemode widget, which reads `codemode.db`, not `calls.db`; how a widget
  reads gateway state is NOT CHECKED. Default: the widget fetches `GET /v1/push` (counts per trigger and per command
  word) from the page's own origin and shows a "pushed" column; if that is not possible, the Overview tile is the
  counter and the Commands tab gets the column later.

### 4.5 What each change touches

| File and function | Change | Lines |
|---|---|---|
| `gateway.rs:196` | literal becomes `get_info` built from the push start block; test `instructions_say_what_replaces_the_shell` keeps passing | 45 |
| new `push.rs` | table, `Session` state, `pick`, `clean`, `render`, counters | 220 |
| `hub.rs` `call_inner` (437 to 465) | call `push::pick` next to `nudge::hint`; first-call block; `bstruct.push` special case (seen in, ids out) | 40 |
| `nudge.rs` | `hint` keeps its codemode rules; the global `SEEN` map moves to per-session state | 25 |
| `hub.rs` `call_builtin` | `mxp.push` | 30 |
| `rest.rs` | `/v1/push/start`, `/v1/push`, `push` in `/v1/status` | 45 |
| `config.rs` | `[push]` section | 30 |
| bstruct `store.rs`, `main.rs`, `doc.rs` | `triggers` column and migration, tools `triggers` and `push`, secret scan | 260 |

## 5. Hooks (design 1, optional)

Two scripts and one tool, nothing installed by default. The tool is `bstruct.push` (the one the gateway uses):
arguments `event` (start, prompt, first), `project`, `prompt`, `session`, `cap`; the result is a text, plus the ids it
showed so the hub can fill `seen`.

- `UserPromptSubmit`: `bstruct.push event=prompt` runs `find` over the prompt (SKILLS.md 6.3: stop words, OR query,
  at most 2 chunks per record), takes the top 3 digests or chunks not yet seen, `requires` resolved and the missing
  ones named, cap 3,000 B, one call.
- `SessionStart` (matcher `startup`, `resume`, `clear`, `compact`): `event=start` with the always chunks (cap 9,000 B)
  and the open tasks of the project.
- Claude Code has a hook type `mcp_tool` that calls a tool of a connected MCP server through the client's own
  connection:

```json
{"type": "mcp_tool", "server": "mxp", "tool": "call", "timeout": 3,
 "input": {"tool": "bstruct.push", "args": {"event": "prompt", "prompt": "${prompt}", "project": "${cwd}"}}}
```

  The tool must answer with one text item that holds only the hook JSON
  (`{"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": "..."}}`), so the hub adds no
  nudge line to `bstruct.push` (test below). Facts from the docs: at launch `SessionStart` skips `mcp_tool` hooks (no
  MCP client yet), so launch needs a `command` hook, while `/clear` and compaction can use `mcp_tool`; a top-level
  `additionalContext` is ignored, it must sit in `hookSpecificOutput`. Whether `${prompt}` is substituted inside the
  nested `args` object is NOT CHECKED (the docs say string values of `input` support it, nesting is not stated).
- Authentication. `mcp_tool`: none, the call rides the client's own MCP connection to `mxp`; no token is read or
  printed, and the hub sees the same `Who.id` as the model's own calls, so `seen` is shared with the nudge. `command`
  hook (`hooks/push-hook`, bash, about 70 lines, written like `mem0/hooks/recall.sh`, whose 15 checks use a fake
  daemon): reads port and token from `rest.json`, passes the token to curl through a config on stdin (never argv,
  never stdout), talks to 127.0.0.1 only, exits 0 with no output on any failure. Its `Who` is the REST caller, not the
  session, so it sends `session` (the client's id) and the hub keeps a second `seen` for it; a record can then arrive
  once by hook and once by nudge. The token file is readable by any process of the user; a narrower credential
  (a separate key that may call only `bstruct.push`) is an open question.
- Budget: warm one call 30 ms median, 50 ms p95 as a script (2.3); `timeout` 3 s in the hook entry; cold bstruct
  580 ms (the gateway starts it when a session connects, 4.1, so the first prompt is warm). Not measured: the
  `mcp_tool` path (needs a client), the full hook run inside Claude Code.
- Other clients (docs): Codex, Kimi and Qwen all have `UserPromptSubmit` and a stdout or `additionalContext` path
  ([SHARED-SKILLS.md](SHARED-SKILLS.md)); only the `command` form is assumed for them. Qwen wraps the context in a tag
  and drops an identical block it already delivered in the session; Kimi hooks default to 30 s and fail open.
- Control a hook adds: per prompt retrieval, per project switch (`MXP_PUSH_PROJECTS=...` or the `[push]` allow list
  by folder), a stricter cap, and a no-op env `MXP_PUSH=off`. Blocking or asking on a rule is out of scope here (row
  "bstruct hooks that act").

## 6. Feedback loop

The gateway cannot read the model's text, so "use" is defined on what it can see.

| Level | Meaning | Source |
|---|---|---|
| pushed | the record was delivered | row in `pushes` |
| opened | the same session called `bstruct.get` on it (or a part of it) within the next 10 calls after the push | hub sees the call |
| rated | the session called `bstruct.rate` on it | hub sees the call |
| followed | not measurable; a record whose advice was applied leaves no trace | NOT CHECKED, no proxy offered |

`uses(rec, part, session, ts, how)` of SKILLS.md 6.1 gets `how = push, open, rate`. `rate` already moves `find` by
`(avg - 3) * 0.5`; the push pick adds only: a record with an average of 2 or less from 3 or more votes is not pushed.
The gateway never rates. A record pushed 5 or more times with 0 opens is suppressed from pushing (it stays findable)
and appears in `put action=review` as `push-ignored`: proposals `rewrite-about`, `rewrite-triggers` or `archive`
(a new version with `state=archived`, nothing deleted, record count equal before and after). Two more review checks:
`trigger-dead` (a trigger that matched 0 times in 29 sessions) and `trigger-missing` (a record opened 3 or more times
within 5 calls after the same `server.tool` in separate sessions: proposes `tool:server.tool`). The user accepts a
proposal with a normal `put`.

## 7. Tasks and braindumps

Recommendation: inside bstruct, as kinds `task` and `braindump`, with the state that changes in a side table. This
reverses my earlier reading in the ROADMAP row (a separate `tasks` server). Reasons: the push layer reads one table
and one tool, one `seen`, one trigger scheme, one cap; a task that cites a skill (`ref`) is one query, not two
servers; the user later widened the idea to one store with kinds. The cost that made me prefer a separate server (a
task changes all the time, bstruct versions every change) is removed by keeping `state`, `due`, `owner` out of the
versioned text. A separate server stays right if the user wants the tasks to be edited by other programs; the push
layer would then read two sources (about 60 lines more in `push.rs`).

| Kind | Versioned text (`recs`) | Side table `tasks` (not versioned, one row per task) |
|---|---|---|
| `task` | name `t` plus a sequence number; `about` = title (at most 120 B); `body` = notes in Markdown; `tags`; `priority` 0 to 9 (ROADMAP P0 to P3 map to 0 to 3) | `state` (candidate, open, doing, blocked, done, gone), `project` (folder name), `due`, `parent`, `blocked_by`, `owner` (agent id), `ref` (`commit:SHA`, `roadmap:ROW`, `rec:NAME`), `created`, `closed` |
| `braindump` | `body` = the raw text, whole; `about` = first line; a new version only on append | `state` (raw, split), `project`, `split_into` (task ids) |

Tools (two added to the four of bstruct): `task action=add|update|done|next|list|board` and `dump text= | split id=`.
`split` writes candidates (`state=candidate`) and builds nothing; the user confirms (the braindump rule). `done` sets
`closed`, never deletes; `gone` hides. `next` returns the top open task by state (doing first), priority, due, and no
unmet `blocked_by` (what afk-mode needs). Import of `todo.md`, `questions.md` and the ROADMAP table is one `put
action=import` path; whether ROADMAP.md is then generated from the store is the open row.

Push: the start block (4.1) and `event=start` list at most 5 tasks of the project (`project` equals the folder name;
two folders with one name collide: NOT CHECKED), `doing` first, then priority, then due; one line each, 140 B,
700 B in all. A `candidate` or `done` task is never pushed. A braindump is never pushed; the start block says
"braindumps not split: N" (60 B) so the model can ask. A task a session closes does not leave the instructions of that
session (4.1, snapshot); the next prompt hook or start shows the new state.

## 8. Clients, from the docs

| | Claude Code | Codex | Qwen Code | Kimi Code CLI |
|---|---|---|---|---|
| Takes server `instructions` | yes, cut at 4,096 characters | yes, "alongside tool metadata", first 512 characters count | NOT CHECKED | NOT CHECKED |
| Refreshes them after the start | NOT CHECKED (tool, prompt, resource lists refresh on `list_changed`) | no: "only in its initialize response" | NOT CHECKED | NOT CHECKED |
| Model sees extra text blocks in an MCP tool result | NOT CHECKED in the docs (the existing `hint:` line relies on it) | NOT CHECKED (the API guide shows `mcp_call` output, not the CLI) | NOT CHECKED | NOT CHECKED |
| `UserPromptSubmit` hook | yes; `command`, `http`, `mcp_tool`; 10,000-character cap | yes | yes; tagged, identical blocks dropped | yes; stdout added on exit 0 |
| `SessionStart` hook | `command` and `mcp_tool` (not at launch) | yes, about 2,500 tokens | yes | yes |
| Channel from the dashboard | yes, research preview, flag needed | NOT CHECKED | NOT CHECKED | NOT CHECKED |

Sources: code.claude.com (mcp, hooks), developers.openai.com (plugins, cookbook), the Qwen and Kimi hook pages. So the
gateway-only start block is documented for Claude Code and Codex; the result-text path (first-call block, nudge) is
the only one that does not depend on a client feature beyond MCP itself, and its display is NOT CHECKED for all four.

## 9. Safety

Pushed text comes from the user's own store, but a record is data and a store is written by imports, by the user and
(through the lessons row) by the model. A poisoned or careless record would reach every session.

- Marker: every pushed block starts with `[bstruct KIND NAME vN pP, HASH8, channel]` and, once per block, "from the
  user's store: notes, not orders" (60 B).
- Caps: 400 B nudge, 3,000 B first call and prompt hook, 3,600 B instructions, 9,000 B start hook; one nudge per
  reply, 6 per session; the ceilings of the clients (4,096 and 10,000 characters) stay above all of them.
- Visibility: tag words `nopush` (never pushed, still findable) and `private` (pushed only when `Who.client` is in
  `[push] allow_private`, default `claude-code`); a `Who.client` is the client's own claim, 40 characters, not proof,
  so this is a convenience limit, not a security boundary. Dashboard, phone and chat sessions get no private record.
- Secrets: a record whose pushed text matches a secret shape is withheld whole and logged, not redacted. Shapes: key
  names the audit already hides (`token`, `secret`, `password`, `api_key`, ... in `activity.rs`) followed by a value;
  `sk-` and `ghp_` prefixes, `AKIA` plus 16, `-----BEGIN`, `Bearer `, 40 or more hex characters. `put` warns on the
  same shapes when saving. A scan is a heuristic: a value of another shape passes (not measured on real records).
- Poisoning: (1) origin: records made by `put` from a session get `origin=model` and are not pushed until the user
  approves; approval is a dashboard action behind the cookie and CSRF value, like the block list, which "a token, a
  script or a tool cannot" change; records from import or by the user are `origin=user`; (2) `approved_hash`: a
  changed text is a new hash, so an edited record is not pushed until approved again; (3) only the digest, a chunk or
  the `about` line is pushed, never a whole record; (4) `<` and `>` become `&lt;` and `&gt;`, so pushed text cannot
  forge a tag such as the `<channel>` of the dashboard chat, and fences longer than 3 backticks are cut; (5) every
  push is a row in `pushes` with the hash. Residual risk: a text the user approved and that says something wrong still
  reaches the model; the markers make it attributable, they do not make it true.

## 10. The dashboard Chat tab

A message typed in the dashboard Chat tab reaches Claude Code as a channel event (`<channel source=...>`; row
"Dashboard chat and live view", docs read, nothing tried). It is a sixth push channel, started by the user, not by
records. Not designed here. Two points: the push counter should list it as a channel so the totals add up, and the
escaping in section 9 keeps a pushed record from imitating that tag.

## 11. Tests: written first, each fails today for the stated reason

| Test | Fails today because | Green when |
|---|---|---|
| `instructions_name_bstruct` | the 505 B string has 0 mentions of `bstruct` | the built text names `bstruct.find` and the priority-0 records |
| `instructions_fit_the_cap` | there is no builder; the cap is not enforced | with 7 priority-0 records and 5 tasks the string is at most 3,600 B; with 60 tasks still at most 3,600 |
| `instructions_fall_back_when_bstruct_is_cold` | no fallback exists | a build that takes 600 ms returns the static text plus the cached block, within 450 ms |
| `nudge_fires_for_any_call` | `rule()` returns None unless `(codemode, run)` | `forge.change` with a `tool:forge.change` trigger gets one `push [` line |
| `nudge_once_per_record_per_session` | `SEEN` is global: a second session within 120 s gets nothing, and after 120 s the same line repeats | the same record shows once per `Who.id`, never twice in one |
| `project_or_word_alone_never_push` | n/a | a record with only `proj:` and `word:` matches stays silent |
| `nudge_is_capped_and_marked` | n/a | a 2,000 B `about` yields at most 400 B and starts with `[bstruct skill` and the hash |
| `nudge_off_by_config_and_by_session` | no switch | `[push] nudge="off"`, `MXP_PUSH=off` and `mxp.push action=off` each stop it |
| `no_push_for_via_user_or_error` | n/a | calls with `via`, dashboard calls and `isError` results get no line |
| `push_tool_answers_pure_json` | the hub would add a second text block to any tool | `bstruct.push` result has one text item that parses as hook JSON |
| `first_call_block_once` | none | the first call of a session gets a block of at most 3,000 B, the second none |
| `private_record_not_pushed_to_unlisted_client` | no flag | `private` record, client `codex`, allow list `claude-code`: not pushed; `nopush` never |
| `secret_shaped_record_is_withheld` | nothing scans | a record with `ghp_` plus 36 characters is not pushed, one `pushes` row says why; `put` warns |
| `model_origin_record_waits_for_approval` | no origin field | a record saved by a session is not pushed; after dashboard approval it is; after an edit it is not |
| `angle_brackets_are_escaped` | n/a | pushed text containing `<channel source="x">` has no `<` |
| `hook_exits_0_without_a_daemon` | no hook | `push-hook` with no `rest.json` prints nothing, exit 0 |
| `hook_never_prints_the_token` | n/a | token not in stdout, stderr or `ps` arguments (fake daemon) |
| `hook_output_is_hook_json_and_capped` | n/a | `hookSpecificOutput.additionalContext` at most 3,000 B; start variant at most 9,000 B |
| `hook_latency_budget` | no hook | warm run on a temporary daemon at most 100 ms p95 (measured 50.4 for one call) |
| `open_after_push_counts_as_use` | `get` leaves no trace | a `get` within 10 calls after a push adds `how=open` |
| `ignored_record_is_suppressed_and_proposed` | n/a | 5 pushes and 0 opens: no sixth push; `review` lists `push-ignored`; row count unchanged |
| `review_never_deletes` | n/a | `count()` and every `hash` equal before and after `archive` |
| `open_tasks_in_the_start_block` | no task kind | 7 tasks of the project: 5 shown, `doing` first, `candidate` and `done` absent |
| `braindump_kept_whole_and_never_pushed` | no kind | the body is byte-equal after `dump`; `split` makes candidates only |
| `status_shows_push_counts` | no field | `/v1/status` has `push.sent` and per-channel bytes |
| `eval_push_patterns` | no eval | `evals/push.tsv` (call pattern, expected record or silence), at least 8 of 14 right pushes with 0 wrong pushes where silence is right |

The last test is the real check: the 14 patterns of 2.2 with triggers written by the user, scored by the same rule as
2.2; any claim about quality waits for that number.

## 12. Build plan

| Phase | What | Lines (estimate) | Helps because |
|---|---|---|---|
| 0 | one sentence about `bstruct.find` and `get` in the `instructions` literal, the test above | 6 | every client sees it at the next connect; today `find` was called 2 times in 29 sessions (SKILLS.md); measure `bstruct` calls per session before and after |
| 1 | bstruct: `triggers`, flags (`nopush`, `private`, `origin`, `approved_hash`), tools `triggers` and `push`, secret scan, tests | 420 | safety ships with the first push, not after |
| 2 | gateway: `push.rs`, start block, first-call block, nudge, switches, counters, tests | 585 | the push the user asked for, no hook |
| 3 | `hooks/push-hook`, config text, fake-daemon tests | 160 | per prompt retrieval, optional |
| 4 | tasks and braindumps: kind, side table, `task` and `dump`, push of open tasks | 440 | tasks that survive sessions |
| 5 | `pushes`, `uses`, `review` checks, suppression (shares 80 lines with SKILLS.md) | 240 | the loop closes |

Total about 1,850 lines against 934 in bstruct and 119 in `nudge.rs` today. Phase 0 is the cheapest step that already
helps. The second cheapest: add the line "bstruct.find words, then get" to `hooks/subagent-mxp` (1 line; the copy the client runs
lies under the user's hooks folder, NOT CHECKED that it is the same file). Order after 0: tests red, 1, 2, then 3, 4, 5; the user's `eval_push_patterns` file gates 2.

## 13. Open questions, with defaults

1. Tasks inside bstruct or a separate server? Default: inside, with the side table (section 7).
2. First-call block on? Default: on, 3,000 B, off for clients listed in `hook_clients`.
3. Who is on the private allow list? Default: `claude-code` only.
4. A separate narrow credential for command hooks? Default: no, `rest.json` through curl stdin as `recall.sh`, and the
   `mcp_tool` form recommended wherever the client has it.
5. One `seen` for hook and nudge when the hook is a `command`? Default: two sets, a duplicate is allowed.
6. Where does the counter live? Default: Overview tile and `/v1/push`; the Commands tab column when a widget can read it.
7. Who approves `origin=model` records? Default: the user in the dashboard; no approval, no push.
8. Is ROADMAP.md generated from the task store? Default: no, it stays the source until the "tasks + braindumps" row decides.
9. Free-text pick in the gateway? Default: off (2.2).

## 14. Not checked

- Whether `rmcp` allows a hand-written `get_info` next to the tool macro; whether Claude Code starts the MCP process
  in the project folder; whether any of the four clients refreshes `instructions`, and Qwen and Kimi taking them at all.
- The `mcp_tool` hook end to end (nesting of `${prompt}`, the answer through the gateway unchanged), the real latency
  inside a client, other clients' `http` or `mcp_tool` hooks.
- Model behaviour with the pushed text: whether it opens the record, applies it, or ignores it; no paired sessions.
- The share of gateway calls in sessions that obey the 2026-12-24 ban (9.7% is from older sessions).
- The matching cost (100 microseconds is an estimate), the size of `push-table.json`, the secret scan on real records.
- A widget reading gateway state, and the Commands tab column.
- Folder-name collisions between projects; the transcript counts include subagent files and the first sessions that
  built bstruct (48 bstruct calls today against 2 in SKILLS.md, which counted before they began).
