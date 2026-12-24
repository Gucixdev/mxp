# MXP, the model extension protocol

**One door between an AI assistant and all the tools it needs.** Instead of loading dozens of tools into the assistant's
head at the start of every chat, MXP shows it four, and the rest wake up only when they are used.

## In plain words

An AI assistant gets better the more tools it has: one that reads your code, one that remembers things, one that turns
a PDF into text. But every tool it is told about costs memory and money before it has done anything, and every tool
that runs all day uses your computer for nothing.

MXP is the front desk. The assistant asks it "who can do X?", and MXP finds the tool, starts it, hands back the answer
and lets it go to sleep again. Everything runs on your machine. No account, no cloud, nothing is sent anywhere unless
a tool is built to fetch a web page.

What comes in the box:

| It gives the assistant | Adapter |
|---|---|
| A map of your code, so it finds things without reading every file (71 languages) | [graphify](crates/adapters/MAIN/graphify/README.md) |
| The ability to do many steps in one go, safely, in a locked box | [codemode](crates/adapters/MAIN/codemode/README.md) |
| A memory that survives between chats | [mem0](crates/adapters/MAIN/mem0/README.md) |
| A notebook of linked pages it writes and keeps tidy | [llmwiki](crates/adapters/MAIN/llmwiki/README.md) |
| Helpers that shrink noisy output, cut padding from text and save checkpoints | [external](crates/adapters/MAIN/external/README.md) |
| PDFs, Word, Excel, web pages and YouTube videos turned into readable text | [markitdown](crates/adapters/markitdown/README.md) |
| Photos, video, 3D models, fonts, OpenSCAD and Blender in one place | [mediactx](crates/adapters/mediactx/README.md) |
| Current library docs and a license checker | [refs](crates/adapters/refs/README.md) |

That is more than 50 tools behind four. Ask the gateway to find one:

```
search "license"

3 of 56 tools
refs.license - SPDX license data and a quick license check, offline except `text`. action: lookup (one id), search (words, fa... [cold]
llmwiki.lint - Check the wiki: links to pages that do not exist, pages nothing links to (orphans), pages with no sources, and... [cold]
refs.docs - Current documentation and code examples of a library for one question, from Context7. Needs the id from `resol... [cold]
```

`[cold]` means not started yet: it costs nothing until it is called.

## Get started

You need Rust (`cargo`). Python tools need `uv`; video needs `ffmpeg` and `yt-dlp`. All free.

```sh
cargo build --release
claude mcp add mxp -- "$PWD/target/release/mxp"
```

Then list the servers to run in `~/.config/mxp/servers.toml`; `servers/servers.example.toml` has one entry per adapter,
ready to copy (replace `/path/to/mxp`). Any MCP client that can start a stdio server works the same way; the
`claude mcp add` line is for Claude Code.

## Why it is built this way

- **Few tools in view.** The model sees `search`, `describe`, `call` and `status`. It finds a tool by words, reads its
  schema only when needed, then calls it.
- **Start late, stop early.** A server starts on its first call, stops after `idle_s` seconds of silence, and is
  killed and restarted if it hangs.
- **Big answers stay out of the chat.** A result too long for the model is written to a file and the reply says where.
- **Fewer round trips.** `codemode` lets the assistant run one script that calls several tools and returns only the
  answer.
- **Code in a box.** Anything the assistant runs goes through bubblewrap: read-only disk, no network unless allowed,
  secret folders hidden.

## Honest status

It runs every day on one machine (Linux). The adapters have 35 tests between them (graphify 14, codemode 7, external 5,
refs 4, markitdown 2, mem0 2, llmwiki 1); `mxp-core`, the gateway itself, has none yet. Windows and macOS are not
tried. Nothing here has a stable API promise yet.

## For engineers: the crates

Build: `cargo build --release`. Every binary speaks MCP on stdio.

| crate | state |
|---|---|
| `mxp-core` | works: gateway `mxp` (tools `search`, `describe`, `call`, `status`), lazy child spawn, idle stop, hang detection, catalog on disk with fuzzy search, big results spilled to a file, call stats in SQLite, REST API and dashboard; the config, the server binaries and the manifests are polled, so a rebuilt adapter or a new `tools.json` is picked up while the gateway runs (the child restarts on its next call, the catalog is refreshed) |
| `crates/adapters/MAIN/codemode` | works: `run` (bash or TypeScript on Deno, in bubblewrap), `snippet` (save, list, get, search, history, delete; versions kept), `stats` (heatmap, top, recent, fails), `types` (TypeScript declarations of every gateway tool, from their schemas). Code in the sandbox calls the gateway's other tools: `await tools.graphify.find({name: "main"})` in TypeScript, `mx graphify.find '{"name":"main"}'` in bash; `check=true` makes Deno type-check the code against the declarations before it runs. Every snippet has three scores: `user` and `model` (1-5, `snippet action=rate by=user|model score=N`) and `code` (0-100, computed from runs, share that worked, days used and how recent); `list` and `search` sort by the combined score (user 50%, code 30%, model 20%, only what exists), `score` shows the numbers. Source files: `main.rs` (the four-plus-one tools), `exec.rs` (the bubblewrap and Deno or bash launch, per-run host list), `bridge.rs` (the socket that lets sandboxed code call gateway tools and `own.*`), `dts.rs` (TypeScript declarations made from the tools' schemas), `db.rs` (snippets, runs, scores), `store.rs` (own tools). `tool` keeps own tools: one `.ts` or `.sh` file each in a git repo of their own (`MXP_TOOLS_DIR`, default `~/.local/share/mxp/codemode/tools`), with a first-line header `// mxp-tool: {"about":"..","net":["host"],"tags":".."}`; a tool is saved and committed (never pushed) only after a test run exits 0, can reach only its listed hosts (none by default; bash tools have no network), and is called as `tools.own.NAME(args)` or `mx own.NAME '{json}'`; commit identity comes from `MXP_GIT_NAME` and `MXP_GIT_EMAIL` |
| `crates/adapters/MAIN/graphify` | works: code graph of any project in one SQLite shard per project, asked with SQL or cheap tools (`overview`, `find`, `outline`, `members`, `trace`, `read`, `path`, `diagram`, `sql`, `schema`; file to file: `deps`, `filepath`; the original graphify's report: `god`, `surprising`, `questions`, `report`); tree-sitter for 71 languages (139 file extensions) (Rust, Python, JS/TS/TSX, Go, C, C++, Obj-C, Java, Kotlin, Scala, C#, Swift, Dart, Ruby, PHP, Lua, Bash, PowerShell, Zig, Elixir, Erlang, Haskell, OCaml, Julia, R, Nix, Terraform/HCL, Protobuf, GDScript, Ada, CMake, Common Lisp, Crystal, CSS, CUDA, D, Elisp, Elm, Fish, Fortran, F#, Gleam, GLSL, GraphQL, Groovy, HTML/Vue, JSON, Luau, Make, Nim, Odin, Pascal, Racket, Scheme, Solidity, Svelte, SystemVerilog, TOML, Verilog, VHDL, YAML), plus Markdown and SQL DDL; secrets in code are masked; has its own dashboard widget; see below |
| `crates/adapters/MAIN/mem0` | works: long-term memory with the semantics of mem0: `add` (short facts the model extracts; the same fact is NONE, a near duplicate updates the old memory, else ADD, with the similar memories listed), `search` (BM25 over word stems, scored 0..1), `get`, `get_all`, `update`, `delete`, `delete_all`, `history` (ADD/UPDATE/DELETE with old and new text); scoped by `user_id`/`agent_id`/`run_id`, metadata filters; one SQLite file (`$MXP_MEM0_DIR`, default `~/.local/share/mxp/mem0.db`); no LLM and no cloud inside; no embeddings yet, no expiry dates |
| `crates/adapters/MAIN/external` | works: `lean` (shrink output: colour codes out, repeated lines folded with a count, null/empty JSON fields pruned, long output cut to head and tail with the whole saved to a file; reports bytes and rough tokens saved), `terse` (cut filler sentences and padding words from prose, English and Polish), `checkpoint` (save/list/show/restore files and the newest Claude session transcript; restore never overwrites); rules only, no model; the name is provisional |
| `crates/adapters/MAIN/llmwiki` | works: a wiki of Markdown files that the model keeps up to date (Karpathy's "LLM wiki" pattern); `ingest` stores a source unchanged and names the pages that mention it, `write` saves a page that cites its sources (rebuilds `index.md` and `log.md`), `read`, `search` (ranked, titles count more), `lint` (broken `[[links]]`, orphans, pages without sources, sources nobody cites); holds no model, files are the truth, one folder per wiki under `~/.local/share/mxp/wiki` |
| `crates/adapters/markitdown` | works: `convert` (a file or http(s) URL to Markdown through Microsoft's Python `markitdown`, run from `markitdown` on PATH or `uvx`; long output cut to head and tail with the whole saved to a file), `video` (a video link to Markdown through `yt-dlp`: metadata, description, chapters and subtitles as a timestamped transcript; no video is downloaded), `info`; lives outside MAIN because the work is done by Python |
| `crates/adapters/mediactx` | works: one Python server (single file, `uv run --script`) for media, each tool takes a whole pipeline: `probe` (image, video/audio, mesh, font), `image` (Pillow steps), `video` (ffmpeg: cut, scale, fps, speed, audio), `frames` (stills from a video through PyAV), `mesh` (trimesh, assimp CLI for the rest), `font` (fontTools subset), `scad` (OpenSCAD CLI), `blender` (headless bpy in a child, fetched on first use); libraries load on first use |
| `crates/adapters/refs` | works, two kinds of outside reference in one server. `resolve` (library name to Context7 id) and `docs` (current docs and examples for one question) are a small client of the hosted Context7 API (`/v2/libs/search`, `/v2/context`; the index is not open source, so nothing is indexed locally; the query leaves the machine; `CONTEXT7_API_KEY` raises the rate limit, `CONTEXT7_API_URL` points at another compatible API; HTTP through `curl`). `license` is offline: the SPDX list (740 ids and 86 exceptions, embedded) with `action` lookup, search (words, family, OSI), check (validate and normalize an SPDX expression), choose (a license for your own code from a few answers), compat (can inbound code go into my license; yes/no/check with the reason; static or process linking) and text (the LICENSE text with holder and year, fetched once from spdx/license-list-data, only the id leaves the machine). The family and compatibility rules are written by hand: a quick check, not legal advice |

## Gateway

Servers are listed in `~/.config/mxp/servers.toml` (or `$MXP_CONFIG`); state in `~/.local/state/mxp`
(or `$MXP_STATE`).

```toml
[rest]
listen = "127.0.0.1:9191"      # "off" to disable

[[server]]
name = "codemode"
command = "/path/to/codemode"
idle_s = 300                   # stop after this idle time, next call starts it again
call_timeout_s = 60            # a call with no answer kills the child and marks it hung
tier = "trusted"               # or "untrusted": own jail, see below
```

Per server also: `args`, `env`, `cwd`, `about`, `start_timeout_s`, `net`, `ro`, `rw`, `wrap`, `tools`, `widget`, `manifest`.

Every adapter lives in `crates/adapters/NAME` (Rust or Python, plain name, no `mxp` prefix) and ships its own
`tools.json` (MCP `tools/list` shape). `manifest = "…/tools.json"` in the config makes the gateway and dashboard know
the tools, with schemas, while the server is cold; `mxp manifest SERVER FILE` writes that file from the running
server. The first real start replaces it with the live list. `mxp --serve` runs the gateway without stdio (REST
and dashboard only), for a background process.

States of a server: `cold` (not started), `starting`, `ready`, `hung` (no answer in time, killed), `dead` (exited).
A hung or dead server is started again by the next call. An idle child gets a heartbeat; no reply marks it hung.

### Isolation

- `tier = "untrusted"` without a `wrap`: built-in bubblewrap profile (read-only root, empty `$HOME`, cleared env,
  no network unless `net = true`, `ro` / `rw` paths bound in).
- `wrap = ["some", "launcher"]` (per server, or per tier under `[isolation.trusted]` / `[isolation.untrusted]`):
  the child command is run as that argv prefix plus the real command, MCP on its stdin/stdout. Any isolation layer
  (a microVM launcher, a container) plugs in this way.

- `tools/mxp-fc` is a `wrap` launcher for a Firecracker setup: it boots the image in a microVM (no network device,
  copy-on-write copy of the image, the original is never changed) and carries the server's stdio over vsock;
  `tools/mxp-guest` is the small bridge that has to be inside the image. Example:
  `wrap = ["mxp-fc", "--fc", "/data/vms/firecracker", "--image", "/data/vms/firecracker/alma/rootfs.ext4", "--"]`.
  Needs a reflink filesystem (btrfs) for the copy. Environment variables and `cwd` of the server are not passed into the VM.

### REST

Loopback only. Every `/v1` route needs the token from `rest.json` in the state dir (`x-mxp-token` header or
`?token=`); the Host header must be the loopback address (DNS rebinding) and a foreign Origin is refused.
Routes: `/v1/status`, `/v1/doctor`, `/v1/readyz` (503 while a server is hung or dead), `/v1/calls` (last 300 calls, metadata
only: who, how long, how big, the error; every failure carries `[req N]`), `/v1/heatmap`, `/v1/catalog`, `/v1/search`,
`/v1/describe`, `POST /v1/call`, `POST /v1/servers/{name}/start` and `/stop`, `/v1/events` (SSE).

`/` is the dashboard, one page from the binary, no build step, no external files. Tabs: Servers (state cards with
hover explanations, stderr tail, start/stop), Calls (with a failures filter), Tools (search the catalog, click for the
schema), Doctor (config checks, nothing is started), Stats (heatmap of calls by weekday and hour, per-server 24 h),
Events (state changes live). Everything a server sends is escaped before it is shown.

## Checked

By real runs over stdio, debug build:

- gateway tool list is 4 tools, 1811 bytes; first `search` indexes a cold server in ~15 ms; a warm call ~20 ms;
  a cold start ~7 ms.
- a call over its timeout returns after the timeout, the child is killed, status says `hung`, the next call restarts it.
- a child that never answers is given up on after `start_timeout_s` and does not block the other servers;
  a child that crashes in a call reports the exit and is restarted by the next call.
- a stopped (SIGSTOP) child is marked `hung` by the heartbeat in about 4 s at a 2 s heartbeat; the next call restarts it.
- an `untrusted` child cannot read a file in `$HOME` that a normal child reads.
- through the gateway, an `untrusted` server inside a Firecracker microVM (old Ubuntu test image, fake server): the first
  call boots it in ~2.8 s, later calls ~1 ms, it cannot read host files, idle stop kills the VM, no firecracker left.
- dashboard script run against the live REST (DOM stub, not a browser): all tabs render, filter and doctor work, no
  script errors; `readyz` 503 with a dead server; start, stop and the SSE stream work.
- REST: no token 401, wrong Host 403, foreign Origin 403.
- codemode: a write outside cwd and a socket are refused in bash and in TypeScript (the one bridge socket of the run excepted: it reaches the gateway's tools, never `codemode.run`, at most 200 calls, and the REST token stays outside the sandbox, `rest.json` is hidden); `~/.ssh` and credential files
  are hidden; output over 16 KiB is cut with a note; a timeout kills the run; snippets are versioned and a snippet
  that failed 3 times in a row is flagged.

Not checked: the Firecracker launcher with the AlmaLinux image (it has no `mxp-guest` yet) or with MXC policy inside the guest, the dashboard in a real browser (layout, colours, hover texts), registration in a client, any measurement of tokens or latency against another gateway.
Not built: `ttlMs` caching hints, the MCP tasks extension, trace context, forwarding frames without parsing.

## Code graph (`graphify`)

Binary `graphify`: no arguments = MCP server on stdio, with arguments = CLI (`index PATH [--force]`, `sql QUERY`,
`schema`, `overview`, `find`, `outline`, `members`, `trace`, `read`, `path`, `diagram`, `projects`, `tree FILE` for the
syntax tree, and the architecture trio `architecture`, `flow [FOCUS] [json|mermaid]`, `impact SYMBOL [DEPTH]`, and `secrets [LIMIT]`;
file to file `deps FILE [DEPTH]` and `filepath FROM TO`, and `god`, `surprising`, `questions`, `report` (SQL views `relations` with EXTRACTED/INFERRED/AMBIGUOUS and `file_edges`);
`-p PROJECT` anywhere). One shard per project in `$MXP_GRAPH_DIR` (default `~/.local/share/mxp/graph`),
opened only while a tool runs; the first use indexes the project.
Secrets in code (known token shapes, `password = "..."`-style assignments, long random strings, PEM keys; a heuristic) are masked as `«secret»` before they reach the shard and again when `read` prints source; `.env*`, `*.pem`, `*.key`, `id_*` and similar files are never indexed; `secrets` lists file:line and kind, never the value.

- **Lazy**: a file whose mtime and size did not change is not even opened; edges and clusters are rebuilt only when a
  file changed or went away. `index --force` skips the check.
- **What it keeps**: symbols (kind, signature, doc comment), calls, imports, inheritance, and for every declaration the
  types it names: `members` (fields, enum variants, parameters, return type, SQL columns) and `typeuse`. Built-in types
  (`String`, `int`, `Vec`) are rows in `typeuse` (`builtin=1`), never graph nodes, so one query answers "which functions
  take a String" without a hub node linking everything. References to the project's own types are `references` edges.
- **SQL files** (`.sql`): tables with typed columns, foreign keys, views, indexes, functions and triggers; the tables a
  view, function or trigger reads become `references` edges.
- **Languages**: Rust, Python, JS/TS/TSX, Go, C, C++, Java, C#, Kotlin, PHP, Ruby, Lua, Bash, GDScript, SQL DDL and
  Markdown headings. Each one gets symbols with doc comments, calls, imports, inheritance, members and type uses.
- **Architecture** (`architecture`): one page on how the project is built. Manifests (Cargo.toml, package.json, go.mod,
  pyproject.toml, requirements.txt) with local and external dependencies, entry points, modules (folders, split until
  none holds most of the files), layers (0 = depends on nothing else), module and file cycles, the strongest links,
  hub files, the flow out of the first entry point and functions nothing in the project names. File-to-file links are
  imports, Rust `mod x;`, and calls or type uses resolved to one place; inside a package only its declared
  dependencies may be reached, and a C/C++ call only reaches files it includes or that sit in its folder tree.
- **Flow** (`flow`): the file-to-file diagram, like gitdiagram but from the graph and without an LLM. Mermaid
  (`flowchart LR`, a subgraph per folder, entry points marked) or `json` (nodes with layer, edges with weight; the
  dashboard widget draws it). `FOCUS` = a folder or file prefix: its files one by one, the rest as folders.
- **Environment** (`env`): runtimes and toolchains (rust-toolchain, .nvmrc, go.mod, requires-python, Dockerfile and
  compose images), the environment variables the code reads (names, first place, whether an env file declares them;
  env file values are never read into the answer), and the dependencies: which declared ones the code imports (by
  `use`/`import` or by path), which no indexed file uses, and imports that no manifest declares.
- **Impact** (`impact SYMBOL`): everything a change can reach through calls, uses, inheritance, grouped by file, tests
  flagged. Ambiguous matches are left out.
- **Ask**: `SELECT type,count(*) c FROM typeuses WHERE builtin=0 GROUP BY 1 ORDER BY c DESC LIMIT 10`; `schema` lists
  tables, views and examples. The connection is read-only, one statement, 3 s limit.
- Accuracy limits: names are matched, not type-checked, inside one language family; a name with more than 3 candidates
  is skipped; `receiver.method()` matches by name only (`conf = name`); C# namespaces and Ruby/PHP autoloading do not
  map to files, so imports there link only when the path names a file. A call that has several candidates in the same
  folder tree goes to the nearest one (`conf = near`). No type inference, no macro expansion.
