# MXP roadmap

Open work, highest priority first. Each line: what, status, where it comes from. Updated at the end of every
task that changes it; finished items move to "Done" with the commit. Last update: 2026-12-24.

Status words: `running` (an agent is on it), `ready` (can start now), `waiting` (needs a decision), `later`.

## P0 - in progress

| Item | Status | Notes |
|---|---|---|
| graphify flow-aware static analysis | running | Control-flow graph and interval domain per function; integer overflow, narrowing casts, division by zero, size arithmetic; C/C++ memory state (use after free, double free, leak, null, uninitialised); taint source to sink; rules for Go, Java, C#, Kotlin, PHP, Ruby, Lua, Zig, Swift. Proof: labelled corpus of 80+ good/bad cases, comparison with clang-tidy, clang analyzer, gcc -fanalyzer, clippy, shellcheck. It is a "may" analysis, not formal verification. Tool list stays under 4,000 bytes: new views are `focus` values of `map view=check`. |
| DCC-MCP teardown and bridge | running | `dcc-mcp-core` and its adapters (Blender, Maya, Houdini, Godot, Unreal, Photoshop, Unity, GIMP, Krita) are MIT. Teardown report, list of backbone ideas with sizes, then one `dcc` server in `crates/adapters/dcc` (Blender first). The user's own running Blender is never driven by tests. |

## P1 - next

| Item | Status | Notes |
|---|---|---|
| Cross-use of tools | ready | Trusted servers already get `MXP_REST` and `MXP_TOKEN`; only codemode uses them. Plan: small `mxp-client` crate extracted from the codemode bridge, nesting depth limit (about 4) and refusal of calls to the caller's own server in `mxp-core`, caller name in the audit row, then a shared result shape (`file:line`, symbol ids). First pair to prove it: forge to graphify. |
| `bstruct` | waiting | User: key for the whole project. Typed, versioned, indexed skills, playbooks, hooks, evals loaded lazily. Recommended v1: find, get, put, rate; run later. Not designed. |
| mem0 replaces harness memory | waiting | Kinds fact / experience / note are done. The hook `crates/adapters/MAIN/mem0/hooks/recall.sh` (SessionStart and PostToolUseFailure on Bash) is written and tested on simulated input; it is NOT wired into the client settings until the user says yes. |
| `omniapi` (was `openapi`) in TypeScript | waiting | User decision: rename to `omniapi` and port to TypeScript as a library of codemode, for fewer errors and no 3.5 s Python cold start. Needs: per-script host allowlist in codemode (own tools have it), API keys kept outside the sandbox. Touches the folder `crates/adapters/openapi`, the `openapi` entry of the live `servers.toml` and the separate repo; the repo rename on GitHub is not part of it unless asked. Long term: 1000+ providers (shops, dropshipping, Shopify, email, SaaS LLM, image and video generation). |
| graphify to llmwiki seed | ready | DeepWiki-style pages from the code graph, as a codemode snippet: one page per folder with links to symbols. llmwiki is empty today. |
| Backbone ideas from dcc-mcp-core | ready | Done: `next: describe <tool>` line after search, instructions that name codemode, graphify, forge, mem0. Open: long calls with progress and resume (crate `dcc-mcp-job`), skill lint, semantic search; sizes come with the teardown. |
| Prefer-MXP hook | waiting | A PreToolUse hook that tells the model to use codemode or graphify when it reaches for grep, cat, find, curl or cargo in Bash. Needs the user's yes to touch client settings (same as recall.sh). |

## P2 - soon

| Item | Status | Notes |
|---|---|---|
| Dashboard token | waiting | The page embeds the REST token in its HTML (`const T=...`). Proposal: HttpOnly cookie. Changes auth, so ask first. Also: page load POSTs `/v1/reload`. |
| Dashboard in a real browser | ready | Overview, Sessions, Audit and the graph widget were not looked at in a real browser; the widget's retry with a smaller `n` is untested. Separate Firefox profile only, never the user's own window. |
| forge: GitLens extras | later | Inline blame view and heatmap, commit graph widget, branch compare, worktrees, reflog. Not covered: Gitea, Bitbucket, Gerrit, org-wide issue search, merge/rebase/reset, rerun CI, pagination past 100. GitLab only tested on a fake server. |
| external: clean frees RAM, more modules | later | `clean` is designed for fake homes and temp dirs only; metadata-only rule for every `sys` report. |
| codemode `score` as its own tool | waiting | Today `snippet action=score\|rate`. User decision pending. |
| Lazy loading in mediactx and openapi | later | mediactx starts in 317 ms, openapi in 3,549 ms (Python, cold). |
| MXP cleaner for its own data | later | Audit database, spill files, with protect rules. |

## P3 - tidy

- `crates/mxp-core` test count in the main README is stale (12 now, README says 11).
- The bash wrapper comment "The daemon has its own hub..." is outdated (the wrapper is the user's repo; ask first).
- Rust warnings in the workspace.
- The old MCP servers stay until the user chooses to switch them off.
- Refresh the memory notes with the decisions above.

## Done (latest first)

- 2026-12-24 `next:` line after search and tool-naming instructions in the gateway (tests: 14 in `mxp-core`).
- 2026-12-24 `6677357` graphify `graph.json` view, shard lock, `target-*` skipped, `sql` chars.
- 2026-12-24 `da30049` wrong-argument errors carry the tool signature.
- 2026-12-24 `986d261` two runtime workers and compact tool schemas (idle 8.2 to 7.9 MB, 14 to 4 threads).
- 2026-12-24 `7e4c425` forge: git, GitHub and GitLab in one server (43 tests).
- 2026-12-24 `cfc959b` mem0 kinds; `5669e23` external `sys` reports; `b6a378a` graphify seven tools and `map view=check`.
