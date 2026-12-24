# adapters

Services as codemode adapters: one folder per service, each with its code, a manifest and its own tests. A script that
names an adapter gets it as a global: `await adapters.gmail.search({q: "from:x"})`. `adapters.list()` returns every
adapter with its hosts, key names, the operations that write and a licence line. The model providers (the router,
failover, image and speech) stay in [../omniapi](../omniapi/README.md) as `omni.*`.

```ts
const hits = await adapters.websearch.search({ query: "tokio tutorial", n: 5 });  // [{title, url, snippet}] + next line
await adapters.hetzner.create({ name: "n", plan: "cx22", region: "fsn1", image: "debian-12" });  // dry-run plan
await adapters.hetzner.create({ ..., confirm: true });                                           // created
console.log(await adapters.license.ask("GPL-3.0-only, Apache-2.0 -> MIT"));
```

## How it works

- Loaded lazily. `src/adapters.rs` embeds every folder in the binary and writes into the run only the adapters whose id
  appears in the code, plus what they `uses` and the shared files they list. A script that names `gmail` gets
  `core.ts`, `list.ts`, `mod.ts` and `gmail/`: nothing else (an end-to-end test checks the file list). A name computed
  at run time (`adapters[n]`) loads all of them; `check: true` also does, because the declarations import them all.
  A script that names no adapter gets no `adapters` global and no bridge.
- Keys stay on the host. The adapter code runs in the sandbox and asks the bridge (`omni.http` with `adapter: "<id>"`).
  `src/omni.rs` reads the key (environment, `~/.secrets`, `~/.config/openapi/keys.env`), adds it, calls `curl` with the
  request on stdin and scrubs the key from the answer. The manifest lists key variable NAMES only.
- The manifest is the allowlist. `hosts` lists every host the adapter may reach (the base, the OAuth token host, or
  `$VAR` for the address in an environment variable); a request to another host is refused on the host side, even
  when a script bypasses the library. `src/adapters.rs` checks the manifests on start and in a test (id equals folder,
  base and token host inside `hosts`, key names are variable names, `guard` when the adapter writes, `uses` exist, no
  id equal to a provider name).
- Writes are plans. An operation listed in `writes` returns a dry-run plan and sends nothing until `confirm: true`; the
  host refuses a write without `confirm` again. `confirm` protects against a model's mistake, not against a hostile
  script: such a script can set it itself (the key still never reaches it).

`adapter.json` fields: `id`, `about`, `kind`, `base` or `base_env`, `auth` (`t` and the variable names), `headers`,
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
| `license` | lookup by id or text, permissive or copyleft, what may be combined, compatibility with MIT, Apache-2.0, GPL; licence text | raw.githubusercontent.com (text only; all else is offline) | none | none | 10 |
| `websearch` | `search({query, n?, backend?, site?, recency?})` with failover ddg, searxng, brave; `backends()` | none itself | none | none | 5 |
| `ddg`, `searxng`, `brave` | one backend each | html.duckduckgo.com, `$SEARXNG_URL`, api.search.brave.com | none, SEARXNG_URL, BRAVE_API_KEY | none | 5, 3, 3 |

`adapters/test/manifest.test.ts` adds 6 more tests over all manifests. 58 Deno tests in the folder in total.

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
| `list.ts` | `adapters.list()`: id, about, hosts, key names, `keyed`, writes, licence line of every adapter. |
| `mod.ts` | `export * as <id>` per adapter; the host filters its lines per run, so it is also the list that `src/adapters.rs` must match (a cargo test compares them). |
| `<id>/adapter.ts` | The adapter code. |
| `<id>/adapter.json` | The manifest (fields above). |
| `<id>/adapter.test.ts` | Its tests, against the fake server only. |
| `ddg/fixture.html`, `ddg/anomaly.html` | Saved answer shape and bot-check page for the `ddg` parser tests. |
| `license/spdx.json` | 740 licences and 86 exceptions from the SPDX list (CC0-1.0), 53,466 bytes; made by `license/build-data.ts`. |
| `license/build-data.ts` | Rebuilds `spdx.json` from the SPDX `licenses.json` (offline, read only unless pointed at a file). |
| `license/cases.json` | 37 questions with the expected answers of the Python `license` tool of mediactx (it stays where it is). |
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
ok | 73 passed | 0 failed
$ CARGO_TARGET_DIR=target-omni cargo test --offline -p codemode
test result: ok. 24 passed; 0 failed
$ deno run --no-lock --allow-all omniapi/test/e2e.ts target-omni/release/codemode
15/15 e2e checks passed
```

## Add an adapter

1. Make `adapters/<id>/` with `adapter.json`, `adapter.ts`, `adapter.test.ts`; write the test first and see it fail.
2. Add `export * as <id> from "./<id>/adapter.ts";` to `mod.ts` and one `ad!("<id>")` entry to `RAW` in `src/adapters.rs`.
3. `cargo test -p codemode` fails with a clear line if the folder, the registry, `mod.ts` or the manifest disagree.

## Limits

- Field names of Gmail, Outlook, Notion, Hetzner, DigitalOcean, Vultr, Linode, CodeRabbit and jev come from their
  documentation and the Python code and are tested against the fake only, never against a live account.
- `hosting` creates and removes only on Hetzner and DigitalOcean; Vultr and Linode are read only.
- `coderabbit` is stricter than the old tool: only `GET /v1/...`.
