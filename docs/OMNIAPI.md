# omniapi

Plan and status of the TypeScript rewrite of the Python server `openapi` (repository Gucixdev/openapi, 38 tools,
3.5 s cold start). `omniapi` is a library inside codemode: scripts call `omni.llm.ask(...)` instead of an MCP tool.
The old folder `crates/adapters/openapi` is now `crates/adapters/omniapi` and keeps the manifest of the old server
until the user switches that server off.

Update 2026-12-24 (later): the services were split off into codemode adapters, `crates/adapters/MAIN/codemode/adapters/`
(one folder per service, manifest, own tests, loaded lazily; see its README). `omni` keeps the model providers. Rows
below that say `omni.mail`, `omni.notes`, `omni.hosting` are now `adapters.gmail`, `adapters.outlook`,
`adapters.obsidian`, `adapters.notion`, `adapters.hosting` (and `hetzner`, `digitalocean`, `vultr`, `linode`).

## What moves, what is dropped

| openapi tool(s) | omniapi | Notes |
|---|---|---|
| ask, council, best, list_models | `adapters.models.ask`, `council`, `best`, `list` (free providers, 6 rows); `omni.llm.ask`, `council`, `models`, `providers` (every provider) | `adapters.models`: failover over groq, gemini, openrouter, sambanova, cerebras, nvidia in table order, per-call timeout, answer cap with a `[cut: ...]` footer, question checked by `privacy.ts`. `omni.llm`: every provider that has a key or needs none; 180 rows in `providers.json`. |
| research | `adapters.models.research` | `adapters.websearch.search`, then one `ask` over the snippets with `[n]` citations; if the search fails it asks alone and says so. The old search-grounded alternative stays: `omni.llm.ask({model: "perplexity"})`. |
| gmail_search/read/draft/send | `adapters.gmail.*` | OAuth refresh happens on the host side. |
| outlook_search/read/draft/send | `adapters.outlook.*` | Same. |
| (new, no openapi tool) slack, Google calendar/drive/docs/sheets, Microsoft calendar/OneDrive | `adapters.slack`, `gcal`, `gdrive`, `gdocs`, `gsheets`, `mscal`, `onedrive` | Reads first (search, list, read); writes are plans until `confirm: true`. Same Google and Microsoft variables as gmail and outlook; `SLACK_TOKEN`. Fake servers only. See `crates/adapters/MAIN/codemode/adapters/README.md`. |
| (new, no openapi tool) gitforge | `tools.gitforge.*` (not an adapter) | gitforge is its own gateway server; a script calls it through the run's bridge (`tools.gitforge.repo({action: "log", path})`). It was a codemode adapter `forge` for a day and was removed by the user on 2026-12-24. See "From codemode" in `crates/adapters/gitlab/README.md`. |
| obsidian_search/read/write | `adapters.obsidian.*` | Runs on the vault as working folder of the run (`cwd`); no key. |
| notion_search/read/create | `adapters.notion.*` | |
| hosting_plans/servers/create/delete | `adapters.hosting.*`, `adapters.hetzner` ... | Create and remove: Hetzner and DigitalOcean; Vultr and Linode read only. |
| image, speak, transcribe | `omni.media.*` | Files go to `./omniapi-out/` in the run's folder. |
| api, services | `omni.api(service, ...)` | The 20 `rest:*` rows left in `providers.json`. |
| coderabbit | `adapters.coderabbit.get` | Read only, `/v1/` paths only (stricter than the old tool). |
| jev | `adapters.jev.ask` | One POST to `/v1/systemone`; the request shape is from the Python code, not checked live. |
| (new) web search | `adapters.websearch` | ddg (no key, scraping), searxng (self-hosted), brave (key). |
| (moved) license | `adapters.license` | TypeScript port of the `license` tool of mediactx; the Python original is in `crates/adapters/MAIN/codemode/adapters/license/py`. |
| (moved) docs | `adapters.context7` | The `docs` tool of mediactx (Context7 library docs); the Python original is in `crates/adapters/MAIN/codemode/adapters/context7/py`. |
| budget, stats | `adapters.models.budget`, `stats` | State (calls, tokens, errors, rest times, last `x-ratelimit-*` headers, daily caps) is a JSON file `.mxp-models.json` in the run's working folder, the only place a sandboxed run can write; a different `cwd` is a different state. No key and no question text is stored. A state folder under `~/.local/state` would need a new host operation (Rust). |
| status | `adapters.models.stats` | Covered by `stats` and `budget`; no tool of its own. |
| blender, gimp, krita, godot | dropped | They start local programs: they belong to the `dcc` adapter, not to an API library. |
| video | dropped | Is `mediactx` / yt-dlp now. |
| suspicious providers (chat_at, apisfreellm), native adapters (anthropic, cloudflare), local whisper-cli and espeak-ng fallbacks | dropped | The sandbox starts no programs. Providers with a placeholder host (`YOUR-RESOURCE`) are not in the table. |

## File layout

```
crates/adapters/MAIN/codemode/
  src/omni.rs            host side: key lookup, provider table, HTTP through curl, the guard, redaction
  src/adapters.rs        host side: adapter registry, manifest checks, lazy file selection, op omni.adapters
  omniapi/               model providers
    providers.json       the table (embedded into the binary; the sandbox never reads it)
    core.ts              re-exports ../adapters/core.ts
    llm.ts media.ts api.ts   one file per family
    mod.ts               what `omni` and `import` expose
    tools/               own-tool wrappers (`// mxp-tool:` header)
    test/                tests (Deno); fake server and test transport are shared with the adapters
  adapters/              one folder per service: adapter.ts adapter.json adapter.test.ts (see its README)
```

codemode writes the `.ts` files it needs into the run's private bridge folder, so a script can use the global `omni`
or `import { ask } from "./omniapi/llm.ts"`. `check: true` also type-checks `omni` calls.

## How keys stay outside the sandbox

The script runs in bubblewrap with a cleared environment, `--allow-env=ARGS,MX_SOCK` and a read list that holds only
the working folder. It cannot read `~/.secrets` or `~/.config/openapi/keys.env` (both are masked in the sandbox as
well). All HTTP goes through one bridge request, `omni.http`, which the Rust side of codemode serves:

1. The script names a provider (`groq`), a path and a body. It never names a host: the base URL is in the table.
2. The host reads the key (environment, then `~/.secrets`, then `~/.config/openapi/keys.env`; a file that others can
   read is refused), builds the auth header and calls `curl` with the request on stdin, so the key is in no argument
   list and no file.
3. The answer is scrubbed: every key and access token the host knows is replaced by `[key]` in the body, headers and
   errors before it goes back.
4. A provider or adapter marked `guard` (mail, notes, hosting, REST services) refuses POST, PUT, PATCH and DELETE unless the
   request carries `confirm: true`. The library sets it only when the caller passed `confirm: true`; otherwise it
   returns a dry-run plan and sends nothing. Read-only POSTs (Notion search, Notion database query) are listed in the table.

Limits: the guard protects against a model's mistake, not against a script that was written to misuse the bridge:
such a script can set `confirm` itself. Keys never reach it, but it can spend a provider's free quota. Tests set
`OMNIAPI_FAKE=http://127.0.0.1:PORT` on the host side: every base URL becomes `PORT/<provider>`; the sandbox cannot set it.

## adapters.models (2026-12-24)

The LLM half of the Python server as an adapter (`crates/adapters/MAIN/codemode/adapters/models/`, details in the adapters README):
`ask`, `council`, `best`, `list`, `budget`, `stats`, `research` over six free providers (`groq`, `gemini`, `openrouter` with `:free` models, `sambanova`, `cerebras`, `nvidia`; `mistral` left out because its
docs give the free mode a limit of 0). 23 Deno tests, one end-to-end check, no new dependency. Everything was tested on fake servers; no key was available, so no real chat call was made (one anonymous read of the OpenRouter model list: 489 models, 14 with `:free`).
The allowlist is the six `base` URLs of the `provider:` rows; the manifest has no `hosts` of its own (see the adapters README). Not moved: `image`, `speak`, `transcribe` (still `omni.media`), the
suspicious-provider research mode, continuation of cut answers, the paid and keyless providers. The Python server can stay on until the user decides to switch it off.

## Adapters (2026-12-24)

Decision of the user: each service becomes its own codemode adapter, not part of one library; the model providers and
the router stay in `omni` for now, and later the router is rewritten in TypeScript and the whole `openapi` is absorbed.

- An adapter is a folder with `adapter.ts`, `adapter.json` (id, about, hosts it may reach, key variable names, which
  operations write, SPDX licence of the code and the API terms URL of the service) and its tests. It is exposed as
  `adapters.<id>.fn(...)`, loaded only for a script that names it, and `adapters.list()` names all with their licence line.
- The host side did not get weaker: the same `omni::http` serves adapters (`adapter` field instead of `provider`), with
  the same key lookup, curl on stdin, path allowlists, OAuth refresh, write guard and scrubbing. New: the manifest
  `hosts` list is checked on the host for every request and for the OAuth token URL; `base_env` adapters (searxng)
  take their address from a host-side variable, refuse anything that is not a plain http(s) URL and check it against
  `hosts` (`$SEARXNG_URL`).
- Left in omniapi: `llm.ts`, `media.ts`, `api.ts` with 20 `rest:*` rows (reasons in omniapi/README.md). `providers.json`
  has 202 rows instead of 210: the rows gmail, outlook, notion, hetzner, digitalocean, vultr, linode, coderabbit are
  now adapter manifests.
- Licence module: `adapters/license` is a TypeScript port of `crates/adapters/mediactx/.../license.py` (data: SPDX list
  as `spdx.json`, 740 licences, 86 exceptions). 37 fixed cases carry the answers of the Python tool byte for byte, and
  the test runs the Python tool live when `python3` exists. mediactx was not touched.
- Web search: `adapters.websearch` with failover ddg (HTML endpoint, scraping, no key), searxng (self-hosted), brave
  (key, USD 5 per 1,000 requests, USD 5 free credit a month). The first real ddg query answered with its bot-check
  page (plain curl): ddg is the least reliable backend; use searxng or brave for anything that must work.
- Not done: the old `openapi` Python server is not switched off; no adapter was run against a live account; the
  `prefer-mxp` hook does not yet remind on WebSearch and WebFetch (ROADMAP row); `mcp` 2.0 compatibility of MXP was not checked.

## Licence per provider family

Every line of code is own code (author of openapi and MXP), MIT in MXP; nothing is copied from another repository.
`openapi` has no LICENSE file in its tree, the author is the same person. API terms apply to use of each service.

| Family | Code | API terms |
|---|---|---|
| llm (all rows) | own code, MIT | the URL in the row's `signup` field of `providers.json` |
| gmail (adapter) | own code, MIT | https://developers.google.com/terms/api-services-user-data-policy |
| outlook, mscal, onedrive | own code, MIT | https://learn.microsoft.com/legal/microsoft-graph/ |
| gcal, gdrive, gdocs, gsheets | own code, MIT | https://developers.google.com/terms/api-services-user-data-policy |
| slack | own code, MIT | https://slack.com/terms-of-service/api |
| notion | own code, MIT | https://developers.notion.com (terms linked there) |
| obsidian | own code, MIT | none: reads and writes a folder |
| hetzner, digitalocean, vultr, linode | own code, MIT | https://www.hetzner.com/legal/terms-and-conditions, https://www.digitalocean.com/legal/terms-of-service-agreement, https://www.vultr.com/legal/tos/, https://www.linode.com/legal-tos/ |
| image, speech (together, openai, nebius, fireworks, groq, elevenlabs, pollinations) | own code, MIT | the same `signup` field; https://elevenlabs.io/terms, https://pollinations.ai |
| api (26 services) | own code, MIT | the `signup` (docs) field of the row |
| test fakes | own code, MIT | none: they are local servers |

## Status

See the end of this file for the numbers measured on the day of the build.

## Numbers after the adapter split (2026-12-24)

| What | Before the split | After |
|---|---|---|
| Cold start of one call through `codemode.run` (median of 7, fake server) | omni.llm.ask 37 ms | omni.llm.ask 39 ms; adapters.hetzner.servers 29 ms; adapters.license.ask 25 ms (offline, 740-row table); adapters.websearch.search 32 ms (ddg page parsed); adapters.models.ask 54 ms (list, chat and state file; debug binary). Python server: 3,549 ms |
| Source of omniapi (`omniapi/*.ts`) | 37,274 bytes | 15,223 bytes (without providers.json) |
| Source of the adapters (`adapter.ts` x16 + `core.ts`, `web.ts`, `list.ts`, `mod.ts`) | n/a | 65,456 bytes, of which license 20,990; manifests 9,124 bytes; `spdx.json` 53,466 bytes |
| `providers.json` | 49,095 bytes, 210 rows | 47,069 bytes, 202 rows |
| `types` (tool `types` text) | `declare const omni` 154 bytes | plus 193 bytes for `declare const adapters` |
| `codemode` binary (release) | 5,091,944 bytes | 5,261,160 bytes (+169,216) |
| Tests | 29 Deno, 7 cargo (omni.rs), 9 e2e | 73 Deno (58 adapters, 15 omniapi), 24 cargo in the crate (11 omni.rs, 6 adapters.rs, 7 others), 15 e2e |
| New Cargo dependencies | none | none |

Red before green. Deno: the adapter tests failed with 34 type errors, 17 of them "Cannot find module .../adapter.ts",
before the adapters existed; green at 58 after (one failure on the way: a fake server crash on an empty 204 answer,
fixed in the test helper). Cargo: the host tests for adapters were written together with `adapters.rs`, so there is no
red run of them; instead the checks were proven by breaking the code: with the hosts check and the write guard
switched off, 3 tests fail (`hosts_are_checked_for_adapters_and_not_for_providers`,
`guarded_adapter_refuses_writes_without_confirm`, `adapter_keys_are_scrubbed_and_never_in_the_list`); restored, 24 pass.

## Numbers (2026-12-24, first build)

| What | Python server `openapi` | omniapi in codemode |
|---|---|---|
| Cold start of one call | 3,549 ms (ROADMAP, `uv run`) | median 37 ms, min 35, max 142 (7 runs of `codemode.run` with an `omni.llm.ask` that makes 2 HTTP calls to a local fake; no network to a real provider, so the provider's own latency is on top) |
| Tool list the model searches | 38 tools, 35,566 bytes (`tools.json`) | 0 new tools; `types` gains 154 bytes (`declare const omni`), the library signatures are read from `omniapi/*.ts` (37,274 bytes of source) |
| Table of providers | inside the Python source | `providers.json`, 49,095 bytes, 210 rows, embedded in the binary |
| `codemode` binary (release) | n/a | 5,091,944 bytes against 4,893,800 for the installed release build (+198,144 bytes: library, table, `omni.rs`) |
| Tests | n/a | 29 Deno tests (fake server), 7 cargo tests in `omni.rs`, 9 end-to-end checks through the real sandbox |
| New Cargo dependencies | n/a | none (`curl` runs as a subprocess, as in the context7 adapter) |

Red before green: the Deno tests failed with 19 errors ("Cannot find module") before the modules existed, and the 7
cargo tests failed 7 of 7 against a stub of `omni.rs` before it was written.

Not verified: calls to the live Gmail, Outlook, Notion, Hetzner, DigitalOcean, Vultr, Linode, ElevenLabs and provider
APIs (field names come from their documentation and the Python code); `check: true` with `omni` through a live gateway
(the declaration was type-checked with `deno check` on a copy, a wrong argument type is rejected).
