# adapters

Services as codemode adapters: one folder per service, each with its code, a manifest and its own tests. A script that
names an adapter gets it as a global: `await adapters.gmail.search({q: "from:x"})`. `adapters.list()` returns every
adapter with its hosts, key names, the operations that write and a licence line. Asking free LLM providers (`ask`,
`council`, `best`, `list`, `budget`, `stats`, `research`) is `adapters.models`; the rest of the model providers (the old router,
image, speech, the 20 `rest:*` rows) stay in [../omniapi](../omniapi/README.md) as `omni.*`.

```ts
const hits = await adapters.websearch.search({ query: "tokio tutorial", n: 5 });  // [{title, url, snippet}] + next line
await adapters.hetzner.create({ name: "n", plan: "cx22", region: "fsn1", image: "debian-12" });  // dry-run plan
await adapters.hetzner.create({ ..., confirm: true });                                           // created
console.log(await adapters.license.ask("GPL-3.0-only, Apache-2.0 -> MIT"));
console.log(await adapters.context7.docs("tokio", "spawn a task"));                              // library docs, free
const a = await adapters.models.ask("what is a monad?");                                         // groq, else gemini, openrouter, ...
console.log(a.provider, a.model, a.text, a.tried, a.skipped);
```

## Connectors tab and keys

The dashboard tab `#w-codemode/connectors` (formerly `tools`, the old link still works) lists these adapters with the own
tools: a switch per adapter, and for each key name in its manifest a password field with `save` and `clear`. A key typed there
is stored in `keys/keys.env` in the state dir (folder 0700, file 0600, written atomically, outside every repo), is used
only when the environment, `~/.secrets` and `~/.config/openapi/keys.env` have none, and is never shown again: the page
learns only `set here`, `set on the host` or `not set`. An adapter that was `no key` is on at the next run. Only names listed
under `auth` or `base_env` in some `adapter.json` can be set, so a new adapter's keys get a field with no other change.
Details and limits: [../README.md](../README.md#keys).

## How it works

- Loaded lazily. `src/adapters.rs` embeds every folder in the binary and writes into the run only the adapters whose id
  appears in the code, plus what they `uses` and the shared files they list. A script that names `gmail` gets
  `core.ts`, `list.ts`, `mod.ts` and `gmail/`: nothing else (an end-to-end test checks the file list). A name computed
  at run time (`adapters[n]`) loads all of them; `check: true` also does, because the declarations import them all.
  A script that names no adapter gets no `adapters` global and no bridge.
- Keys stay on the host. The adapter code runs in the sandbox and asks the bridge (`omni.http` with `adapter: "<id>"`).
  `src/omni.rs` reads the key (environment, `~/.secrets`, `~/.config/openapi/keys.env`, then the key file the dashboard
  writes), adds it, calls `curl` with the request on stdin and scrubs the key from the answer. The manifest lists key
  variable NAMES only; those names are also the only ones the connectors tab can set.
- The manifest is the allowlist. `hosts` lists every host the adapter may reach (the base, the OAuth token host, or
  `$VAR` for the address in an environment variable); a request to another host is refused on the host side, even
  when a script bypasses the library. `src/adapters.rs` checks the manifests on start and in a test (id equals folder,
  base and token host inside `hosts`, key names are variable names, `guard` when the adapter writes, `uses` exist, no
  id equal to a provider name).
- Writes are plans. An operation listed in `writes` returns a dry-run plan and sends nothing until `confirm: true`; the
  host refuses a write without `confirm` again. `confirm` protects against a model's mistake, not against a hostile
  script: such a script can set it itself (the key still never reaches it).
- One exception to "the manifest is the allowlist": `models` has no `base` of its own. It sends `provider:` requests,
  and the host lets those reach only the `base` of that row of `omniapi/providers.json`. The six hosts are named in its
  manifest notes and a test checks that its table (`models/providers.json`: name, base, key variable) equals those rows;
  a per-adapter `hosts` list for several bases would need a change in `src/omni.rs`.

`adapter.json` fields: `id`, `about`, `kind`, `base` or `base_env`, `auth` (`t` and the variable names; `optional: true` on a
bearer, header, query or basic key means the adapter works without it and the host adds the key only when it has one), `headers`,
`guard`, `read_post` (POST paths that only read), `hosts`, `uses`, `shared`, `files`, `writes`, `notes`,
`license` (`spdx` of the code, `api_terms` URL of the service).

## Adapters

| Adapter | Does | Hosts | Key variables | Writes (plan until confirm) | Tests |
|---|---|---|---|---|---|
| `gmail` | search, read, draft, send | gmail.googleapis.com, oauth2.googleapis.com | GOOGLE_ACCESS_TOKEN or GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET, GOOGLE_REFRESH_TOKEN | draft, send | 5 |
| `outlook` | search, read, draft, send | graph.microsoft.com, login.microsoftonline.com | MS_ACCESS_TOKEN or MS_CLIENT_ID, MS_CLIENT_SECRET, MS_REFRESH_TOKEN | draft, send | 2 |
| `obsidian` | search, read, write in a vault folder (the run's `cwd`, confined by realpath) | none | none | write | 3 |
| `notion` | search, read, create | api.notion.com | NOTION_API_KEY | create | 3 |
| `hetzner`, `digitalocean` | servers, plans, create, remove | api.hetzner.cloud, api.digitalocean.com | HCLOUD_TOKEN, DIGITALOCEAN_TOKEN | create, remove | 2 each |
| `vultr`, `linode` | servers, plans (read only) | api.vultr.com, api.linode.com | VULTR_API_KEY, LINODE_TOKEN | none | 1 each |
| `hosting` | the four above behind one call (`servers`, `plans`, `create`, `remove`) | those four | those four | create, remove | 3 |
| `coderabbit` | `get` under `/v1/`, read only | api.coderabbit.ai | CODERABBIT_API_KEY | none | 2 |
| `jev` | `ask({state, questions})` | api.typesafe.ai | TYPESAFE_API_KEY | none | 2 |
| `deepwiki` | `structure(repo)`, `contents(repo, topic?)`, `ask(repo, question)` over the public DeepWiki MCP server; `repo` is `owner/name`; text capped at 12,000 bytes | mcp.deepwiki.com | none | none | 9 |
| `context7` | `docs(lib, q, {version?, max?})` (a name or an id such as `/vercel/next.js`; a name resolves to the best id, the reply starts with `lib=<id>` and the other candidates), `resolve(name, q?)`; text capped at 10,000 bytes (`max` 500 to 100,000) | context7.com | CONTEXT7_API_KEY, optional | none | 9 |
| `license` | lookup by id or text, permissive or copyleft, what may be combined, compatibility with MIT, Apache-2.0, GPL; licence text | raw.githubusercontent.com (text only; all else is offline) | none | none | 10 |
| `websearch` | `search({query, n?, backend?, site?, recency?})` with failover ddg, searxng, brave; `backends()` | none itself | none | none | 5 |
| `models` | `ask(q, {model?, system?, task?, max?, max_tokens?, timeout_s?, tries?})` over groq, gemini, openrouter (`:free` models), sambanova, cerebras, nvidia in that order; `council`, `best`, `list`, `budget({limit?})`, `stats`, `research` (uses `websearch`); answer capped at 12,000 bytes (`max` 500 to 100,000) | the six hosts of the table (see the note above) | GROQ_API_KEY, GEMINI_API_KEY, OPENROUTER_API_KEY, SAMBANOVA_API_KEY, CEREBRAS_API_KEY, NVIDIA_API_KEY (each optional: a provider without a key is skipped) | none | 23 |
| `ddg`, `searxng`, `brave` | one backend each | html.duckduckgo.com, `$SEARXNG_URL`, api.search.brave.com | none, SEARXNG_URL, BRAVE_API_KEY | none | 5, 3, 3 |
| `slack` | `search(query)`, `channels()`, `history(channel, {oldest, latest})`, `users()`, `post({channel, text, thread})` | slack.com | SLACK_TOKEN | post | 7 |
| `gcal` | `calendars()`, `events({from, to, q, calendar})`, `get(id)`, `create({summary, start, end, attendees, notify})` | www.googleapis.com, oauth2.googleapis.com | GOOGLE_ACCESS_TOKEN or GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET, GOOGLE_REFRESH_TOKEN | create | 7 |
| `gdrive` | `search(query)`, `recent()`, `get(id)`, `read(id)` (Docs and Slides as text, Sheets as CSV, text files; binary files and folders refused) | www.googleapis.com, oauth2.googleapis.com | the same GOOGLE_* | none | 4 |
| `gdocs` | `read(id)`, `create({title})`, `append({id, text})` | docs.googleapis.com, oauth2.googleapis.com | the same GOOGLE_* | create, append | 4 |
| `gsheets` | `info(id)`, `read(id, range)`, `append`, `update` (values are stored as typed text, never evaluated as formulas) | sheets.googleapis.com, oauth2.googleapis.com | the same GOOGLE_* | append, update | 4 |
| `mscal` | `events({from, to})`, `search(query)`, `get(id)`, `create({subject, start, end, attendees})` (Graph invites the attendees when it creates the event; the plan says so) | graph.microsoft.com, login.microsoftonline.com | MS_ACCESS_TOKEN or MS_CLIENT_ID, MS_CLIENT_SECRET, MS_REFRESH_TOKEN | create | 5 |
| `onedrive` | `list({path})`, `search(query)`, `get(id)`, `upload({path, text, replace})` | graph.microsoft.com, login.microsoftonline.com | the same MS_* | upload | 5 |
| `forge` | the git forge server `gitforge` from a script: `status`, `log`, `diff`, `show`, `blame`, `find`, `remote` (GitHub and GitLab reads), `gate` (the push dry run), `view(tool, args)`, `change(args)`; the run's folder is the default repository; text capped at 8,000 bytes (`max` 500 to 100,000) | none of its own: the gateway server reads the repo and reaches github.com and gitlab.com | none (the server holds the git credentials) | change | 9 |

The seven rows from `slack` down share `svc.ts` (capped answers with the `[cut: ...]` footer, error messages with the wait on a 429,
the missing-key and refused-refresh messages, the `privacy.ts` check of everything that leaves). Reads answer as short tab-separated
lines, not JSON. A search text, a message or a cell that looks like a secret, a local path or an e-mail address is refused; so an
address cannot be searched for, and attendees are the one place an address may appear (checked for shape).

`adapters/test/manifest.test.ts` adds 6 more tests over all manifests. 159 Deno tests in the folder (150 before `forge`, 114 before the seven service adapters), plus 1 live test of `context7` that runs only with `MXP_LIVE=1`.

### deepwiki: what it is and what was checked (2026-12-24)

- Service: DeepWiki, the generated wiki of Cognition (Devin) for GitHub repos. Public MCP server `https://mcp.deepwiki.com/mcp`
  (Streamable HTTP; `/sse` is legacy and being deprecated), free, no authentication, public repos only
  ([docs](https://docs.devin.ai/work-with-devin/deepwiki-mcp)).
- Tools (names and fields from the server's own tool list): `read_wiki_structure {repoName}`, `read_wiki_contents {repoName}`
  (no topic argument: `contents(repo, topic)` filters the sections on our side), `ask_wiki_question {repoName, question}`
  (the server also takes a list of up to 10 repos; this adapter sends one). Reply: `result.content[{type:"text", text}]`.
- Protocol: JSON-RPC 2.0 over POST with `Accept: application/json, text/event-stream`, per MCP
  [2025-11-25 Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports): `initialize`,
  then `notifications/initialized` (202), then `tools/call`; `MCP-Protocol-Version` on later requests, `MCP-Session-Id`
  when the server mints one. Seen on 2026-12-24: `initialize` answered `200 text/event-stream` (`event: message` and a `data:`
  line), `serverInfo` DeepWiki 4.0.2, protocolVersion 2025-11-25, no session id header. The client reads JSON and SSE
  replies and keeps a session id if one comes (tested on the fake only).
- MCP revision 2026-07-28 ([streamable-http](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http))
  drops `initialize` and sessions for per-request `_meta` and `Mcp-Method` headers. DeepWiki answered the 2025-11-25 form, so
  this adapter does not speak the stateless form; it would be a second client path if the server moves.
- Limits and terms: no rate limit is published for the MCP server (searched the docs 2026-12-24); HTTP 429 is reported as
  "rate limited". No terms page is named for the MCP server itself; `api_terms` points to its docs page. The docs call the
  public Q and A "basic"; the full Ask Devin is in the Devin app.
- Private repos: need a Devin account and `https://mcp.devin.ai/mcp` with `Authorization: Bearer <API key>`. NOT supported
  here (no key is read, no other host is allowed).
- Privacy: the repo name and the question go to `mcp.deepwiki.com`. `ask` refuses a question that looks like a secret (provider
  key shapes, bearer token or JWT, `password=...`, long random token), a local path (`/home/...`, `~/...`, `C:\...`) or an
  e-mail address, before anything is sent (`privacy.ts`; a filter against accidents, not a guarantee).
- Size: every call returns at most 12,000 bytes, cut at a line, with a last line `[cut: N of M bytes shown; ...]` that says how
  to get the rest (`contents(repo, "<topic>")` for one page, a narrower question for `ask`). An answer can take a while:
  one real `ask` took 10.1 s for the three requests, so pass `timeout_s` of 120 or more to `codemode.run`.
- The MCP client (under 90 lines) lives in `deepwiki/adapter.ts`; it moves to a shared `mcp.ts` when a second adapter needs MCP over HTTP.

### context7: what it is and what was checked (2026-12-24)

- Service: Context7 by Upstash, up-to-date library docs for coding assistants. This adapter is the old `docs` tool of mediactx
  (Python, `crates/adapters/MAIN/codemode/adapters/context7/py`) as TypeScript. It uses the REST API, not the MCP server, so no MCP client is needed.
- Endpoints (from the [API guide](https://github.com/upstash/context7/blob/master/docs/api-guide.mdx) and seen live): `GET https://context7.com/api/v2/libs/search?libraryName&query`
  gives `{"results":[{id,title,description,totalSnippets,versions,...}]}`; `GET /api/v2/context?libraryId&query[&version]` gives markdown text
  (`text/plain`). Errors are JSON `{"error","message"}`: `library_not_found` (404), `no_libraries_found` (404), `invalid_api_key` (401),
  `validation_error` (400, an unknown `version`), and 429 with `Retry-After`. `version` as a query parameter was accepted by the real API
  (a version of tokio gave 1,405 bytes against 3,657 without; `nonsense` gave 400); a version in the id (`/tokio-rs/tokio/tokio-1.0.0`) gave the same text.
- Key: none needed. Anonymous calls answered 200 with the headers `Context7-Quota-Tier: anonymous`, `RateLimit-Limit: 500`. A key
  (`CONTEXT7_API_KEY`, `ctx7sk...`, made at context7.com/dashboard) raises the limit; a wrong key is answered 401 even on a call that needs none. The manifest says
  `optional: true`: the host adds `Authorization: Bearer <key>` only when the key is in the environment or `~/.secrets`, and scrubs it from every answer.
  The size of the quota of a keyed account and the terms for heavy use were not checked.
- Privacy: the library name, the question and the version go to `context7.com`. A name or question that looks like a secret, a local path or an
  e-mail address is refused before anything is sent (`privacy.ts`; a filter against accidents, not a guarantee). The question is at most 2,000 characters.
- Size: the docs text is capped at 10,000 bytes by default (the old tool: 10,000 characters), cut at a line, with a last line
  `[cut: N of M bytes shown; pass {max: M} (at most 100000) or ask a narrower question]`. The old tool kept head and tail and saved the whole
  text to a file; a sandboxed run cannot write outside its folder, so this one keeps the head and says how to get more.
- Differences to the old tool: `owner/name` without the slash is taken as an id; a `max` outside 500 to 100,000 is an error instead of being clamped;
  `resolve` is a call of its own; the error for an unknown id says to pass the name.
- Real run, 2026-12-24: `docs("ms", "convert a duration string to milliseconds")` took 1.8 s for two GETs and returned 6,476 bytes (first line
  `lib=/vercel/ms (ms, 154 snippets); others: /websites/deepwiki_vercel_ms (306)`); through the built `codemode` binary and the real sandbox the same call plus
  `resolve("tokio")` and an unknown id took 3.9 s wall for four GETs.

### models: what it is and what was checked (2026-12-24)

- What it is: the LLM half of the Python `openapi` server (`ask`, `council`, `best`, `list_models`, `budget`, `stats`, `research`) as TypeScript on
  the free providers. `models/providers.json` is the table and the failover order: `groq`, `gemini`, `openrouter`, `sambanova`, `cerebras`, `nvidia`.
  Each row has `name`, `base`, `env`, `free` (`tier` = a free plan with rate limits, `trial` = credits that run out), `api: "chat"` (OpenAI
  chat-completions shape), `prefer` (name hints that rank a model up) and a `note`. It is plain data: a row added there and in `omniapi/providers.json` is a new provider.
- Not in the table: `mistral` (its docs say the free mode has a limit of 0 for the main chat models), providers with a native-only API (`anthropic`,
  `cloudflare`), the keyless providers (`pollinations`, `ovh`, `kilo`, `llm7`; no stable terms seen), and the paid ones.
- Docs read on 2026-12-24 (through `adapters.context7`, no provider was called): Groq `GET /models`, `x-ratelimit-*` and `retry-after` headers; Cerebras USD 5 trial credits and a 429 that names the
  limit; Gemini OpenAI-compatible endpoint (ids may come as `models/<id>`, the prefix is stripped; its free tier may train on the content); OpenRouter free models end in `:free`, 20 requests a minute and 50 a day
  below 10 credits, key info at `GET /api/v1/key` (the old Python code used `/auth/key`, so `budget` tries `/key` and falls back); NVIDIA hosted `integrate.api.nvidia.com/v1`, HTTP 402 when the credits are used up; SambaNova free
  tier 20 requests a day per model.
- One anonymous real read: `GET https://openrouter.ai/api/v1/models` (no key) answered 200 with 489 models, of which 14 end in `:free` and 15 have a zero price; each row has `id` and `pricing` as strings, which is the shape the filter reads.
  No other provider was called, no key was used: the rest is tested on a fake server only.
- Failover: a missing key, a resting provider (after a 429 for `Retry-After` seconds, 60 s when absent, 1 h when the message says per day, at most 600 s for the header; 30 s after a connection error, timeout or 5xx; 1 h after 401, 402 or 403) or a self-set daily cap
  skips the provider and says why in `skipped`; a failed call goes to `tried`. A 400, 404 or an empty answer tries the next model of the same provider (2 by default). Models come from `GET /models`, cached for an hour,
  without embedding, speech, image, guard and reranker models, ranked by a name heuristic (`score`: family, size, task words, a flat 0.5 for the row's `prefer` hints); it is a rule of thumb, not a benchmark.
- Per call: `timeout_s` (default 60, 1 to 120) is enforced in the script and on the host. The answer is cut at `max` bytes (default 12,000) with the same `[cut: N of M bytes shown; ...]` last line as `context7`.
  `finish_reason: "length"` sets `truncated` and a `note`; the old Python router continued such answers, this one does not.
- Privacy: the question and the `system` text go to the provider; text that looks like a secret, a local path or an e-mail address is refused before anything is sent (`privacy.ts`), in `ask`, `council` and `research`. `research` checks the question only, not the search snippets.
- State: calls, tokens, errors, 429s, rest times, the last `x-ratelimit-*` headers, the daily caps and the model lists are kept in `.mxp-models.json` in the run's working directory, because a sandboxed run can write only there
  (no other adapter keeps state). It holds no key and no question text (a test checks both). If the file cannot be written the counts stay in memory and `stats().state` says `memory`. `configure({state: null})` keeps everything in memory. The state directory under `~/.local/state` would need a new host operation.
- `council` asks 1 to 8 members (`"provider"` or `"provider/model"`; default the first 3 ready keyed providers) in parallel, each only its own provider, and returns `## provider/model` blocks; a failing member is a `(failed)` block, not an error.
- `budget` shows per provider: ready or resting and why, today's calls and tokens, totals, the last rate-limit headers, the cap you set (`budget({limit: {groq: 100}})`), and for OpenRouter the credit (`/key`, then `/auth/key`).
- Not covered: `image`, `video`, `speak`, `transcribe` (they stay in `omni.media`; their APIs are not all chat-shaped and several are paid), `status` (`stats` and `budget` cover it), Hugging Face, GitHub Models and Cohere (not read yet), and the Python `research` mode for providers that may train on the input.

### forge: a connector that calls a gateway server (2026-12-24)

- What it is: `gitforge` (crates/adapters/gitlab, the gateway server `gitforge`, still `forge` on a gateway that was not updated) stays its own adapter
  with its own binary, widget and MCP tools. `adapters.forge` is its scriptable face inside a run, listed in `adapters.list()` with `kind: "dev"` and
  an on/off switch like deepwiki or coderabbit. It is the first adapter that makes no HTTP call: it sends `{op: "call", tool: "gitforge.repo", args}` through
  the same bridge that `tools.server.tool(args)` uses (`__mx`, set before any adapter loads), so `hosts` and `keys` are empty and the host's `omni.http`
  is not involved. The server, not the sandbox, runs `git` and talks to github.com and gitlab.com, with the credentials it already has.
- Why an adapter and not only `tools.forge.*`: `tools.forge.repo({action: "status", path})` and `mx forge.repo '{"action":"status","path":"/abs/repo"}'` already work (typed by `check: true`
  too, seen on the live gateway), but they need `path` (the server does not know the run's folder: `not a git work tree: .`), they return whatever size the server returns, and a
  connector list cannot show them. The adapter sends the run's folder, caps the text with the `[cut: ...]` footer, refuses writes in a view, and shows in the list.
- Calls (all take `path` and `max`; `path` defaults to the run's folder, `max` to 8,000 bytes): `status()`, `log({n, file, ref})`, `diff({ref, file})`,
  `show({ref, file})`, `blame({file, action, lines, ref})`, `find({q, action, ref, file})`, `remote({action, repo, id, q, ref, state, n, page})`, `gate()`,
  `view(tool, args)` for any action of `repo`, `blame`, `find`, `forge`, and `change({action, ..., confirm})`.
- Writes: only `change` writes. Without `confirm: true` (exactly `true`: `"true"`, `1` and `"yes"` do not count) it asks gitforge for its own dry run and returns
  `{dry_run: true, plan: {action, provider, text}, note}`; `confirm` is not sent to the server at all. With `confirm: true` it is passed on and the answer is `{text}`.
  `gate()` is `change` with `action: "push"` and never a confirm: it shows the publish check and what a push would send. `view("change", ...)` and `view("grab", ...)`
  are refused (`grab` writes files into a folder; call `tools.<server>.grab` for it).
- Server name: the adapter tries `gitforge`, then `forge` when the gateway answers `no server "gitforge"`, and remembers the one that answered for the rest of the run
  (`configure({server: "forge"})` pins it). A missing server says `no gateway server gitforge or forge`.
- Limits, said plainly: the switch removes `adapters.forge` from the next run; it does not close `tools.forge`, which any run can still call through the bridge
  (the bridge has no allowlist of servers, only `codemode.run` and `codemode.tool` are denied). The adapter does not confine `path` to the run's folder: a script may
  name another repository, as it already could with `tools.forge`. `confirm` protects against a model's mistake, not against a hostile script.
- Checked on 2026-12-24: 9 Deno tests against a fake gateway (`globalThis.__mx`), 1 cargo test (files written, the list row), 2 e2e checks through the built binary,
  the bridge and a fake gateway REST server that only knows the old name `forge` (the `gitforge` lookup fails, the fallback answers, the token header is sent, `confirm`
  reaches the server only when the script said `true`, the list row is 569 bytes and the list of 27 adapters 14,651 bytes). A real read: the adapter code against the built
  `gitforge` binary over stdio on a throwaway repository (2 commits, one local bare remote, no network): status, log, diff, blame, find, the push dry run and the commit plan.
  Not checked: the live gateway with the new build (the running `forge` server is older), `confirm: true` on a real repository, `remote` against GitHub or GitLab.

Scripts that use it (real answers from the throwaway repository above):

```ts
// morning: where am I, what is new, may it go out
console.log(await adapters.forge.status());
console.log(await adapters.forge.log({ n: 3 }));
console.log(await adapters.forge.gate());
```
```
main, no upstream
changed 1: M calc.rs
untracked 1: notes.txt
30d8953 2026-12-24 Demo User  feat: add sub
ba38274 2026-12-24 Demo User  feat: add calc
DRY RUN, nothing was changed.
push main to origin (../origin.git), 2 commits, branch is new on the remote
  30d8953 feat: add sub
  ba38274 feat: add calc
publish-check not run (publish-check was not found on PATH); the remote is a folder on this machine
never forced; credentials are the ones git already has
To do it, call again with confirm=true.
```
```ts
// when did this appear, who owns the file
console.log(await adapters.forge.find({ q: "fn sub", action: "added" }));
console.log(await adapters.forge.blame({ file: "calc.rs", action: "who" }));
```
```
1 commits
30d8953 2026-12-24 Demo User  feat: add sub
2 commits, 1 authors
Demo User  2 (100%)  last 2026-12-24
```
```ts
// a write: the plan first, then the same call with confirm
const p = await adapters.forge.change({ action: "commit", msg: "feat: add mul", files: ["calc.rs"] });
console.log(p.dry_run, p.plan.text);
if (!p.plan.text.includes("BLOCKED")) await adapters.forge.change({ action: "commit", msg: "feat: add mul", files: ["calc.rs"], confirm: true });
```
```
true DRY RUN, nothing was changed.
commit on main as Demo User <demo@example.com>: feat: add mul
stage 1: calc.rs
hooks do not run
To do it, call again with confirm=true.
```
The `confirm: true` call of the last script was not run on the throwaway repository. In bash the same read is `mx forge.repo "{\"action\":\"log\",\"n\":3,\"path\":\"$PWD\"}"`
(the server needs an absolute `path`; `.` fails with `not a git work tree`; the adapter fills it in).

Web search backends and what they cost:

| Backend | Cost | State |
|---|---|---|
| `ddg` | free, no key | Scraping of the HTML endpoint `html.duckduckgo.com/html/` (its robots.txt allows `/`; there is no official API). It can rate-limit or change its page at any time; the parser reads three known shapes and is tested on a fixture. First real query (2026-12-24, plain `curl` from the host): DuckDuckGo answered with its bot-check page, so `ddg` reported "rate limit" and the failover moved on. In practice it needs a browser-like client; do not rely on it alone. |
| `searxng` | free, self-hosted | Your own SearXNG instance; set `SEARXNG_URL` (host side) and enable `json` in its `search.formats`. Off while the variable is unset. |
| `brave` | key; USD 5 per 1,000 requests with a USD 5 credit each month (about 1,000 free requests a month), per the official pricing page checked 2026-12-24 | Brave Search API, key `BRAVE_API_KEY` (environment or `~/.secrets`). Off while no key exists. |

Results are scrubbed of tracking parameters (`utm_*`, `fbclid`, `gclid` and others), the query is capped at 400
characters and 50 words (Brave's own limit is 600 and 75), and the answer ends with a `next:` line that points at
`mediactx.read` for the first url.

## Files

| File | What it is, how used |
|---|---|
| `core.ts` | Shared transport: `Transport` (bridge ops `omni.http`, `omni.providers`, `omni.adapters`), `OmniError`, `plan()` for dry-runs; every adapter imports it. |
| `web.ts` | Helpers of the web backends (query checks, tracking-parameter scrubbing, text decoding); written only when a search adapter is in the run. |
| `privacy.ts` | `leaks(text)`: names the kind of secret, local path or e-mail address a text looks like; written only when an adapter that sends free text out (`deepwiki`, `context7`, `models`) or one that shares `svc.ts` is in the run. |
| `svc.ts` | Shared by `slack`, `gcal`, `gdrive`, `gdocs`, `gsheets`, `mscal`, `onedrive`, `forge` (only its cap and error helpers): error mapping, answer cap, tab tables, key hints; written (with `privacy.ts`) only when one of them is in the run. |
| `list.ts` | `adapters.list()`: id, about, hosts, key names, `keyed`, `enabled`, writes, licence line of every adapter. `enabled` is the dashboard switch (`adapters action=set`); an adapter that is switched off reads as `keyed: false`. |
| `mod.ts` | `export * as <id>` per adapter; the host filters its lines per run, so it is also the list that `src/adapters.rs` must match (a cargo test compares them). |
| `<id>/adapter.ts` | The adapter code. |
| `<id>/adapter.json` | The manifest (fields above). |
| `<id>/adapter.test.ts` | Its tests, against the fake server only. |
| `models/providers.json` | The provider table of `models` (6 rows, failover order); embedded in the binary and written only for a run that names `models`. |
| `ddg/fixture.html`, `ddg/anomaly.html` | Saved answer shape and bot-check page for the `ddg` parser tests. |
| `license/spdx.json` | 740 licences and 86 exceptions from the SPDX list (CC0-1.0), 53,466 bytes; made by `license/build-data.ts`. |
| `license/build-data.ts` | Rebuilds `spdx.json` from the SPDX `licenses.json` (offline, read only unless pointed at a file). |
| `license/cases.json` | 37 questions with the expected answers of the Python `license` tool of mediactx (the Python original is in `license/py`, the comparison test still runs it). |
| `license/compare.json` | The Python answers to those 37 questions, 11,355 bytes; the test also runs the Python tool live when `python3` exists. |
| `test/fake.ts` | Fake HTTP server on 127.0.0.1, one handler per adapter, every request logged. |
| `test/direct.ts` | Test transport with the same rules as `src/omni.rs` (hosts, guard, auth, scrub) pointed at the fake. |
| `test/t.ts` | `eq`, `ok`, `throws`, `KEY()` (builds fake keys at run time). |
| `test/conform.ts` | Checks every write operation is a plan without `confirm` and reaches nothing. |
| `test/manifest.test.ts` | Checks over all manifests and over `adapters.list()`. |

## Test

```
$ cd crates/adapters/MAIN/codemode
$ deno test --no-lock --allow-net=127.0.0.1 --allow-read --allow-write --allow-run=python3 adapters/ omniapi/
ok | 150 passed | 0 failed | 1 ignored
$ CARGO_TARGET_DIR=target-omni cargo test --offline -p codemode
test result: ok. 39 passed; 0 failed
$ deno run --no-lock --allow-all omniapi/test/e2e.ts target-omni/release/codemode
18/18 e2e checks passed
```

## Add an adapter

1. Make `adapters/<id>/` with `adapter.json`, `adapter.ts`, `adapter.test.ts`; write the test first and see it fail.
2. Add `export * as <id> from "./<id>/adapter.ts";` to `mod.ts` and one `ad!("<id>")` entry (`ad!("<id>", "data.json")` for a data file) to `RAW` in `src/adapters.rs`; hard-coded counts: `count:` and `"n":` in `omniapi/test/e2e.ts`.
3. `cargo test -p codemode` fails with a clear line if the folder, the registry, `mod.ts` or the manifest disagree.

## Limits

- Field names of Gmail, Outlook, Notion, Hetzner, DigitalOcean, Vultr, Linode, CodeRabbit and jev come from their
  documentation and the Python code and are tested against the fake only, never against a live account.
- `context7`: tested on a fake server plus real calls (`docs` for `ms`, `resolve` for `tokio` and `react`, an unknown id; 2026-12-24). Calls with a key and a 429 answer were not made against the real service; the key path is tested on the fake only.
- `deepwiki`: tested on a fake MCP server plus one real `ask` (denoland/deno, 2026-12-24). The real `structure` and `contents`
  were not called, so the section split behind `contents(repo, topic)` (headings of the highest level) is checked against a
  guessed page format only.
- `models`: tested on fake servers (23 Deno tests, one end-to-end check through the real sandbox, host and curl) and one anonymous read of the OpenRouter model list. No key was available, so no real `chat/completions` call, 429, `Retry-After` or `x-ratelimit-*` header was seen; those shapes come from the providers' docs. The free limits above are the docs of 2026-12-24 and change.
- `slack`, `gcal`, `gdrive`, `gdocs`, `gsheets`, `mscal`, `onedrive`: field names and limits come from the services' docs (read through Context7, 2026-12-24); tested against fake servers only, no account, token or real call. Things to know:
  - Slack `search` uses `search.messages`, which needs a user token (xoxp); Slack points new apps to `assistant.search.context`. `history` is limited to 1 request a minute and 15 messages for apps that are not in the Marketplace and were created after 2025-05-29; Slack answers 200 with `ok: false`, the adapter turns that into one line.
  - Google: the refresh token must have been consented for the scope of each adapter (Calendar, Drive, Docs, Sheets); a 403 names the scope. Token refresh happens on the host, as for `gmail`.
  - Microsoft: the same for `Calendars.ReadWrite` and `Files.ReadWrite`.
  - `onedrive` cannot read file content: Graph answers `/content` with a redirect to another host and the host does not follow redirects. `upload` takes text up to 200,000 characters (Graph's simple upload limit is 4 MB); the `conflictBehavior` values are from the docs and checked against the fake only.
  - `gdrive` `read` exports Docs and Slides as text and Sheets as CSV (Drive caps an export at 10 MB); files over 4 MiB are refused.
- `hosting` creates and removes only on Hetzner and DigitalOcean; Vultr and Linode are read only.
- `coderabbit` is stricter than the old tool: only `GET /v1/...`.
