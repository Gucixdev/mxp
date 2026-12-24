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

`hooks/recall.sh` is that hook: on `SessionStart` it prints the five most repeated experiences (plain stdout goes into
the context), on `PostToolUseFailure` it searches with the words of the first two error lines and returns the hits as
`additionalContext`. It prints nothing when nothing matches or the binary is missing. It needs `jq`, passes `shellcheck`,
and is not wired anywhere: to use it, add it to `~/.claude/settings.json` yourself.

```json
{"hooks": {
  "SessionStart":       [{"hooks": [{"type": "command", "command": "/path/to/mxp/crates/adapters/MAIN/mem0/hooks/recall.sh"}]}],
  "PostToolUseFailure": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "/path/to/mxp/crates/adapters/MAIN/mem0/hooks/recall.sh"}]}]
}}
```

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
