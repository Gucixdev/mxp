# omniapi

Plan and status of the TypeScript rewrite of the Python server `openapi` (repository Gucixdev/openapi, 38 tools,
3.5 s cold start). `omniapi` is a library inside codemode: scripts call `omni.llm.ask(...)` instead of an MCP tool.
The old folder `crates/adapters/openapi` is now `crates/adapters/omniapi` and keeps the manifest of the old server
until the user switches that server off.

## What moves, what is dropped

| openapi tool(s) | omniapi | Notes |
|---|---|---|
| ask, council, best, list_models | `omni.llm.ask`, `council`, `models`, `providers` | Failover over every provider that has a key or needs none; 180 rows in `providers.json`. |
| research | dropped | One prompt to a search-grounded model: `omni.llm.ask({model: "perplexity"})`. |
| gmail_search/read/draft/send | `omni.mail.gmail.*` | OAuth refresh happens on the host side. |
| outlook_search/read/draft/send | `omni.mail.outlook.*` | Same. |
| obsidian_search/read/write | `omni.notes.obsidian.*` | Runs on the vault as working folder of the run (`cwd`); no key. |
| notion_search/read/create | `omni.notes.notion.*` | |
| hosting_plans/servers/create/delete | `omni.hosting.*` | Hetzner, DigitalOcean, Vultr, Linode. |
| image, speak, transcribe | `omni.media.*` | Files go to `./omniapi-out/` in the run's folder. |
| api, services, coderabbit | `omni.api(service, ...)` | 26 REST services from `services.json`, coderabbit is one of them. |
| jev | later | One POST; fits as a `rest:` row once the format of its answer is checked. |
| budget, stats, status | later | They need state that survives a run (a counter file or a codemode db table); a run is a fresh process. Each answer carries provider, model, tokens and tried providers instead. |
| blender, gimp, krita, godot | dropped | They start local programs: they belong to the `dcc` adapter, not to an API library. |
| video | dropped | Is `mediactx` / yt-dlp now. |
| suspicious providers (chat_at, apisfreellm), native adapters (anthropic, cloudflare), local whisper-cli and espeak-ng fallbacks | dropped | The sandbox starts no programs. Providers with a placeholder host (`YOUR-RESOURCE`) are not in the table. |

## File layout

```
crates/adapters/MAIN/codemode/
  src/omni.rs            host side: key lookup, provider table, HTTP through curl, the guard, redaction
  omniapi/
    providers.json       the table (embedded into the binary; the sandbox never reads it)
    core.ts              transport, errors, dry-run plans
    llm.ts mail.ts notes.ts media.ts hosting.ts api.ts   one file per family
    mod.ts               what `omni` and `import` expose
    tools/               own-tool wrappers (`// mxp-tool:` header)
    test/                fake servers and tests (Deno)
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
4. A provider marked `guard` (mail, notes, hosting, REST services) refuses POST, PUT, PATCH and DELETE unless the
   request carries `confirm: true`. The library sets it only when the caller passed `confirm: true`; otherwise it
   returns a dry-run plan and sends nothing. Read-only POSTs (Notion search, Notion database query) are listed in the table.

Limits: the guard protects against a model's mistake, not against a script that was written to misuse the bridge:
such a script can set `confirm` itself. Keys never reach it, but it can spend a provider's free quota. Tests set
`OMNIAPI_FAKE=http://127.0.0.1:PORT` on the host side: every base URL becomes `PORT/<provider>`; the sandbox cannot set it.

## Licence per provider family

Every line of code is own code (author of openapi and MXP), MIT in MXP; nothing is copied from another repository.
`openapi` has no LICENSE file in its tree, the author is the same person. API terms apply to use of each service.

| Family | Code | API terms |
|---|---|---|
| llm (all rows) | own code, MIT | the URL in the row's `signup` field of `providers.json` |
| gmail | own code, MIT | https://developers.google.com/terms/api-services-user-data-policy |
| outlook | own code, MIT | https://learn.microsoft.com/legal/microsoft-graph/ |
| notion | own code, MIT | https://developers.notion.com (terms linked there) |
| obsidian | own code, MIT | none: reads and writes a folder |
| hetzner, digitalocean, vultr, linode | own code, MIT | https://www.hetzner.com/legal/terms-and-conditions, https://www.digitalocean.com/legal/terms-of-service-agreement, https://www.vultr.com/legal/tos/, https://www.linode.com/legal-tos/ |
| image, speech (together, openai, nebius, fireworks, groq, elevenlabs, pollinations) | own code, MIT | the same `signup` field; https://elevenlabs.io/terms, https://pollinations.ai |
| api (26 services) | own code, MIT | the `signup` (docs) field of the row |
| test fakes | own code, MIT | none: they are local servers |

## Status

See the end of this file for the numbers measured on the day of the build.

## Numbers (2026-12-24)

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
