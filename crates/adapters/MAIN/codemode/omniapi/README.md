# omniapi

TypeScript library inside codemode for the model-provider part of the Python MCP server `openapi`: 180 LLM providers
with failover, image, speech, transcription and 20 REST services. The services (Gmail, Outlook, Obsidian, Notion,
CodeRabbit, hosting, jev, licence, web search) moved to [../adapters](../adapters/README.md) as `adapters.*`; the
router and the model-based parts stay here for now and move over later. A script that mentions `omni` gets it as a global:

```ts
const a = await omni.llm.ask({ prompt: "ping" });          // first keyed provider that answers
console.log(a.text, a.provider, a.tried);
await adapters.gmail.send({ to: "x@example.com", subject: "s", body: "b" });  // dry-run plan (an adapter)
```

Keys are not in the sandbox. A call goes over the bridge socket to the host (`src/omni.rs`), which reads the key
from the environment, `~/.secrets` or `~/.config/openapi/keys.env` (a file that others can read is refused), adds it
to the request, calls `curl` with the request on stdin and scrubs the key from the answer. `api` calls that change
something are plans until `confirm: true`. The plan, the reasons and the limits are in
[docs/OMNIAPI.md](../../../../docs/OMNIAPI.md).

## Files

| File | What it is |
|---|---|
| `mod.ts` | What `omni` is: `llm`, `media`, `api`, `services`, `providers`, `OmniError`. |
| `core.ts` | One line: re-exports `../adapters/core.ts` (types, the one `Transport`, `OmniError`, the dry-run `plan()`), shared with the adapters. |
| `llm.ts` | `ask` (failover, model ranking, continuation on `length`), `council`, `models`, `list`. |
| `media.ts` | `image`, `speak`, `transcribe`; files go to `./omniapi-out`, the answer is the path. |
| `api.ts` | `api({service, path, method, ...})` for any `rest:*` row of the table (20 services), and `services()`. |
| `providers.json` | The table, 202 rows (180 llm, 2 media, 20 rest): base URL, auth kind, name of the key variable, models, free or paid. Embedded in the binary. |
| `tools/omni_ask.ts` | Own tool: `llm.ask` with `net: []`. Save it with `tool action=save`. |
| `tools/omni_mail_search.ts` | Own tool: read-only mail search; uses `adapters.gmail` / `adapters.outlook`, `net: []`. |
| `test/fake.ts`, `test/direct.ts`, `test/t.ts` | One-line re-exports of `../../adapters/test/*.ts` (fake server, test transport, `KEY()`), so both libraries share them. |
| `test/*.test.ts` | 15 tests, one family per file (`llm`, `media`, `api`). The mail, notes and hosting tests moved with their adapters. |
| `test/e2e.ts` | Runs the built `codemode` binary over MCP stdio in the real sandbox against the fake: omniapi and adapters. 15 checks. |

## Test

```
$ cd crates/adapters/MAIN/codemode/omniapi
$ deno test --no-lock --allow-net=127.0.0.1 --allow-read --allow-write omniapi/ adapters/
ok | 82 passed | 0 failed

$ CARGO_TARGET_DIR=target-omni cargo build --release --offline -p codemode
$ deno run --no-lock --allow-all omniapi/test/e2e.ts target-omni/release/codemode
ok    ask goes sandbox -> bridge -> host -> curl -> fake, with the key added on the host
ok    the script cannot read a key: no env, ~/.secrets is masked, the key file is not readable
ok    the host refuses a write without confirm even when the library is bypassed
ok    omni_ask is saved after a passing test run, then runs with net [] and no key
cold start of one omniapi call through codemode.run: min 38 ms, median 39 ms, max 46 ms (7 runs)
16/16 e2e checks passed
```

Nothing here talks to a real service: `OMNIAPI_FAKE=http://127.0.0.1:PORT` (host side, the sandbox cannot set it) turns
every base URL into `PORT/<provider>` (or `PORT/<adapter>`). `cargo test -p codemode` runs 11 tests for `omni.rs`
against a tokio fake.

## Limits

- `confirm` guards against a model's mistake, not against a hostile script: the script can pass `confirm: true`
  itself. The key still never reaches it.
- Field names of the REST services come from their documentation and from the Python code. They are tested against
  the fake, not against the live services.
- Not moved: `research`, `budget`/`stats`/`status` (a run is a fresh process), `video` (mediactx),
  `blender`/`gimp`/`krita`/`godot` (the dcc adapter).
- Left here on purpose: `llm.ts` (router and failover over 180 model providers: it is the model layer, to be rewritten
  with the rest of the router), `media.ts` (image, speech and transcription call model providers through the same
  router), `api.ts` and the 20 remaining `rest:*` rows (a generic caller, no single service to give an adapter folder;
  a row becomes an adapter when someone uses it). Gmail, Outlook, Obsidian, Notion, CodeRabbit, hosting and jev are no
  longer in `omni`; `omni.mail`, `omni.notes`, `omni.hosting` do not exist.
