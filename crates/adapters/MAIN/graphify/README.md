# graphify

A map of your code. The model asks "who calls this?" and gets three lines back instead of reading ten files.

**For everyone.** When an AI assistant works on a project it has to find things: where a function lives, what breaks if
it changes, how two files are connected. Without help it reads files until it finds out, and every file read costs
time and money. graphify reads the project once, remembers the pieces and the links between them in a small database,
and answers those questions from the database. Nothing leaves your machine.

**For engineers.** Tree-sitter parses 71 languages (139 file extensions) into symbols and edges (calls, imports,
extends, implements, references, type use) and stores them in one SQLite file per project. Twenty-two tools query it,
or you write one read-only SQL `SELECT`.

## Try it

The model sends this through the gateway (`call`, tool `graphify.find`):

```json
{"project": "/path/to/mxp", "name": "cache_key"}
```

```
id   kind  name       file:line                         signature
607  fn    cache_key  crates/mxp-core/src/catalog.rs:35  pub fn cache_key(cfg: &ServerCfg) -> u64
```

Then "what can I break by changing it?" (`graphify.impact`, `{"symbol": "cache_key", "depth": 2}`):

```
cache_key  crates/mxp-core/src/catalog.rs:35
change reaches 7 symbols in 2 files within 2 hops
  crates/mxp-core/src/catalog.rs  Catalog::load (1), Catalog::set_tools (1), Catalog::sync (1)
  crates/mxp-core/src/hub.rs      sig (1), Hub::index (2), Hub::new (2), Hub::reload_from (2)
```

The first call indexes the project; later calls only reparse files that changed. `graphify.overview` on this repo
(57 files, 839 symbols, 1113 call edges) is a one-screen answer to "what is this project?".

## Tools

| Question | Tools |
|---|---|
| What is this project? | `overview`, `report`, `architecture`, `projects`, `questions` |
| Where is it, what is in it? | `find`, `outline` (a file's shape), `members` (a struct at a glance), `read` (one symbol's source) |
| What is connected? | `trace` (callers or callees), `path` (symbol to symbol), `impact` (what breaks), `deps` and `filepath` (file to file) |
| The big picture | `god` (what everything leans on), `surprising` (odd links), `diagram` and `flow` (Mermaid) |
| Anything else | `sql` (one read-only `SELECT`; `schema` lists the tables), `index` |
| Secrets in code | `secrets`: file, line and kind of every key, token or password; the value is never shown |

Every other tool shows such values masked as well, so a leaked key does not travel through the model by accident.

## Good to know

- **Honest limits.** No type inference and no macro expansion. A call with several candidates is marked `local`,
  `unique` or `ambiguous` in `trace`, so you can see how sure the graph is.
- **Against the Python graphify** (safishamsi/graphify): 91 of its 112 code extensions are covered, plus 48 it does
  not have (Haskell, Nix, Gleam, Odin, Nim, GraphQL, protobuf and others). Missing: COBOL, Apex, Liquid, Robot
  Framework. It reads code and text structure only; documents go to `markitdown`.
- **Data.** One shard per project in `~/.local/share/mxp/graph` (override: `MXP_GRAPH_DIR`).
- **From a shell.** `graphify index|sql|overview|find|outline|trace|read|path|diagram|projects|schema ...`.
- **Build and test.** `cargo test -p graphify` (14 tests; `every_language_has_a_case` fails when a language has no
  test case).
