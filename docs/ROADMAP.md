# MXP roadmap

Open work, highest priority first. Each line: what, status, where it comes from. Updated at the end of every
task that changes it; finished items move to "Done" with the commit. Last update: 2026-12-24.

Status words: `running` (an agent is on it), `ready` (can start now), `waiting` (needs a decision), `later`.

## P0 - in progress

| Item | Status | Notes |
|---|---|---|
| graphify flow analysis: next | ready | Flow lowering exists for C, C++ and Rust only; Go, Java, C#, Kotlin, PHP, Ruby, Lua, Swift, Zig, Python and JS/TS have pattern rules only. Known gaps: no relation between two variables (one false positive in the corpus), loop accumulators are only `maybe`, the `likely` tier on real Rust code is not precise (3 of 4 checked were false), 5 dead-code warnings, no whole-repo comparison with clippy. |
| mediactx: ImageMagick, free fonts, no licence tool | running | User, 2026-12-24: ImageMagick and free fonts (FreeFont, OpenFont) belong in mediactx; `license` moves out to codemode (`adapters.license`, done). "forma" (a Blender tool for agents, the user's words) is not identified yet. |
| One memory server (mem0 + llmwiki) | decide | User, 2026-12-24: one memory server with its own widget instead of two servers, or one `mem` server with the two as adapters; too many adapters otherwise. Recommendation: one server `mem`, one widget, facts and wiki pages linked (a fact can cite a page); tool list kept under the byte cap. Not started, waiting for the user's choice of shape. |
| DCC adapters beyond Blender, backbone ideas | ready | Done: teardown (steal/adapt/avoid per item), `dcc` server with Blender tested headless in a sandbox (29 tests). Open: Maya, Houdini, Godot, Unreal, GIMP, Krita adapters not run; gateway path tested only against a fake gateway; job status/cancel, `call_batch`, live `servers.toml` entry. Backbone ideas with rough sizes: error envelope with kind, hint and candidates (60 lines), dry-run guard from risk metadata (150), tool annotations and aliases (200), weighted ranker with fuzzy fallback (250), async job model (300), audit with read-only switch (200), `mxp lint` for `tools.json` (150), byte counter on answers (40). Not worth taking: embeddings, workflow engine, marketplace, tunnel, OAuth. The user's own running Blender is never driven by tests. |

## P1 - next

| Item | Status | Notes |
|---|---|---|
| Cross-use of tools | gateway side done | Done 2026-12-24: per-child token `token.name`, `chain.rs` refuses own-server calls, loops and chains over 4, audit client reads `via codemode`. Left: small `mxp-client` crate extracted from the codemode bridge so forge, bstruct and the rest can call tools too (only codemode does today), then a shared result shape (`file:line`, symbol ids). First pair to prove it: forge to graphify. Known limit: nodes are servers, so two unrelated scripts of two servers that call each other at the same moment can be refused. |
| bstruct hooks that act | ready | User, 2026-12-24: bstruct should hold hooks that fire on an event and make the model do something, like the internal hooks of the client but richer (events from the gateway audit: a failed call, a repeated pattern, a finished build; action: a hint, a record to load, a call). Needs: event source in `mxp-core` (audit stream exists at `/v1/events`), a `run` for hook records (already on the bstruct list), a safe action set (hint, load record, call a tool through the chain rules). |
| llmwiki development | ready | User, 2026-12-24: look at Otterwiki and other wiki engines for what llmwiki lacks (page history, links and backlinks, search, rendering, editing by hand). Read their docs first, then decide what is worth taking; license of each checked before any copy. |
| deepwiki and coderabbit as codemode adapters | ready | User, 2026-12-24: both become codemode adapters (TypeScript), not separate servers. Joins the adapter split that is running (coderabbit is on that list; deepwiki is not yet). |
| mediactx coverage check | ready | User asked 2026-12-24 whether mediactx covers a form tool, OpenSCAD, bpy, ImageMagick, ffmpeg, assimp, OpenFont and FreeFont. Answer first from its tools, then fill the gaps. |
| AI isolation inside MXP | ready | User, 2026-12-24: isolate servers as part of MXP, from a ready image, with snapshots (btrfs), sometimes a separate environment per server. Today: bubblewrap for untrusted tier, trusted runs with the user's rights (status says "no isolation"). Options to compare before building: bwrap profiles per server, btrfs subvolume snapshots of a work dir, systemd-nspawn or podman image per server. |
| mem0 replaces harness memory | waiting | Kinds fact / experience / note are done. The hook `crates/adapters/MAIN/mem0/hooks/recall.sh` (SessionStart and PostToolUseFailure on Bash) is written and tested on simulated input; it is NOT wired into the client settings until the user says yes. |
| graphify: project list instead of a path | ready | User, 2026-12-24: pick from a list of projects, and add or remove entries, instead of passing a path every time. Plan: a registry file (name, root, added) kept by graphify, tools `projects list|add|remove`, every other graphify tool takes `project=<name>` and still accepts a path. |
| `omniapi` (was `openapi`) in TypeScript, inside codemode | built; switch-over left to the user | User decision (asked twice): the integrations (Gmail, Outlook, Obsidian, Notion, LLM providers, hosting and the rest) are rewritten in TypeScript as a library of codemode, not a separate server, for fewer errors and no 3.5 s Python cold start. Everything of codemode except mediactx. Each provider carries its licence (SPDX, terms link) next to its code. 2026-12-24: the services were split into `adapters/` (row below); `omniapi` keeps the model providers (llm, media, 20 rest rows). Needs: per-script host allowlist in codemode (own tools have it), API keys kept outside the sandbox. Built 2026-12-24 in `crates/adapters/MAIN/codemode/omniapi` (see its README and docs/OMNIAPI.md: 29 + 7 + 9 tests, 37 ms per call). The folder is renamed to `crates/adapters/omniapi` (a symlink `openapi` keeps the live manifest path working). Left to the user: point the `openapi` manifest of the live `servers.toml` at the new folder, rebuild and swap the codemode binary, switch the old server off, put keys in `~/.secrets`. Not moved: research, budget/stats, jev; Gmail/Outlook/Notion/hosting not run against live accounts. Renaming the separate GitHub repo is not part of it unless asked. Long term: 1000+ providers (shops, dropshipping, Shopify, email, SaaS LLM, image and video generation). |
| Everything through codemode | running | User, 2026-12-24 (asked five times): builds, tests, greps and reads go through `codemode.run` and the MXP servers, not plain shell. Shell only for git push, the daemon wrapper and what MXP cannot do. A prefer-MXP hook (below) would enforce it. |
| graphify to llmwiki seed | ready | DeepWiki-style pages from the code graph, as a codemode snippet: one page per folder with links to symbols. llmwiki is empty today. |
| Backbone ideas from dcc-mcp-core | ready | Done: `next: describe <tool>` line after search, instructions that name codemode, graphify, forge, mem0. Open: long calls with progress and resume (crate `dcc-mcp-job`), skill lint, semantic search; sizes come with the teardown. |
| Prefer-MXP hook | running | Wired 2026-12-24 on the user's word ("it should nag you when you use raw tools or Bash too"): `hooks/prefer-mxp` in `~/.claude/settings.json`, non-blocking, log in `~/.local/state/mxp/nudges.log`. Open: read the log after a few sessions and tune the rules (too noisy or too quiet), add a count to the dashboard. |

## P2 - soon

| Item | Status | Notes |
|---|---|---|
| Dashboard token | waiting | The page embeds the REST token in its HTML (`const T=...`). Proposal: HttpOnly cookie. Changes auth, so ask first. Also: page load POSTs `/v1/reload`. |
| Dashboard in a real browser | ready | Overview, Sessions, Audit and the graph widget were not looked at in a real browser; the widget's retry with a smaller `n` is untested. Separate Firefox profile only, never the user's own window. |
| forge: GitLens extras | later | Inline blame view and heatmap, commit graph widget, branch compare, worktrees, reflog. Not covered: Gitea, Bitbucket, Gerrit, org-wide issue search, merge/rebase/reset, rerun CI, pagination past 100. GitLab only tested on a fake server. |
| external: clean frees RAM, more modules | later | `clean` is designed for fake homes and temp dirs only; metadata-only rule for every `sys` report. |
| `bstruct` next steps | ready | Built and live (entry in `servers.toml`, 175 skills imported). Open: `run` for hooks and evals, export back to SKILL.md, wiring to the client in place of loading skills from files (needs the user's yes). |
| codemode `score` as its own tool | waiting | Today `snippet action=score\|rate`. User decision pending. |
| omniapi split into codemode adapters, licence module | built; not run against live accounts | User, 2026-12-24: each service (Gmail, Outlook, Obsidian, Notion, CodeRabbit, hosting) becomes its own codemode adapter with its own licence line; the model providers and the router stay in omniapi for now and are rewritten in TypeScript later, then the whole `openapi` is absorbed. The `license` tool of mediactx moves into codemode as a TypeScript module (mediactx keeps its copy until the user switches it off). Added the same day: a `websearch` adapter (backends ddg without key, searxng self-hosted, brave with a key; page text then through mediactx.read), because MXP had no web search and the model fell back on the client's WebSearch. When it lands, extend `hooks/prefer-mxp` to remind on WebSearch and WebFetch. Built 2026-12-24 in `crates/adapters/MAIN/codemode/adapters` (16 adapters: gmail, outlook, obsidian, notion, hetzner, digitalocean, vultr, linode, hosting, coderabbit, jev, license, websearch with ddg, searxng, brave; 58 Deno tests on a fake server, 15 e2e checks, 24 cargo tests; one call 25-32 ms). Left in omniapi on purpose: llm.ts (router), media.ts, api.ts with 20 `rest:*` rows. Not done: `prefer-mxp` reminder for WebSearch and WebFetch; no live account was used; the first real ddg query got a bot-check page, so ddg alone is unreliable (searxng or brave needed); the live `servers.toml` and binary were not touched; mediactx still has its own `license` tool. |
| MCP revision 2026-07-28 | checked | Probe on 2026-12-24: the gateway answers `initialize` with 2025-11-25 at most for a stateful client, and speaks the 2026-07-28 stateless form (`server/discover` lists 2024-11-05 to 2026-07-28; `tools/list` and `tools/call` with `_meta`). Children: `child.rs` tries 2026-07-28 first, then 2025-06-18. The hand-written adapters `dcc` and `forge` answer `initialize` only (fallback path). Not covered: MCP over HTTP with OAuth, tasks, elicitation. There is no spec called "2.0": the Python SDK v2 is a separate thing. |
| Lazy loading in mediactx and omniapi | done for omniapi | mediactx starts in 317 ms; omniapi is a library in codemode: one call takes 37 ms (median of 7) against 3,549 ms of the Python `openapi`. |
| MXP cleaner for its own data | later | Audit database, spill files, with protect rules. |

## P3 - tidy

- The bash wrapper comment "The daemon has its own hub..." is outdated (the wrapper is the user's repo; ask first).
- Rust warnings in the workspace.
- The old MCP servers stay until the user chooses to switch them off.
- Refresh the memory notes with the decisions above.

## Done (latest first)

- 2026-12-24 graphify flow analysis (`feb3707`): CFG with interval and pointer-state engine for C, C++ and Rust, 23 flow rules, 20 more pattern rules (93 in all), `conf` and `trace` in `check.json`. Own corpus of 184 fixtures: 86 of 87 bad found, 1 of 97 good flagged, so recall on unseen code is not shown. On the same C files: graphify 64 of 64, `clang --analyze` 23, `gcc -fanalyzer` 13. 1.2 to 1.5 s and 140 to 160 MB on 408 files. Bug found in review: the ignore lookup overflowed on line 0 in debug builds (test seen red, then green). 116 tests.

- 2026-12-24 Calls between servers have a caller: `chain.rs` (6 tests, seen red on `todo!()` then green), token `token.name` for trusted children, `via codemode` in the audit, refusal of own-server calls. Live check on the restarted daemon: graphify called from a codemode script works, `codemode.run` from codemode is refused, a forged name gets 401. `mxp-core` has 27 tests.
- 2026-12-24 Servers answer back: `nudge.rs` in `mxp-core` adds a `hint:` line to `codemode.run` answers (grep/find on code, cat of source, curl, git); 20 tests in `mxp-core`. The Bash tool of the client is out of its reach: that is the prefer-MXP hook (P1, waiting).

- 2026-12-24 `bstruct` (find, get, put, rate; 13 tests) and `dcc` (sessions, find, call; 29 tests; Blender 5.2.6 headless).

- 2026-12-24 `next:` line after search and tool-naming instructions in the gateway (tests: 14 in `mxp-core`).
- 2026-12-24 `6677357` graphify `graph.json` view, shard lock, `target-*` skipped, `sql` chars.
- 2026-12-24 `da30049` wrong-argument errors carry the tool signature.
- 2026-12-24 `986d261` two runtime workers and compact tool schemas (idle 8.2 to 7.9 MB, 14 to 4 threads).
- 2026-12-24 `7e4c425` forge: git, GitHub and GitLab in one server (43 tests).
- 2026-12-24 `cfc959b` mem0 kinds; `5669e23` external `sys` reports; `b6a378a` graphify seven tools and `map view=check`.
