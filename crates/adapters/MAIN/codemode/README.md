# codemode

One call instead of ten. The model writes a short script, codemode runs it in a locked box, and only the final answer
comes back.

**For everyone.** Normally an AI assistant works step by step: ask a tool, read the whole reply, ask the next tool.
Every reply sits in its memory and costs money. With codemode it writes a small program that does all the steps and
keeps only what matters. The program runs in a sandbox: it cannot change your files outside the working folder, cannot
reach the internet unless allowed, and cannot see your secret folders.

**For engineers.** Bash or TypeScript, in bubblewrap. TypeScript runs on Deno and gets `tools.server.tool(args)`
typed from the gateway's JSON schemas; bash gets `mx server.tool '{json}'`. Saved snippets are scored, and the model
can keep its own reusable tools as files in a git repo.

## Try it

```json
{"lang": "ts", "check": true,
 "code": "const r = await tools.graphify.find({project: '/path/to/mxp', name: 'cache_key'}); console.log(String(r).split('\\n')[1]);"}
```

```
exit 0  1276 ms
607  fn  cache_key  crates/mxp-core/src/catalog.rs:35  pub fn cache_key(cfg: &ServerCfg) -> u64
```

The same in bash: `mx graphify.find '{"project":"/path/to/mxp","name":"cache_key"}'`. `check: true` makes Deno
type-check the code against the gateway's declarations before running it.

## Tools

| Tool | What it does |
|---|---|
| `run` | Run bash or TypeScript in the sandbox. `net: true` allows the network; `timeout_s` is 30 by default, 600 at most. |
| `types` | The TypeScript declarations (`declare const tools: {...}`) of every tool behind the gateway. Read them before writing ts. |
| `snippet` | Save, list, search, get, rate and score reusable code. Scores: `user` and `model` (1-5) and `code` (0-100, from runs, success rate and recency). |
| `tool` | Your own reusable tools: one `.ts` or `.sh` file each, in a git repo of their own. See below. |
| `stats` | A heatmap of runs by weekday and hour, and top lists of snippets, commands and the slowest runs. `view=history` gives every bash command ever run, whole, newest first (`q` substring or `/regex/`, `limit`, `page`, `as=json`). |
| `adapters` | The adapters with an on/off switch each: `action=list` (id, about, tags, state `ready`, `no key` or `switched off`, `as=json`) and `action=set` (`id`, `enabled`). Own tools are switched with `tool action=set`. |

## Your own tools

A tool is a file with a header on the first line:

```ts
// mxp-tool: {"about": "Docs of a library from Context7", "net": ["context7.com"], "tags": "docs,net"}
```

It is saved, and committed to git, only after a test run exits 0. It can reach only the hosts in `net` (none by
default; bash tools have no network at all). Call it as `tools.own.NAME(args)` or `mx own.NAME '{json}'`. Commits
are never pushed. The commit author comes from `MXP_GIT_NAME` and `MXP_GIT_EMAIL`.

## Limits and gotchas

- Disk is read-only except the working folder and a private `/tmp`. Secret folders are masked.
- One run may make 200 gateway calls. `codemode.run` and `codemode.tool` cannot be called from inside a run, and a
  tool cannot call another tool.
- A tool run takes 60 s at most; its output is cut at 16 KiB.
- Tools get no environment variables, so a tool cannot read an API key; `omni.*` calls ask the host, which adds it.
- Rebuilding codemode from inside a `codemode.run` kills that run (the gateway reloads the binary). Build into another
  target dir and swap the file.
- Toolbox: if `~/.local/share/mxp/toolbox/bin` exists (override: `MXP_TOOLBOX`) it is added to the end of the sandbox
  PATH, so tools that are not installed in the system are still there: `ast-grep`, `difft`, `mlr`, `hyperfine` and
  uutils as `coreutils` and `uu-NAME` (`uu-ls`). At the end, so no system tool is shadowed.
- Data: snippets and stats in `codemode.db` (`~/.local/state/mxp`), tools in `~/.local/share/mxp/codemode/tools`
  (override: `MXP_TOOLS_DIR`). Next to the database: `history.jsonl` (every bash command, see below),
  `adapters-off.json` (what is switched off) and `last-use.json` (when a run last named each adapter or own tool).
- History: each bash run through `run` appends one line to `history.jsonl` (mode 0600, never rewritten): time, folder,
  exit code, ms, snippet name and the whole command, no size cap; the output is not stored. Secrets are masked before
  the write (`NAME=value` for names like token, key or password, `Authorization` and bearer values, `--password x`,
  `user:password@` in URLs, PEM blocks and token shapes such as `ghp_`, `glpat-`, `xox`, `sk-`, `AKIA`, JWTs). At 16 MiB the
  file is moved to `history-<time>.jsonl`; nothing is deleted and a query reads all of them. Runs from before the file
  existed were kept only as their first 60 characters (table `runs`) and as the gateway audit's first line (90
  characters); the first start with the new build copies those, read only, as entries marked `partial` ("first line
  only" in the widget). Everything else about them is lost.
- Switches: `adapters action=set` writes `adapters-off.json` (temporary file, then rename). A switched-off adapter is
  not written into the run, `adapters.NAME` throws "adapter NAME is switched off in the dashboard", `adapters.list()`
  shows `enabled: false` and `keyed: false` (so `websearch` and `hosting` skip it), and the host refuses its HTTP
  calls even when another adapter imports it. An own tool that is off refuses to run with the same words. `core` and
  `list` are part of every run and have no switch. A broken file counts as "all on".
- Source: `main.rs` the MCP tools, `exec.rs` sandbox launch, `bridge.rs` the socket back to the gateway, `dts.rs`
  the TypeScript declarations, `db.rs` snippets and scores, `store.rs` own tools, `omni.rs` the keys and HTTP calls of
  omniapi and the adapters (bridge ops `omni.http`, `omni.providers`, `omni.adapters`), `adapters.rs` the registry,
  manifest checks and lazy file selection of the adapters, `history.rs` the bash history (store, search, masking,
  import of old runs), `switch.rs` the switches and last-use times. `cargo test -p codemode` runs 39 tests;
  `deno test --no-config --allow-read widget.test.ts` runs 6 widget tests against a fake DOM.

## omniapi

A script that mentions `omni` gets the TypeScript library in `omniapi/` (LLM providers with failover, media, generic
REST services) as a global: `await omni.llm.ask({prompt: "ping"})`. The keys stay on the host: `src/omni.rs` reads them
(environment, `~/.secrets`, `~/.config/openapi/keys.env`; both files are masked inside the sandbox), adds them to the
request and calls `curl`. One call through `codemode.run` took 39 ms (median of 7, local fake server) against 3,549 ms
for the Python server. See [omniapi/README.md](omniapi/README.md).

## adapters

A script that mentions `adapters` gets the adapter library in `adapters/`, one folder per service, loaded only for the
adapters the script names: `adapters.gmail`, `outlook`, `obsidian`, `notion`, `hetzner`, `digitalocean`, `vultr`,
`linode`, `hosting`, `coderabbit`, `jev`, `deepwiki` (the public DeepWiki MCP server, text only, capped), `context7` (library docs, free, a key is optional), `models` (ask, council, best, budget over free LLM providers with failover), `websearch` (`ddg`, `searxng`, `brave`) and `license`. Each has a manifest
(hosts it may reach, key variable names, which operations write, SPDX licence and API terms link) and its own tests;
writes are plans until `confirm: true`. A call took 25 to 32 ms through `codemode.run` (median of 7, local fake).
Table of adapters, web search costs and the files: [adapters/README.md](adapters/README.md).

## Dashboard widget

`widget.js` is the codemode tab of the dashboard. Views: `#w-codemode/usage`, `#w-codemode/snippets`
(`#w-codemode/snippets|NAME` opens one), `#w-codemode/history` (`history|TEXT` opens a search) and
`#w-codemode/tools`. Buttons and fields are at least 44 px high and the layout wraps, for a 360 px screen.

- **usage.** Tiles (runs, failed, snippets, best score), a coloured weekday-by-hour grid, bars for the top commands
  (click one for its own grid), bars per snippet with the failed share, a timeline of the latest runs (red = failed,
  height = duration) and the slowest runs.
- **snippets.** A table with the combined score, the code score (0-100), the user and model stars (1-5) and runs and
  fails. Click a star to rate (`snippet rate`). Click a row for the code, tags, the four parts of the code score,
  old versions and a 90 day grid.
- **history.** Every bash command, newest first, 25 to a page, with a search box (text, or `/regex/`; folder and
  snippet name too). A row shows time, exit code, ms, snippet and folder; click it for the whole command (as text,
  never as markup) and a copy button. If the frame blocks the clipboard it says so and selects the text.
- **tools.** Own tools and adapters in one list, a card each: kind, about, state, hosts, key names and whether they
  are set (never values), tags, and the last run that named it. Filter by kind, switched off or no key. Every card has
  a switch (a write through the same call and page token as the other views); a switched-off card is greyed and says
  "switched off by you", unlike "no key" (on, but the key is missing). `core` has no switch. Click an own tool for its
  code and git history.
- It reads the text output of `stats` and `snippet`, so a change in those formats needs a change in the parsers at
  the top of the file.
