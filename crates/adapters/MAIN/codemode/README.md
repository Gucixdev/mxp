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
| `run` | Run bash or TypeScript in the sandbox. `net: true` allows the network; `timeout_s` is 30 by default, 600 at most. A last line `hint: ...` tells you to save a repeated command (see Hints). |
| `types` | The TypeScript declarations (`declare const tools: {...}`) of every tool behind the gateway. Read them before writing ts. |
| `snippet` | Save, list, search, get, rate and score reusable code. Scores: `user` and `model` (1-5) and `code` (0-100, from runs, success rate and recency). |
| `tool` | Your own reusable tools: one `.ts` or `.sh` file each, in a git repo of their own. See below. |
| `stats` | A heatmap of runs by weekday and hour, and top lists of snippets, commands and the slowest runs. `view=commands` lists every command word ever used (bash: the first word of each command; ts: `tools.SERVER.TOOL`, `adapters.NAME.fn`, the program of `Deno.Command`) with language, runs, failed runs, runs via a snippet and last use: no cut at 15, `of=bash\|ts\|all`, optional `top=N`. `view=summary` is three lines: snippets saved (per language) with the 5 most used, runs by language, number of different commands. `view=history` gives every run ever made, bash and ts, whole, newest first (`q` substring, `/regex/` or `cmd:WORD` for the runs that used that command; `limit`, `page`, `as=json`). |
| `adapters` | The connectors (the adapters) with an on/off switch each: `action=list` (id, about, tags, state `ready`, `no key` or `switched off`, per key `here`, `host` or `no`, `as=json`) and `action=set` (`id`, `enabled`). Keys: `action=keys` (every settable name and where it is set, no values), `action=key` (`name`, `secret`) and `action=key_clear` (`name`). Own tools are switched with `tool action=set`. |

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
- Runtime dir: `$XDG_RUNTIME_DIR` and `/run/user/UID` (UID read from `/proc/self/status`) are covered by a private tmpfs in
  every run, and only the run's own bridge folder (`mxp-bridge/PID-N`) is bound back. Before this, `--unshare-net` did not
  stop a connect to the path sockets there: the user's gpg-agent (and its ssh socket), the D-Bus session bus and
  `podman.sock` were reachable from a script. A `cwd` inside the runtime dir is covered too, so the run fails at the
  chdir. Not covered: sockets outside that dir (for example `/run/docker.sock`, the system D-Bus socket). Tests in
  `exec.rs`: `the_runtime_dir_is_covered_but_the_bridge_folder_stays_reachable` (fake runtime dir with sockets named like
  the real ones), `run_leaves_only_its_own_bridge_folder_in_the_real_runtime_dir` (lists names only).
- Toolbox: if `~/.local/share/mxp/toolbox/bin` exists (override: `MXP_TOOLBOX`) it is added to the end of the sandbox
  PATH, so tools that are not installed in the system are still there: `ast-grep`, `difft`, `mlr`, `hyperfine` and
  uutils as `coreutils` and `uu-NAME` (`uu-ls`). At the end, so no system tool is shadowed.
- Data: snippets and stats in `codemode.db` (`~/.local/state/mxp`), tools in `~/.local/share/mxp/codemode/tools`
  (override: `MXP_TOOLS_DIR`). Next to the database: `history.jsonl` (every bash and ts run, see below),
  `adapters-off.json` (what is switched off) and `last-use.json` (when a run last named each adapter or own tool).
- History: each run through `run`, bash or ts, appends one line to `history.jsonl` (mode 0600, never rewritten): language, time, folder,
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
- Keys typed in the dashboard (the connectors tab, or `adapters action=key`): see [Keys](#keys) below.
- Source: `main.rs` the MCP tools, `exec.rs` sandbox launch, `bridge.rs` the socket back to the gateway, `dts.rs`
  the TypeScript declarations, `db.rs` snippets and scores, `store.rs` own tools, `omni.rs` the keys and HTTP calls of
  omniapi and the adapters (bridge ops `omni.http`, `omni.providers`, `omni.adapters`), `adapters.rs` the registry,
  manifest checks and lazy file selection of the adapters, `history.rs` the run history (store, search, masking,
  import of old runs), `hint.rs` the hint line of `run`, `switch.rs` the switches and last-use times, `keys.rs` the key file. `cargo test -p codemode` runs 74 tests;
  `deno test --no-config --allow-read widget.test.ts` runs 12 widget tests against a fake DOM;
  `deno run --allow-all omniapi/test/e2e.ts BINARY` runs 25 end-to-end checks (needs a plain shell: bubblewrap does not nest).

## omniapi

A script that mentions `omni` gets the TypeScript library in `omniapi/` (LLM providers with failover, media, generic
REST services) as a global: `await omni.llm.ask({prompt: "ping"})`. The keys stay on the host: `src/omni.rs` reads them
(environment, `~/.secrets`, `~/.config/openapi/keys.env`, then the key file of the dashboard; all of them are masked inside the sandbox), adds them to the
request and calls `curl`. One call through `codemode.run` took 39 ms (median of 7, local fake server) against 3,549 ms
for the Python server. See [omniapi/README.md](omniapi/README.md).

## adapters

A script that mentions `adapters` gets the adapter library in `adapters/`, one folder per service, loaded only for the
adapters the script names: `adapters.gmail`, `outlook`, `obsidian`, `notion`, `hetzner`, `digitalocean`, `vultr`,
`linode`, `hosting`, `coderabbit`, `jev`, `deepwiki` (the public DeepWiki MCP server, text only, capped), `context7` (library docs, free, a key is optional), `models` (ask, council, best, budget over free LLM providers with failover), `websearch` (`ddg`, `searxng`, `brave`) and `license`. Each has a manifest
(hosts it may reach, key variable names, which operations write, SPDX licence and API terms link) and its own tests;
writes are plans until `confirm: true`. A call took 25 to 32 ms through `codemode.run` (median of 7, local fake).
Table of adapters, web search costs and the files: [adapters/README.md](adapters/README.md).

## Keys

The connectors tab takes API keys so that nobody has to edit `~/.secrets`. How it is built, and what it does not do:

- **Where.** `keys/keys.env` in the state dir (`MXP_STATE`, else `~/.local/state/mxp`), the folder mode 0700 and the file
  0600, outside every repo. Written as a temporary file in the same folder (created `create_new`, mode 0600 from the first
  byte, `fsync`), then renamed; a failed write removes the temporary file. A widened mode is set back on the next write
  and, while it is widened, the host reads the file as empty (the same rule as `~/.secrets`: group or other bits refuse it).
- **Order.** The host looks a key up in the environment, then `~/.secrets`, then `~/.config/openapi/keys.env` (or the one
  file named by `OMNIAPI_KEYS`), and only then in this file. What you already have keeps winning: a typed key is used only
  when the others have none, and the answer says so when you type one that is shadowed. The card still shows `set here`
  for it, so you can clear it. An adapter with no key turns on at the next run after the key is saved, no restart.
- **Write only.** The page and the tool answers carry names and the words `here`, `host` and `no`, never a value and never
  a prefix of one. The field is emptied before the call; the page cuts the value out of any message before showing it.
- **Which names.** Only names in the `keys` of some `adapter.json` (`adapters action=keys` lists them, 19 now), that are
  3 to 64 characters of `A-Z0-9_`, start with a capital letter and contain neither `PATH` nor `LD_`. A value is 1 to 4,096
  printable ASCII characters without quotes or spaces inside. The key tables of the `models` providers (`GROQ_API_KEY` and
  the like) are not settable here. A refusal names the key only when it passes the name rule, and never echoes the value.
  Some names are shared (`GOOGLE_*` by 5 adapters, `MS_*` by 3): one value serves them all. `SEARXNG_URL` is an address, not
  a secret, and goes through the same path.
- **Where it must not appear.** The argument is called `secret` so that the gateway audit (`brief_args` hides arguments
  named like token, secret or password) and the bash history mask it; the bash history also masks `"secret": "..."` and
  `NAME=value` in a command, and the `first` column of the `runs` table is now masked too. A test builds a token at run
  time and checks it is in no file under the state dir or the home except `keys/keys.env`, in no answer, no error and no
  gateway call (`omniapi/test/e2e.ts`, `src/keys.rs`).
- **Sandbox.** `keys/` is covered by a private tmpfs in every run, so a script sees an empty folder. While adding this I
  found that the mask list was applied before the bind of the working folder, so a run whose `cwd` was above a masked
  folder (for example `$HOME`) saw `~/.ssh` and `~/.secrets` again. The masks are now applied after the binds
  (`exec.rs`, test `the_keys_folder_is_hidden_in_the_sandbox_even_from_a_cwd_above_it`).
- **Limits.** The value crosses the dashboard, the gateway (page token, loopback) and the host process in clear text. A
  value passed through a chat with the model, as `adapters action=key` from an assistant, is in that transcript: type
  keys in the dashboard. Not tested in a real browser: the widget tests use a fake DOM.

## Dashboard widget

`widget.js` is the codemode tab of the dashboard. Views: `#w-codemode/usage`, `#w-codemode/snippets`
(`#w-codemode/snippets|NAME` opens one), `#w-codemode/commands` (`commands|TEXT` opens a search), `#w-codemode/history` (`history|TEXT` opens a search) and
`#w-codemode/connectors` (the old `#w-codemode/tools` and `tools|TEXT` open the same view). Buttons and fields are at least 44 px high and the layout wraps, for a 360 px screen.

- **usage.** Tiles (runs, failed, snippets, best score), a coloured weekday-by-hour grid, bars for the top commands
  (click one for its own grid), bars per snippet with the failed share, a timeline of the latest runs (red = failed,
  height = duration) and the slowest runs.
- **snippets.** A table with the combined score, the code score (0-100), the user and model stars (1-5) and runs and
  fails. Click a star to rate (`snippet rate`). Click a row for the code, tags, the four parts of the code score,
  old versions and a 90 day grid.
- **commands.** Every command word that was used, not only the top 15: one row each with language (`bash` or `ts`), runs, failed
  runs, the share of its runs that came from a saved snippet, the last use and a bar of runs (amber when some failed).
  Search box (part of the name), a language filter (asks the server, `of=`), a period (7, 30, 90, 365 days) and a sort (runs,
  fails, last use, name). Click a row: the history view opens with `cmd:WORD`, which lists the runs that used it. The same
  word in bash and in ts is two rows (`rg` in a bash run, `rg` in a `Deno.Command`). The usage tab links here from its top list.
- **history.** Every command (bash or ts, a `ts` pill marks the second), newest first, 25 to a page, with a search box (text, or `/regex/`; folder and
  snippet name too). A row shows time, exit code, ms, snippet and folder; click it for the whole command (as text,
  never as markup) and a copy button. If the frame blocks the clipboard it says so and selects the text.
- **connectors.** Adapters and own tools in one list, a card each: kind, about, state, hosts, key names and where each
  is set (`set here`, `set on the host`, `not set`; never a value), tags, and the last run that named it. Filter by
  kind, switched off or no key. Every card has a switch (a write through the same call and page token as the other
  views); a switched-off card is greyed and says "switched off by you", unlike "no key" (on, but the key is missing).
  `core` has no switch. Click an own tool for its code and git history. A card whose adapter needs keys has a
  "keys: type or clear" section: one password field per key name (autocomplete off, no markup written, 44 px high)
  with `save` (also Enter) and, for a key stored here, `clear`. It opens by itself while the adapter has no key.
  A key with a `key_url` in its manifest has a "Get key" link (new tab, `rel="noopener noreferrer"`, https only, checked in
  `src/adapters.rs` and again in the widget) to the provider page where the key is created; 18 adapters have one.
  Under the heading the page says where the file is and that it is write only.
- It reads the text output of `stats` and `snippet`, so a change in those formats needs a change in the parsers at
  the top of the file (`parseCommands` reads the header line `N commands in R runs` and the rows of `view=commands`).

## Hints

`run` adds one last line to the answer of a run that exited 0, never changes the exit code or the rest of the text:

- `hint: seen N times, save it: save_as=NAME`: the same normalized code ran N times (3 or more) in the last 24 hours as loose
  code and no saved snippet of that language matches. Normalized: runs of digits become `0`, absolute paths and `~/` paths
  `/P`, quoted strings `''`, blanks collapse; ts also drops comments and backtick strings and keeps `tools.x.y(` and
  `adapters.x`, so two calls of the same tool with other arguments are one command. NAME is the first command (bash), or
  the first tool called (ts, `mem0-search`), with `-2` added when a snippet has that name. Commands shorter than 15 normalized
  characters (`ls`) do not count.
- `hint: run snippet=NAME`: a saved snippet of the same language is the same normalized command, or the code starts with
  the snippet's code (at least 10 characters).
- Silent for a run with `snippet=`, a run with `save_as`, a failed run and when `MXP_CODEMODE_HINTS` is `off`, `0`, `false` or `no`.
- Cost: one SQL statement per run, with the count on the index `runs(norm, ts)`; `norm` is a hash of language and normalized code,
  stored on each run of loose code and on each snippet (old snippets get it at the first start). Bash and ts work the same way.
