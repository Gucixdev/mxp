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
| A map of your code, so it finds things without reading every file (84 languages) | [graphify](crates/adapters/MAIN/graphify/README.md) |
| The ability to do many steps in one go, safely, in a locked box | [codemode](crates/adapters/MAIN/codemode/README.md) |
| A memory that survives between chats: facts, raw experiences with a counter, and named notes | [mem0](crates/adapters/MAIN/mem0/README.md) |
| A notebook of linked pages it writes and keeps tidy | [llmwiki](crates/adapters/MAIN/llmwiki/README.md) |
| Skills, playbooks, hooks and evals as versioned records, loaded one part at a time | [bstruct](crates/adapters/MAIN/bstruct/README.md) |
| Blender and other DCC hosts through a dcc-mcp gateway, three tools instead of hundreds | [dcc](crates/adapters/dcc/README.md) |
| Helpers that shrink output, cut padding, save checkpoints, free disk space safely and report on the machine (memory, ports, security, backups, logs, crashes) | [external](crates/adapters/MAIN/external/README.md) |
| Documents, web pages, YouTube videos, library docs, licences, photos, video, 3D models, fonts, OpenSCAD and Blender in one place | [mediactx](crates/adapters/mediactx/README.md) |
| Free language-model providers with failover, plus Gmail, Outlook, Notion, Obsidian and more (38 tools; prompts leave the machine) | [omniapi](crates/adapters/MAIN/codemode/omniapi/README.md) (the old Python server `openapi`: [manifest](crates/adapters/omniapi/README.md)) |
| Git, GitHub and GitLab in one place: status, history, blame, search, issues, pull requests, CI logs, and guarded writes | [gitforge](crates/adapters/gitlab/README.md) |

That is 79 tools behind four. Ask the gateway to find one:

```
search "license"

3 of 79 tools
mediactx.license - SPDX licence help, offline. q is detected: `MIT` facts; `mit or apache-2.0` validate and normalize; `GPL-3.0-o... [cold]
openapi.outlook_search - Search Outlook mail through Microsoft Graph (MS_* OAuth env, see microsoft.py); empty query = newest. [cold]
llmwiki.lint - Check the wiki: links to pages that do not exist, pages nothing links to (orphans), pages with no sources, and... [cold]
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

It runs every day on one machine (Linux). The adapters have 503 tests between them (graphify 116, codemode 27 in Rust plus 91 in Deno, external 40,
mediactx 116, gitforge 66, mem0 4, llmwiki 1, bstruct 13, dcc 29); `mxp-core`, the gateway itself, has 27. Windows and macOS are not
tried. Nothing here has a stable API promise yet.

## For engineers: the crates

Build: `cargo build --release`. Every binary speaks MCP on stdio.

| crate | state |
|---|---|
| `mxp-core` | works: gateway `mxp` (tools `search`, `describe`, `call`, `status`); `src/chain.rs` keeps the calls that servers make to other servers through the gateway (a trusted child's token is `token.name`, so the audit shows `via codemode`) and refuses a call to the caller's own server, a loop, or a chain more than 4 deep; `src/nudge.rs` adds one `hint:` line to a `codemode.run` answer when the bash code does by hand what graphify, mediactx or forge does better (grep or find on code, cat of a source file, curl, git), at most once per two minutes per line; `hooks/prefer-mxp` is the client-side twin: a Claude Code PreToolUse hook (matcher `Bash|Grep|Glob|mcp__openapi__.*|mcp__own-mcp__.*|mcp__github__.*`) that never blocks, adds a `prefer-mxp:` reminder through `additionalContext` for raw Bash, Grep, Glob and MCP servers that MXP fronts, once per 90 s per line, and logs each reminder to `~/.local/state/mxp/nudges.log`; lazy child spawn, idle stop, hang detection, catalog on disk with fuzzy search, big results spilled to a file, call stats in SQLite, REST API and dashboard; the config, the server binaries and the manifests are polled, so a rebuilt adapter or a new `tools.json` is picked up while the gateway runs (the child restarts on its next call, the catalog is refreshed) |
| `crates/adapters/MAIN/codemode` | works: `run` (bash or TypeScript on Deno, in bubblewrap), `snippet` (save, list, get, search, history, delete; versions kept), `stats` (heatmap, top, recent, fails), `types` (TypeScript declarations of every gateway tool, from their schemas). Code in the sandbox calls the gateway's other tools: `await tools.graphify.find({name: "main"})` in TypeScript, `mx graphify.find '{"name":"main"}'` in bash; `check=true` makes Deno type-check the code against the declarations before it runs. Every snippet has three scores: `user` and `model` (1-5, `snippet action=rate by=user|model score=N`) and `code` (0-100, computed from runs, share that worked, days used and how recent); `list` and `search` sort by the combined score (user 50%, code 30%, model 20%, only what exists), `score` shows the numbers. Source files: `main.rs` (the four-plus-one tools), `exec.rs` (the bubblewrap and Deno or bash launch, per-run host list), `bridge.rs` (the socket that lets sandboxed code call gateway tools and `own.*`), `dts.rs` (TypeScript declarations made from the tools' schemas), `db.rs` (snippets, runs, scores), `store.rs` (own tools). `tool` keeps own tools: one `.ts` or `.sh` file each in a git repo of their own (`MXP_TOOLS_DIR`, default `~/.local/share/mxp/codemode/tools`), with a first-line header `// mxp-tool: {"about":"..","net":["host"],"tags":".."}`; a tool is saved and committed (never pushed) only after a test run exits 0, can reach only its listed hosts (none by default; bash tools have no network), and is called as `tools.own.NAME(args)` or `mx own.NAME '{json}'`; commit identity comes from `MXP_GIT_NAME` and `MXP_GIT_EMAIL` |
| `crates/adapters/MAIN/graphify` | works: code graph of any project in one SQLite shard per project; 7 tools (`find`, `show`, `links`, `map`, `sql`, `history`, `projects`); tree-sitter for 84 languages plus Markdown and SQL DDL; `map view=check` runs 50 static rules and your own from `.graphify/rules.toml`; secrets in code are masked; has its own dashboard widget. 104 tests |
| `crates/adapters/MAIN/mem0` | works: long-term memory with the semantics of mem0, SQLite + FTS5, no model inside. `add` (the same text is NONE, a near duplicate of a fact updates the old one, else ADD), `search` (BM25 over word stems, scored 0..1), `get`, `get_all`, `update`, `delete`, `delete_all`, `history`. Three kinds: `fact` (merged), `experience` (raw, never merged, a `seen` counter, a `trigger`) and `note` (keyed by `name`; the cheap `brief` index can replace a file-based memory). `mem0 recall` and `hooks/recall.sh` feed earlier experiences to a hook (3000 entries: 3 to 9 ms a query). 4 tests |
| `crates/adapters/MAIN/external` | works: `lean` (shrink output), `terse` (cut filler from prose, English and Polish), `checkpoint` (save/list/show/restore files and the newest session), `clean` (free disk space at the least expected loss; `plan` is a dry run, `apply` needs `confirm=true`), `sys` (read-only reports: `mem`, `state`, `ports`, `audit`, `backup` for btrfs and snapshots, `logs`, `crashes`; metadata only, never input devices, the screen, the clipboard or file contents). 40 tests |
| `crates/adapters/MAIN/llmwiki` | works: a wiki of Markdown files that the model keeps up to date (Karpathy's "LLM wiki" pattern); `ingest` stores a source unchanged and names the pages that mention it, `write` saves a page that cites its sources (rebuilds `index.md` and `log.md`), `read`, `search` (ranked, titles count more), `lint` (broken `[[links]]`, orphans, pages without sources, sources nobody cites); holds no model, files are the truth, one folder per wiki under `~/.local/share/mxp/wiki` |
| `crates/adapters/MAIN/bstruct` | works: skills, playbooks, hooks and evals as versioned records in one SQLite file (FTS5). `find` (BM25, moved by ratings), `get` (digest and outline first, then one part or an old version; reports what `requires` is missing), `put` (save, import a folder of SKILL.md, history, delete), `rate` (1 to 5 with a note). 175 records from 47 skill folders import in 3.9 s; `find` 1 to 8 ms. Files: `src/main.rs`, `src/store.rs`, `src/doc.rs`, `tools.json`. 13 tests |
| `crates/adapters/dcc` | works against a real headless Blender 5.2.6 in a sandbox: binary `dcc`, 3 tools (`sessions`, `find`, `call` with describe, run, load, unload) over the `/v1/*` REST API of a dcc-mcp gateway or host, loopback only; a destructive or script-running call is a dry run unless `confirm=true`. Tool list 1,348 bytes, binary 2.1 MB, 29 tests; the gateway path only against a fake gateway. Notices in `THIRD_PARTY.md` |
| `crates/adapters/mediactx` | works: one Python server (`uv run --script`) with five tools: `read` (documents, web pages and videos to Markdown), `probe` (image, video, audio, mesh, font), `edit` (pipelines: Pillow, ImageMagick, ffmpeg, fontTools, trimesh), `make` (OpenSCAD and Blender), `fonts` (installed fonts by licence). Replaces the former `markitdown` and `refs` servers; library docs (`context7`) and SPDX licences (`license`) are codemode adapters now. 116 tests |
| `crates/adapters/omniapi` (was `openapi`) | works: only a `tools.json` (38 tools) and a README for the old Python server `openapi`, still started with `uv run --script`; `crates/adapters/openapi` is a symlink to it so the live manifest path keeps working. Its rewrite is `crates/adapters/MAIN/codemode/omniapi` (TypeScript, 210 providers). Prompts leave the machine |
| `crates/adapters/gitlab` | works (with a read-only dashboard tab, `widget.js`, 445 lines): binary `gitforge` (and `forge`, the same program, for one release), 6 tools (`repo`, `blame`, `find`, `forge`, `change`, `grab`) over the system `git` with fixed arguments and, for GitHub and GitLab, a small HTTPS client (`ureq`, 29 crates in the tree); every write is a dry run unless `confirm=true`; no force-push, no deletes; tokens from the environment, a `0600` `~/.secrets` file or the `gh`/`glab` CLI, never printed. Tool list 4,028 bytes, binary 2.8 MB, `repo status` 5 ms. 55 tests; `forge` also reads stats, tree, log and contributors without cloning, `change push` runs publish-check first, and `repo`/`blame` add graph, branch ahead/behind, compare, conflicts, hunks (stage one by id), amend, fixup and `as=json`; GitLab only against a fake server |
| `clients` | works against the REST API on loopback, no MCP library and no FFI: `clients/python/mxp.py` (`import mxp; mxp.call("graphify.find", {"q": "x"})`, stdlib only, also a command line) with `clients/python/test_mxp.py` (46 tests), `clients/ts/mxp.ts` (Deno, Node 22.18+, `fetch` only) with `clients/ts/mxp_test.ts` (26 tests); tests use a fake REST server, a live smoke test (`MXP_LIVE=1`, status and search only) ran against the real daemon; `clients/README.md` has usage, numbers and what is not verified |

## Gateway

Servers are listed in `~/.config/mxp/servers.toml` (or `$MXP_CONFIG`); state in `~/.local/state/mxp`
(or `$MXP_STATE`).

Cost of the gateway itself, measured on a 12-core machine: the idle daemon holds 8 MB and 4 threads (two tokio
workers; 12 workers meant 14 threads), each client session another 6 MB, and the four tools take 1,704 bytes of
`tools/list`. A warm call adds about 5 ms over the server's own time; 16 parallel calls to one server ran at 206 calls/s,
the limit of that server, not of the daemon.
A call whose arguments do not fit the tool comes back with the tool's signature behind the error, so the next try
needs no `describe`.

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

Loopback only. Every `/v1` route needs the token from `rest.json` in the state dir (`x-mxp-token` header; a token in the
URL is refused, URLs end up in logs) or the dashboard's session cookie (see Dashboard access); the Host header must be the
loopback address (DNS rebinding) and a foreign Origin is refused.
Routes: `/v1/status`, `/v1/doctor`, `/v1/readyz` (503 while a server is hung or dead), `/v1/calls` (last 300 calls: who, how
long, how big, the error, and a shortened form of the arguments and of the first line of the answer; every failure
carries `[req N]`), `/v1/sessions` (who called, from which client and project), `/v1/audit` (the whole trail, see below),
`/v1/heatmap`, `/v1/catalog`, `/v1/search`,
`/v1/describe`, `POST /v1/call`, `POST /v1/servers/{name}/start` and `/stop`, `/v1/events` (SSE).

`/` is the dashboard, one page from the binary, no build step, no external files. The Overview is one scrolling page with
titled sections: Servers (state cards, stderr tail, start/stop), Sessions (every gateway that called: client, project,
calls, errors, last tool and arguments), Audit (see below), Stats (heatmap by weekday and hour, per-server 24 h), Events
(state changes live), Tools (search the catalog, click for the schema) and Doctor (config checks, nothing is started).
A server that ships a `widget.js` also gets a tab of its own. Everything a server sends is escaped before it is shown.
The dashboard binds loopback only; to open it from a phone see [docs/PHONE.md](docs/PHONE.md) (a design, nothing in it is turned on).
Per 3 s tick the page asks for `status`, `sessions` and only the audit rows newer than the ones it has (an empty list
when nothing happened); the heatmap is refreshed once a minute; a hidden tab does nothing.

**Dashboard access.** The long-lived REST token (16 random bytes, new at every daemon start, `rest.json` mode 0600) is for
gateways and trusted servers only: it is never in the page, a cookie, a URL, the audit or a log. Who can reach the dashboard:
any process that can open a TCP connection to `127.0.0.1:<port>` with a loopback `Host` header; the daemon binds nothing
else. What happens on `GET /`: the daemon starts a session (128 random bits from `/dev/urandom`, held in memory only,
gone at a restart, 12 h, at most 64 at once, the oldest dropped first) and answers with `Set-Cookie: mxp_session=...;
HttpOnly; SameSite=Strict; Path=/; Max-Age=43200`, `Cache-Control: no-store` and `X-Frame-Options: DENY`. The page
carries a second random value (CSRF) in a script constant, not the token. A read under `/v1` needs the cookie; a write
(`POST /v1/call`, `reload`, start, stop) also needs the CSRF value in the `x-mxp-csrf` header and an `Origin` equal to
`http://<Host>`; a request without an `Origin` on a write is refused. Cookie and CSRF values are compared in constant time.
Widgets are unchanged: they run in a sandboxed frame without network, cookie or storage and call through the page with
`postMessage`; the page forwards to `/v1/call` with its own session. A page left open past 12 h, or across a daemon restart,
gets a 401 and reloads itself once. A page load by another local process also starts a session, so the dashboard is as
open as the loopback port; see [docs/PHONE.md](docs/PHONE.md) for what that means for remote access.

**Audit trail** (`crates/mxp-core/src/audit.rs`): one JSON line per call in `audit.jsonl` of the state dir (mode 0600),
kept across restarts and across sessions: time, server, tool, milliseconds, ok, session, client, project, the arguments and
the first line of the answer. Both are cut (arguments to 220 characters, the answer to 200) and a value under a key named
token, secret, password, apikey, authorization, credential or private_key is stored as `***`; the full arguments and
results are not stored, but what is stored can still contain what a caller put in a short, unnamed value, so treat the file
like a shell history. At 8 MB the file is moved aside as `audit-<time>.jsonl`; nothing is deleted. `GET /v1/audit` takes
`limit` (default 100, at most 500), `before` and `after` (the `t` of a row, in ms), `session`, `q` (text) and `failed`;
it reads the files from their end in 64 KB blocks, so a poll for new rows reads one block, not the file.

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
- REST: no token 401, wrong Host 403, foreign Origin 403; dashboard session: no token in the page, cookie flags, wrong Host with a cookie 403, write without the CSRF header or the Origin 403, gateway token header still 200, `?token=` 401 (8 tests in `rest.rs`, over a real socket).
- codemode: a write outside cwd and a socket are refused in bash and in TypeScript (the one bridge socket of the run excepted: it reaches the gateway's tools, never `codemode.run`, at most 200 calls, and the REST token stays outside the sandbox, `rest.json` is hidden); `~/.ssh` and credential files
  are hidden; output over 16 KiB is cut with a note; a timeout kills the run; snippets are versioned and a snippet
  that failed 3 times in a row is flagged.

Not checked: the Firecracker launcher with the AlmaLinux image (it has no `mxp-guest` yet) or with MXC policy inside the guest, the dashboard in a real browser (layout, colours, hover texts), registration in a client, any measurement of tokens or latency against another gateway.
Not built: `ttlMs` caching hints, the MCP tasks extension, trace context, forwarding frames without parsing.

## Code graph (`graphify`)

Binary `graphify`: no arguments = MCP server on stdio, with arguments = CLI. Seven tools, 3,915 bytes of tool list:
`find` (a symbol or file by name), `show` (one symbol with its source), `links` (who calls it, what it calls, file to
file), `map` (views: overview, architecture, flow, diagram, report and `check`), `sql` (read-only SQL on the graph),
`history` and `projects`. One SQLite shard per project in `$MXP_GRAPH_DIR` (default `~/.local/share/mxp/graph`), opened
only while a tool runs; the first use indexes the project, later runs only reread files whose mtime or size changed.
tree-sitter for 84 languages, plus Markdown and SQL DDL; secrets in code are masked before they reach the shard.

`map view=check` is a static check built from syntax trees and the index: 50 rules (shell, C and C++, Rust, Python,
JS/TS and six graph rules such as import cycles and unused private symbols) and your own rules in
`.graphify/rules.toml`. On this repository (about 108 files) all rules take 0.76 s; clang-tidy took 28.9 s on 14 C files
and shellcheck 7.5 s on 40 scripts. It does not replace them: on shell it finds 6 of the 72 lines shellcheck reports for
SC2086 and SC2015, on Rust it matches 112 of 116 `unwrap`, `expect` and `unsafe` lines clippy reports. The numbers and the
rule to lint-code table are in the [graphify README](crates/adapters/MAIN/graphify/README.md).

## Roadmap

Open work with priorities (P0 to P3), status and sources: [docs/ROADMAP.md](docs/ROADMAP.md). What the git server
(`forge`, becoming `gitforge`) must have, with its own P0 to P3 list: [docs/GITFORGE.md](docs/GITFORGE.md). How skills,
techniques and memory are kept once and exported to Claude Code, Codex, Kimi Code CLI and Qwen Code (a design, nothing
in it is built): [docs/SHARED-SKILLS.md](docs/SHARED-SKILLS.md).
