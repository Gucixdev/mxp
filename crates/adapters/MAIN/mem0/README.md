# mem0

Long-term memory for the model. It remembers that Alice lives in Warsaw, and that she used to say Gdansk.

**For everyone.** Chats end and the assistant forgets. mem0 is a notebook it can write short facts into and search
later, so next week it still knows what you like. It is one file on your disk, with no cloud and no account.

**For engineers.** The semantics of [mem0](https://github.com/mem0ai/mem0) (`add`, `search`, `get`, `get_all`,
`update`, `delete`, `delete_all`, `history`) without an LLM inside: the model extracts the facts, this server stores
them. SQLite with FTS5; search is BM25 scored 0..1 by how much of the query a memory covers.

## Try it

`mem0.add`, `{"user_id": "alice", "facts": ["Alice prefers dark mode", "Alice lives in Gdansk"]}`:

```json
{"results": [{"event": "ADD", "id": "af8c72e4...", "memory": "Alice prefers dark mode"},
             {"event": "ADD", "id": "79a8d46e...", "memory": "Alice lives in Gdansk"}]}
```

Later, `{"user_id": "alice", "facts": ["Alice lives in Warsaw"]}` finds the near-duplicate and updates it instead of
adding a second, contradicting one:

```json
{"results": [{"event": "UPDATE", "id": "79a8d46e...", "memory": "Alice lives in Warsaw", ...}]}
```

`mem0.history` still shows the old text. Ids shortened here.

## Kinds: fact, experience, note

`kind` in the metadata (or the `kind` argument of `add`, `search`, `get_all`) decides how a memory is kept.

| kind | Same text again | Alike but not the same | Use for |
|---|---|---|---|
| `fact` (default) | NONE | merged into the nearest fact (UPDATE, the newest wins) | what is true now: "Alice lives in Warsaw" |
| `experience` | SEEN: same row, `seen` goes up, `last` is set | stays its own row, never merged | what happened and what came of it, raw: the attempt, the result, the cause, the evidence |
| `note` | NONE | the same `name` replaces the body (UPDATE, old text in history); a different name never merges | a named piece of knowledge with a `description`: what a file-based memory keeps |

An experience is recorded as it happened, with a `trigger` (the words you will search it by, indexed together with the
text) and optional `evidence`. A conclusion is kept as a fact or note only when it is certain and does not change; the
way to find lesson candidates is `get_all` with `kind: experience` and `order: seen` (the most repeated first). `fact`
merging only ever looks at other facts, so a fact can never overwrite an experience.

`add` takes strings or objects `{text, replaces, trigger, name, description, evidence, metadata}`.
`get_all` and `search` take `brief: true`: one line per memory (id, kind, name, description, trigger, seen, the first
140 characters), the cheap index to read at the start of a session.

## Recall for a hook

`mem0 recall [--user U] [--kind K] [-n N] [QUERY...]` prints the hits one per line and nothing when there are none
(user default: `$MXP_MEM0_USER`, else `me`; `-n` default 3). Without a query it lists the index of that kind, the most
repeated first for `experience`. A hook can call it with the first line of an error to surface earlier experiences:

```
[experience x3] cargo lock timeout cargo build in codemode died after 500 s; run it with run_in_background
```

Two hooks live in `hooks/`. Neither is wired anywhere: add them to the settings of your CLI yourself.

**`hooks/recall.sh [QUERY]`, session start, standing rules.** Claude Code reads only its own memory at session start;
this hook makes it read mem0 as well. It calls `mem0.search` through the running daemon (`POST /v1/call` on
127.0.0.1, port and token taken from `rest.json` in the state dir, the same file the gateway uses; the token goes to
`curl` through stdin, so it is not in the process list and is never printed) with `agent_id` `mxp-dev`, `kind` `note`,
`top_k` 8 and `brief`, and prints one plain line per hit (`- name: description`), at most 3000 bytes, cut at a line
end. QUERY defaults to the name of the current folder; the example below passes `user rule`, which finds the
`user-rule-*` notes (the query `mxp` finds one of the four). Without a daemon, `jq` or `curl`, with a wrong token or a
reply it cannot read, it prints nothing and exits 0: a hook must never block a session. Settings: `MXP_RECALL_AGENT`,
`MXP_RECALL_KIND` (empty = all kinds), `MXP_RECALL_TOP`, `MXP_RECALL_CAP`, `MXP_STATE`.

**`hooks/recall-error.sh`, errors.** Needs the `mem0` binary and `jq`, no daemon. On `SessionStart` it prints the five
most repeated experiences; on `PostToolUseFailure` it searches with the words of the first two error lines and returns
the hits as `additionalContext`.

Settings snippet for `~/.claude/settings.json` (text only, nothing here edits it; replace `/path/to/mxp`):

```json
{"hooks": {
  "SessionStart": [{"hooks": [
    {"type": "command", "command": "/path/to/mxp/crates/adapters/MAIN/mem0/hooks/recall.sh 'user rule'"}]}],
  "PostToolUseFailure": [{"matcher": "Bash", "hooks": [
    {"type": "command", "command": "/path/to/mxp/crates/adapters/MAIN/mem0/hooks/recall-error.sh"}]}]
}}
```

`hooks/test-recall.sh` is a plain bash test (no bats): it starts a fake daemon (python3 `http.server` on a random
loopback port), stops it by pid, and runs 15 checks: output cap (2977 of 3000 bytes with 100 hits, whole last line;
485 of 500 with `MXP_RECALL_CAP=500`), daemon down (no output, exit 0, under 1 s), wrong token (HTTP 401), no or broken
`rest.json`, a reply wrapped in `content[0].text`, and that the token appears on neither stdout nor stderr. One run of
`recall.sh` against the fake daemon takes 16 ms (mean of 10), 2 ms when there is no `rest.json`. Both scripts and the
test pass `shellcheck`. Not tested: a live daemon (the codemode sandbox hides `rest.json` and has no network, so the
real reply shape of `/v1/call` is handled for three forms and not confirmed against the live daemon).

Measured on 3000 experiences (random words, one run): `recall` with a query 6 to 9 ms including process start, an index
listing 4 ms, a query with no hit 3 ms; adding 3000 through MCP took 12.4 s (4 ms each).

## Tools

| Tool | What it does |
|---|---|
| `add` | Store facts (short, one idea each, third person). Exact duplicates are dropped, near duplicates are merged, and neighbours are shown so the model can fix one that is now wrong. `dedupe: false` turns this off. |
| `search` | Find memories for a question. Needs `user_id`, `agent_id` or `run_id`. Options: `top_k`, `threshold`, `filters`. |
| `get`, `get_all` | One memory by id; all of a user, agent or run, newest first. |
| `update`, `delete` | Change text or metadata; forget one memory. The history stays. |
| `history` | Every change of one memory, also deleted ones: ADD, UPDATE (old and new text), DELETE. |
| `delete_all` | Forget everything of one user, agent or run. Irreversible except through history. |

## Good to know

- Search counts words, not meaning. Words are cut to their first 6 letters (a cheap stemmer), so "coffee" and "coffees" match, "home" still does not find "lives". Write memories with the words you will ask with, and put them in `trigger` or `description`.
- Data: `~/.local/share/mxp/mem0.db` (override the folder: `MXP_MEM0_DIR`). Back it up by copying the file.
- `cargo test -p mem0` runs 4 tests.
