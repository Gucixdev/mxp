# bstruct

Skills, playbooks, hooks and evals as versioned records in one SQLite file. The model finds one by words, loads its
digest, then loads only the part it needs. Four tools: `find`, `get`, `put`, `rate`. No model and no network inside.

```
find {"query":"commit push identity","limit":3}
3 of 175 records
conventions skill v1 p1 - The conventions every repo and piece of text follows - Conventional Commits and attribution, ...
rules/identity skill v1 p9 - rules (identity)
rules skill v1 p0 - His standing rules for every task - never delete, force-push, push unfinished work or open PRs ...
next: get conventions
```

## Tools

| Tool | What it does |
|---|---|
| `find` | One line per record: name, kind, version, priority, score, about. BM25 over name (weight 10), about (5), tags (3), text (1), moved by the rating. No words lists by priority. |
| `get` | The digest (text before a `<!-- digest -->` line, else up to the second heading, at most 60 lines), what the record requires and what is missing, an outline of its parts, and its records `name/part`. `part=<title>` loads one section or one `name/part` record, `part=all` the whole text, `version=N` an old version. |
| `put` | `save` (default), `import path=` for a SKILL.md or a folder of skill folders (`references/*.md` become `name/part`), `history`, `delete`. A changed text is a new version; the same text again changes nothing. Delete leaves a marker version, the old text stays readable. |
| `rate` | Score 1 to 5 with a note and who. Without a score: average and latest notes. A low score with its note is shown by `get`. |

Kinds: `skill`, `playbook`, `hook`, `eval`. `requires` words: `cmd:x` (checked on PATH), `skill:x` or a record name
(checked in the store), a leading `?` marks an optional one; other prefixes are listed as "not checked".

## Measured

Import of 47 skill folders: 175 records, 3.9 s, database 2.5 MB. After that `find` takes 1 to 8 ms and `get` 1 to 17 ms.
The `code` skill is 3,723 bytes as a file; `get` returns 1,485 bytes (digest, requirements, outline), a part comes on
request. `tools/list` is 2,597 bytes. Start to first answer: 180 to 320 ms (loaded machine).

## Run

```sh
cargo build -p bstruct --release
MXP_BSTRUCT_DIR=$HOME/.local/share/mxp/bstruct target/release/bstruct   # stdio MCP server
cargo test -p bstruct                                                   # 13 tests
```

The database is `$MXP_BSTRUCT_DIR/bstruct.db`, default `$XDG_DATA_HOME/mxp/bstruct/bstruct.db`.

## Files

- `Cargo.toml` - crate manifest; same dependencies as mem0 and llmwiki (rusqlite with bundled SQLite, rmcp, serde).
- `src/main.rs` - the four tools, the import of SKILL.md folders, the `requires` report, stdio server.
- `src/store.rs` - SQLite schema with FTS5, versions, search and ranking, ratings.
- `src/doc.rs` - frontmatter, digest, outline and section cutting, `requires` parsing, text hash (FNV-1a).
- `tools.json` - the tool list as the server prints it, for the MXP manifest.

Not done: `run` for hooks and evals, export back to SKILL.md files.
