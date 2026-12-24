# omniapi

TypeScript library inside codemode for the integrations that the Python MCP server `openapi` had: 180 LLM providers
with failover, Gmail, Outlook, Obsidian, Notion, image, speech, transcription, VPS hosting and 22 REST services.
A script that mentions `omni` gets it as a global:

```ts
const a = await omni.llm.ask({ prompt: "ping" });          // first keyed provider that answers
console.log(a.text, a.provider, a.tried);
await omni.mail.gmail.send({ to: "x@example.com", subject: "s", body: "b" });  // dry-run plan
await omni.mail.gmail.send({ to: "x@example.com", subject: "s", body: "b", confirm: true });  // sent
```

Keys are not in the sandbox. A call goes over the bridge socket to the host (`src/omni.rs`), which reads the key
from the environment, `~/.secrets` or `~/.config/openapi/keys.env` (a file that others can read is refused), adds it
to the request, calls `curl` with the request on stdin and scrubs the key from the answer. Mail, notes, hosting and
`api` calls that change something are plans until `confirm: true`. The plan, the reasons and the limits are in
[docs/OMNIAPI.md](../../../../docs/OMNIAPI.md).

## Files

| File | What it is |
|---|---|
| `mod.ts` | What `omni` is: `llm`, `mail`, `notes`, `media`, `hosting`, `api`, `services`, `providers`, `OmniError`. |
| `core.ts` | Types, the one `Transport` (bridge op `omni.http` / `omni.providers`), `OmniError`, the dry-run `plan()`. |
| `llm.ts` | `ask` (failover, model ranking, continuation on `length`), `council`, `models`, `list`. |
| `mail.ts` | `gmail` and `outlook`: `search`, `read`, `draft`, `send`. |
| `notes.ts` | `obsidian` (a vault folder, confined to it) and `notion`: `search`, `read`, `write` / `create`. |
| `media.ts` | `image`, `speak`, `transcribe`; files go to `./omniapi-out`, the answer is the path. |
| `hosting.ts` | `servers`, `plans`, `create`, `remove` for Hetzner, DigitalOcean, Vultr, Linode. |
| `api.ts` | `api({service, path, method, ...})` for any `rest:*` row of the table, and `services()`. |
| `providers.json` | The table, 210 rows: base URL, auth kind, name of the key variable, models, free or paid. Embedded in the binary. |
| `tools/omni_ask.ts` | Own tool: `llm.ask` with `net: []`. Save it with `tool action=save`. |
| `tools/omni_mail_search.ts` | Own tool: read-only mail search (gmail or outlook), `net: []`. |
| `test/fake.ts` | Fake HTTP server on 127.0.0.1 (one handler per provider, every request logged). |
| `test/direct.ts` | Test transport with the same rules as `omni.rs` (auth, guard, scrub), pointed at the fake. |
| `test/t.ts` | `eq`, `ok`, `throws`, and `KEY()`, which builds fake keys at run time. |
| `test/*.test.ts` | 29 tests, one family per file (`llm`, `mail`, `notes`, `media`, `hosting`, `api`). |
| `test/e2e.ts` | Runs the built `codemode` binary over MCP stdio in the real sandbox against the fake. 9 checks. |

## Test

```
$ cd crates/adapters/MAIN/codemode/omniapi
$ deno test --no-lock --allow-net=127.0.0.1 --allow-read --allow-write test/
ok | 29 passed | 0 failed (406ms)

$ CARGO_TARGET_DIR=target-omni cargo build --release --offline -p codemode
$ deno run --no-lock --allow-all omniapi/test/e2e.ts target-omni/release/codemode
ok    ask goes sandbox -> bridge -> host -> curl -> fake, with the key added on the host
ok    the script cannot read a key: no env, ~/.secrets is masked, the key file is not readable
ok    the host refuses a write without confirm even when the library is bypassed
ok    omni_ask is saved after a passing test run, then runs with net [] and no key
cold start of one omniapi call through codemode.run: min 35 ms, median 37 ms, max 142 ms (7 runs)
9/9 e2e checks passed
```

Nothing here talks to a real service: `OMNIAPI_FAKE=http://127.0.0.1:PORT` (host side, the sandbox cannot set it) turns
every base URL into `PORT/<provider>`. `cargo test -p codemode` runs 7 more tests for `omni.rs` against a tokio fake.

## Limits

- `confirm` guards against a model's mistake, not against a hostile script: the script can pass `confirm: true`
  itself. The key still never reaches it.
- Gmail, Outlook, Notion and hosting field names come from their documentation and from the Python code. They are
  tested against the fake, not against the live services.
- Not moved: `research`, `budget`/`stats`/`status` (a run is a fresh process), `jev`, `video` (mediactx),
  `blender`/`gimp`/`krita`/`godot` (the dcc adapter).
