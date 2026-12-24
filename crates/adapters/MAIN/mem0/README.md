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

- Search counts words, not meaning, and does no stemming: "home" will not find "lives". Write facts with the words you will ask with.
- Data: `~/.local/share/mxp/mem0.db` (override the folder: `MXP_MEM0_DIR`). Back it up by copying the file.
- `cargo test -p mem0` runs 2 tests.
