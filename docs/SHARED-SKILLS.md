# One structure for skills, tools, techniques and memory, exported to many CLIs

Design only, 2026-12-24. No code in this document is built unless it says so. Rows it serves in
[ROADMAP.md](ROADMAP.md): "One shared structure for skills, tools, techniques and memory across agents",
"afk-mode", "Agent identity gate".

Goal: a skill, a technique or a standing rule is written once. Claude Code, Codex, Kimi Code CLI and Qwen Code each
get a thin export of it, so nothing is maintained four times. Records live in `bstruct`, short standing facts in
`mem0`, long reference pages in `llmwiki`. The tools themselves are already kept once: every CLI talks to the one
`mxp` gateway (4 tools: search, describe, call, status), and the server list is the one `servers.toml`.

Reading rule used below: every fact about a CLI carries the page it was read from (fetched 2026-12-24). A fact I could
not read is marked NOT CHECKED. Nothing is guessed.

## 1. What each CLI does (facts)

### Instructions file (always loaded)

| CLI | File and place | Source |
|---|---|---|
| Claude Code | `~/.claude/CLAUDE.md` (user), `./CLAUDE.md` or `./.claude/CLAUDE.md` (project), `./CLAUDE.local.md`; `AGENTS.md` is read only when no `CLAUDE.md` exists in the working directory or above (needs v2.1.277 or later); a `CLAUDE.md` can import it with `@AGENTS.md` | https://code.claude.com/docs/en/memory |
| Codex | `~/.codex/AGENTS.override.md` or `AGENTS.md` (first non-empty one), then per directory from the repository root down to the working directory: `AGENTS.override.md`, `AGENTS.md`, then `project_doc_fallback_filenames`; one file per directory; total cap `project_doc_max_bytes`, default 32 KiB; read once per session | https://developers.openai.com/codex/guides/agents-md (answers 308 to https://learn.chatgpt.com/docs/agent-configuration/agents-md, which is the page read) |
| Kimi Code CLI | `AGENTS.md` merged from the project root to the working directory, plus `.kimi/AGENTS.md`, exposed as the system prompt variable `${KIMI_AGENTS_MD}`; the page does not say it is loaded without the variable in the template; size limit not stated | https://moonshotai.github.io/kimi-cli/en/customization/agents.html |
| Qwen Code | `~/.qwen/QWEN.md`, `QWEN.md` in the project root, `.qwen/QWEN.local.md`; also reads an `AGENTS.md` ("If your repository already has an AGENTS.md ... Qwen reads that too", place in the repository not stated); `@path` imports | https://qwenlm.github.io/qwen-code-docs/en/users/features/memory/ |

NOT CHECKED: Kimi size limit; whether Kimi loads `AGENTS.md` when the template lacks the variable; Qwen `AGENTS.md`
search path; Qwen `context.fileName` (the settings page text was cut before it).

### Skills

| CLI | Folders read | Frontmatter | Source |
|---|---|---|---|
| Claude Code | `~/.claude/skills/<name>/SKILL.md`, `.claude/skills/<name>/SKILL.md`, nested `<dir>/.claude/skills/`, `--add-dir` directories, `<plugin>/skills/`, enterprise managed directory | all optional, `description` recommended; `name`, `description`, `when_to_use`, `allowed-tools`, `disable-model-invocation`, `user-invocable`, `paths`, `hooks`, `model`, `context`, free-form `metadata`, `license`, `compatibility`; unknown names are ignored | https://code.claude.com/docs/en/skills |
| Codex | `$CWD/.agents/skills`, `$CWD/../.agents/skills`, `$REPO_ROOT/.agents/skills`, `$HOME/.agents/skills`, `/etc/codex/skills`, bundled system skills; optional `agents/openai.yaml` (display data, `allow_implicit_invocation`, tool dependencies such as an MCP server) | `name` and `description` required | https://developers.openai.com/codex/skills (308 to https://learn.chatgpt.com/docs/build-skills) |
| Kimi Code CLI | user brand group `~/.kimi/skills/`, `~/.claude/skills/`, `~/.codex/skills/` (merged; same name: kimi over claude over codex); user generic group `~/.config/agents/skills/`, else `~/.agents/skills/` (the first existing one); project `.kimi/skills/`, `.claude/skills/`, `.codex/skills/`, `.agents/skills/`; extra: `extra_skill_dirs`, `--skills-dir` | `name` 1 to 64 chars of `a-z0-9-`, `description` 1 to 1024 chars, `license`, `compatibility` (500), `metadata`; `type: flow` for flow skills | https://moonshotai.github.io/kimi-cli/en/customization/skills.html |
| Qwen Code | personal `~/.qwen/skills/` and `~/.agents/skills/`; project `.qwen/skills/` and `.agents/skills/`; extensions `skills/`; `skills.directories` | `name` and `description` required; `priority` (sort order of the list only), `paths`, `user-invocable`, `disable-model-invocation`, `hooks`, `allowedTools`; an `allowed-tools` written for another agent is ignored | https://qwenlm.github.io/qwen-code-docs/en/users/features/skills/ |

Consequence, from these pages only: one `SKILL.md` format is read by all four, and two folders cover them:
`~/.claude/skills/` (Claude Code, and Kimi reads it too) and `~/.agents/skills/` (Codex, Qwen, Kimi).

NOT CHECKED: whether Claude Code also reads `.agents/skills` (the skills page table does not list it); what Kimi does
when the same name is in the brand group and the generic group; how Codex, Kimi and Qwen treat unknown frontmatter
fields (only Claude states "ignored"); whether Qwen reads `metadata`; whether Codex follows a symlinked skill folder.

### MCP servers: config, env vars, headers

| CLI | Config | stdio env | Headers (http) | Source |
|---|---|---|---|---|
| Claude Code | `~/.claude.json` (local and user scope), `.mcp.json` (project); `claude mcp add --env K=V name -- cmd args` | `env` object; `${VAR}` and `${VAR:-default}` expand in `command`, `args`, `env`, `url`, `headers` | `headers` object | https://code.claude.com/docs/en/mcp |
| Codex | `~/.codex/config.toml` or `.codex/config.toml` (trusted project), table `[mcp_servers.<name>]`; `codex mcp add name --env K=V -- cmd` | `env` table, `env_vars` (names forwarded from the host), `cwd`; `enabled_tools`, `disabled_tools`, `enabled = false` | `http_headers`, `env_http_headers` (header to env name), `bearer_token_env_var`, `http_headers_helper` | https://developers.openai.com/codex/mcp (308 to https://learn.chatgpt.com/docs/extend/mcp?surface=cli) |
| Kimi Code CLI | `~/.kimi/mcp.json`; `kimi mcp add --transport stdio name -- cmd`; `kimi --mcp-config-file F`, `--mcp-config JSON` | `env` object (literal values shown) | `headers` object | https://moonshotai.github.io/kimi-cli/en/customization/mcp.html |
| Qwen Code | `~/.qwen/settings.json`, `.qwen/settings.json`, project `.mcp.json`; key `mcpServers`; `qwen mcp add -e K=V name cmd args` | `env`; `$VAR` and `${VAR}` expand in `env` | `headers` with `url` or `httpUrl`; `includeTools`, `excludeTools`, `trust` | https://qwenlm.github.io/qwen-code-docs/en/users/features/mcp/ |

All four can start a stdio server with env vars, so a per-agent value (the UUID of the "Agent identity gate" row) can
reach the gateway as an env var set when the agent is launched. Kimi: whether `${VAR}` expands in its `env` or
`headers`: NOT CHECKED. Qwen: whether `headers` expand variables: NOT CHECKED.

One gateway entry per CLI, measured: the JSON for Claude Code, Kimi and Qwen is 68 bytes each, the TOML for Codex 43
bytes (`command` only, path shortened to `/path/to/mxp`). That is the whole "tools" export.

### Hooks

| CLI | Config | Session start | Stop | Source |
|---|---|---|---|---|
| Claude Code | `~/.claude/settings.json`, `.claude/settings.json`, `.claude/settings.local.json`, plugin `hooks/hooks.json`, skill frontmatter; types `command`, `http`, `mcp_tool`, `prompt`, `agent`; command timeout default 600 s | `SessionStart` (matcher `startup`, `resume`, `clear`, `compact`, `fork`): plain stdout and `additionalContext` go into the context; `additionalContext` capped at 10,000 chars | `Stop` runs when Claude finishes; exit 2 or `{"decision":"block","reason":...}` makes it continue; input has `last_assistant_message`; `continue:false` ends the turn | https://code.claude.com/docs/en/hooks |
| Codex | `$CODEX_HOME/hooks.json` (default `~/.codex/hooks.json`), `.codex/hooks.json` (trusted project), `/etc/codex/hooks.json`, inline `[hooks]` in `config.toml`; hooks on by default (`[features] hooks = false` turns off) | `SessionStart` (field `source`): plain stdout is developer context; `additionalContext` limit about 2,500 tokens | `Stop` (fields `stop_hook_active`, `last_assistant_message`): `decision:block` with `reason` continues and the reason becomes a new user prompt; exit 2 blocks | https://developers.openai.com/codex/hooks (308 to https://learn.chatgpt.com/docs/hooks) |
| Kimi Code CLI | `[[hooks]]` in `~/.kimi/config.toml` (`event`, `command`, `matcher`, `timeout` default 30 s, fails open); marked Beta; 13 events | `SessionStart` (field `source`: `startup` or `resume`); exit 0 stdout is added to the context | `Stop` (field `stop_hook_active`); exit 2 feeds stderr to the model; "Stop hooks can only re-trigger once" | https://moonshotai.github.io/kimi-cli/en/customization/hooks.html |
| Qwen Code | top-level `hooks` in `settings.json`, same shape as Claude Code (`matcher`, `hooks[]` with `type`, `command`, `timeout`); `disableAllHooks`; project hooks need approval | `SessionStart` (source: startup, resume, clear, compact, branch); plain stdout goes into the context | `Stop` (fields `stop_hook_active`, `last_assistant_message`): `decision:block` plus `reason`, or exit 2, makes it continue with the reason; at most 8 in a row (`stopHookBlockingCap`, env `QWEN_CODE_STOP_HOOK_BLOCK_CAP`) | https://qwenlm.github.io/qwen-code-docs/en/users/features/hooks/ |

All four have `UserPromptSubmit` (stated on each page above), which is what a "the user typed just now" heartbeat
needs.

NOT CHECKED: Claude Code's `Stop` input field `stop_hook_active` (the part of the page read does not list it);
whether Kimi continues the turn after a Stop block (the page says stderr is fed back, not that the turn goes on);
Codex and Qwen default hook timeouts; whether a hook in the Codex sandbox may open a loopback connection; headless
run flags of any CLI (`-p`, `exec`, `--print`).

## 2. The record

bstruct today (`crates/adapters/MAIN/bstruct/src/store.rs`): table `recs(name, version, kind, about, tags, requires,
priority, body, hash, deleted, ts)`, kinds `skill`, `playbook`, `hook`, `eval`, FTS5 over name, about, tags, body;
frontmatter keys read from a SKILL.md are `name`, `description` and, under `metadata:`, `priority`, `tags`,
`requires`. `rate` keeps scores 1 to 5. What is missing for export is two columns: `overrides` and `scope`.

```json
{
  "name": "conventions",
  "kind": "skill",
  "version": 4,
  "description": "Conventional Commits, git rules, README shape",
  "body": "# conventions\n...\n<!-- digest -->\n...",
  "tags": ["git", "docs"],
  "requires": ["cmd:git", "?cmd:gh", "skill:rules"],
  "priority": 1,
  "scope": {"projects": ["*"], "off": ["codex"]},
  "overrides": {
    "claude": {"allowed-tools": "Bash(git *)"},
    "kimi":   {"description": "shortened to 1024 chars"},
    "codex":  {"agents/openai.yaml": "policy:\n  allow_implicit_invocation: false\n"}
  }
}
```

Rules:

- `name`: `[a-z0-9-]{1,64}`. That is the Kimi rule and the strictest of the four; 46 of 46 skills in the local skills
  folder already match it.
- `description`: at most 1024 characters (Kimi). Measured on the 46 local skills: 1 is over (1,086 bytes); the exporter
  cuts it for Kimi and `check` reports it.
- `body`: Markdown, digest marker as today; long sections are `name/part` records.
- `tags`, `requires`, `priority`: stay in `metadata` in the exported file (Claude Code and Kimi document `metadata`;
  Qwen names a top-level `priority`: its `metadata` is NOT CHECKED).
- `requires` gets one new prefix, `mcp:server.tool`, checked against the MXP catalog; today other prefixes are
  listed as "not checked".
- `overrides.<cli>`: frontmatter keys to add or replace for that CLI only, plus extra files (Codex
  `agents/openai.yaml`). A key a CLI does not know is dropped for that CLI, not written.
- `scope`: which projects and which CLIs get the record, so the dashboard switch (see the block list row of the
  roadmap) is a write to this field and the next export drops or adds the folder.
- `version` and `hash`: as today; an export writes the version into `metadata.version`, so a stale copy is found.

Where each kind of knowledge lives (one place each, never copied):

| What | Where | Why there | Loaded |
|---|---|---|---|
| Standing rule, short fact (up to about 300 bytes) | mem0 `note` (`name`, `description`, `trigger`) | searchable by words, always cheap; `hooks/recall.sh` prints them at session start, 8 hits, 3,000 bytes at most | every session start, by the hook |
| Skill, playbook, technique (a procedure) | bstruct record | versioned, rated, has `requires` | on demand: description in the CLI list, body by `bstruct.get` or the exported file |
| Long explanation, source, reference | llmwiki page (`[[links]]`) | many pages, links, lint | on demand: a record's body names `wiki:<page>` |
| MCP tools | the MXP catalog (`servers.toml`) | already once | the CLI sees only the 4 gateway tools |
| Hook and eval scripts | bstruct kinds `hook`, `eval` | versioned; `run` is not built | exported as settings text, never written to a live config |

## 3. Export formats and size

Measured on one real skill, `code` from the local skills folder (`~/.claude/skills/code/SKILL.md`, 18 files in the
folder with its references), and on all 46 skills with a `SKILL.md`.

| Export | What is written | `code` | All 46 |
|---|---|---|---|
| Full copy | the `SKILL.md` as it is | 3,723 bytes (frontmatter 1,036, body 2,687) | 239,957 bytes |
| Thin stub | `name`, `description`, a 1-line body "call `bstruct.get` with name=X" | 458 bytes | 24,503 bytes (10.2 percent of the full copy) |
| bstruct digest | what `bstruct.get` returns without `part` | 1,485 bytes (README figure) | not measured |
| Index block for an instructions file | one line `- name: description` per skill | 348 bytes | 19,115 bytes |
| Session-start recall | `recall.sh` output | up to 3,000 bytes (cap), 16 ms per run | per session |
| Gateway entry | MCP config for the one `mxp` server | 68 bytes JSON or 43 bytes TOML | per CLI |

The index block for all 46 skills (19,115 bytes) is 58 percent of Codex's 32 KiB `AGENTS.md` budget, and the CLIs
already list every skill description from the folder; so the instructions file gets only a pointer (about 114 bytes:
"Memory and skills come from the MXP gateway: call mem0.search (agent_id mxp-dev) first, bstruct.find for a skill.")
and no index.

Per CLI:

| CLI | Skills go to | Instructions file | MCP entry | Session-start hook |
|---|---|---|---|---|
| Claude Code | `~/.claude/skills/<name>/SKILL.md` | one `@`-import line or the pointer in `~/.claude/CLAUDE.md` | `claude mcp add mxp -- /path/to/mxp` | `SessionStart` command `recall.sh` |
| Codex | `~/.agents/skills/<name>/SKILL.md` (+ `agents/openai.yaml` when overridden) | pointer in `~/.codex/AGENTS.md` | `[mcp_servers.mxp]` in `config.toml` | `SessionStart` in `hooks.json` |
| Kimi Code CLI | the same `~/.claude/skills/` (it merges it) or `~/.config/agents/skills/`; names and descriptions must pass the Kimi limits | `AGENTS.md`; needs the template variable | `kimi mcp add --transport stdio mxp -- /path/to/mxp` | `[[hooks]]` `SessionStart` in `config.toml` |
| Qwen Code | `~/.agents/skills/` | `QWEN.md` or `AGENTS.md` | `qwen mcp add mxp /path/to/mxp` | `hooks.SessionStart` in `settings.json` |

Modes: `thin` (stub, the body comes from `bstruct.get`; empty if the gateway is down) and `full` (a copy, works
offline, goes stale). Default `thin` for skills with `requires: mcp:bstruct`, `full` for the rest. The exporter prints
what it would write and writes only into a folder it is given (`--dest`); it never touches `~/.claude`,
`~/.codex`, `~/.kimi` or `~/.qwen` by itself. Settings and hook snippets come out as text for a person to paste.

## 4. How afk-mode uses each CLI's hooks

The server cannot push text into a model that is waiting for the user: no CLI page read describes a way to inject a
prompt from outside. It can act at moments the CLI calls it. Those moments exist in all four:

| Moment | Hook | What afk-mode does |
|---|---|---|
| The user typed | `UserPromptSubmit` (all four) | stores "user active" with the session id and time |
| The model works | `PostToolUse` (Claude Code, Codex, Kimi, Qwen: all list it) | stores "model active" |
| The model finished | `Stop` | asks afk-mode: is the user away, is there a next task? If yes, answers "block, reason = next task" and the CLI continues; if no, prints nothing and the CLI stops |
| A session begins | `SessionStart` | registers the session (UUID, CLI name, project) and prints the standing rules, as `recall.sh` does today |

Per CLI, from the facts above:

- Claude Code: `Stop` with `decision:block` and `reason`, or exit 2. A hook of type `http` could post straight to a
  local endpoint, and type `mcp_tool` could call an MCP tool without a script (both read on the hooks page, neither
  tried). Loop limit on repeated blocks: NOT CHECKED.
- Codex: `Stop` with `decision:block`; the reason becomes a new user prompt, so the next task text goes in `reason`.
  `stop_hook_active` is the loop guard the CLI gives. Repeat limit: NOT CHECKED.
- Qwen Code: same shape as Claude Code; the CLI itself stops after 8 blocks in a row, so afk-mode hands out at most 8
  tasks per user prompt there and says so in its log.
- Kimi Code CLI: the page says a Stop hook "can only re-trigger once", so one task per stop, and whether the turn
  continues after exit 2 is NOT CHECKED. Hooks are Beta. Treat Kimi as the weakest of four until tried.

"Away" stays what the roadmap row says: metadata only (time since the last `UserPromptSubmit` of any session, logind
idle hint, lock state), never input devices or screen content. "Stood still for a few minutes" has no hook in any of
the four (a hook fires only on an event), so the model-idle part works only through `Stop` and through the hook
timeout: a `Stop` hook may wait inside its timeout (Claude Code command default 600 s, Kimi 30 s default) before
deciding, which is the only wait documented. A longer wait needs the CLI's own scheduler (Claude Code `ScheduleWakeup`,
named in the roadmap row; the others NOT CHECKED) or a launcher that starts a new headless run (flags NOT CHECKED).

Every one of these hooks is a small script that calls the daemon over loopback with the token from `rest.json`, like
`recall.sh`: no new network path. The sessions and who did what come from the agent UUID gate, passed as an env var in
the MCP entry (all four can set env on a stdio server).

## 5. Build plan, ranked

| # | Step | Size | Needs |
|---|---|---|---|
| 1 | `bstruct export`: `--cli claude\|agents`, `--mode thin\|full`, `--dest DIR`, writes `SKILL.md` folders from records (the parser in `doc.rs` already reads the same format); round trip test: export then `put import` gives the same hash | about 250 lines of Rust, 4 tests | nothing |
| 2 | Pointer and gateway snippets as text per CLI (section 3 table), printed by `bstruct export --snippets`; tested by parsing the TOML and JSON back | about 80 lines, 2 tests | step 1 |
| 3 | Schema: columns `overrides` and `scope`, `put` and `get` fields, migration of the existing database (additive), `requires` prefix `mcp:` | about 120 lines, 3 tests | step 1 |
| 4 | `bstruct check --cli kimi`: name and description limits of section 2, unknown keys per CLI; the 1 over-long description of 46 is the first real finding | about 60 lines, 2 tests | step 3 |
| 5 | Session hooks for Codex, Kimi, Qwen: the same `recall.sh` (plain stdout is context on all four per the pages above) plus the settings text per CLI; first test of the NOT CHECKED items by running each CLI once in a throw-away home, with the user's go-ahead | about 40 lines of docs and 1 test per CLI | steps 1 to 2 |
| 6 | afk-mode MVP: queue, heartbeat store, `Stop` hook answer for Claude Code and Codex first (the two with documented continue semantics), then Qwen, then Kimi | about 400 lines of Rust, 10 tests, depends on the agent UUID gate | step 5 and the identity row |

Order reason: steps 1 and 2 give the user visible value alone (one folder written from one store, 24,503 bytes instead
of 239,957 for the thin mode); 3 and 4 make exports safe; 6 is the largest and rests on facts that are still NOT CHECKED.

## 6. Open items

- Claude Code reading `.agents/skills`; Kimi duplicate handling across its two groups (decides whether to export
  into both folders or only `~/.agents/skills/` plus Claude's own).
- Frontmatter strictness of Codex, Kimi, Qwen with unknown keys (decides whether `metadata` is safe in all four).
- The real reply shape of the daemon's `/v1/call` (three shapes are handled in `recall.sh`; not confirmed against the
  live daemon because the codemode sandbox hides `rest.json`).
- Hook timeouts and loopback access inside the Codex sandbox.
- Whether an agent needs a per-agent copy of a rule (project-specific mem0 `agent_id`), or the UUID gate covers it.
