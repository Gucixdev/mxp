# clients

Call MXP tools from a script without an MCP library and without FFI. Both clients speak the gateway's local REST
API (`/v1/call`, `/v1/search`, `/v1/describe`, `/v1/catalog`, `/v1/status`) over 127.0.0.1 and use only what the
language ships: `urllib` in Python, `fetch` in TypeScript. Nothing to install.

| file | what |
|---|---|
| `python/mxp.py` | Python 3 client (tested on 3.14), also a small command line (`python3 mxp.py call graphify.find '{"q":"x"}'`) |
| `python/test_mxp.py` | 46 tests (45 run offline against a fake REST server, 1 live smoke test) |
| `ts/mxp.ts` | TypeScript client for Deno; Node 22.18+ runs it as is |
| `ts/mxp_test.ts` | 26 Deno tests (25 offline, 1 live smoke test) |

## Use

```python
import mxp                                    # run from clients/python, or put that folder on PYTHONPATH
mxp.call("graphify.find", {"q": "x"})         # structured content of the tool, else its text
mxp.search("code graph find", limit=3)        # {"total_tools", "hits": [{"tool","about","state"}], "notes"}
mxp.describe("graphify.find"); mxp.catalog(); mxp.status()
mxp.call("graphify.find", {"q": "x"}, name="my-script", timeout=30)   # audit shows "via my-script"
```

```ts
import * as mxp from "./mxp.ts";              // deno run -A
await mxp.call("graphify.find", { q: "x" });
await mxp.search("code graph find", { limit: 3 });
```

Real run against the daemon on this machine (Python, then Deno):

```
$ python3 -c 'import mxp; r=mxp.search("code graph find", limit=3); print(r["total_tools"], [h["tool"] for h in r["hits"]])'
83 ['graphify.projects', 'graphify.history', 'external.terse']
$ deno eval 'import * as mxp from "./mxp.ts"; const r = await mxp.search("code graph find", {limit: 3}); console.log(r.total_tools, r.hits.map(h => h.tool))'
83 [ "graphify.projects", "graphify.history", "external.terse" ]
```

Measured on that machine, Python: `status` 2.5 ms for the first call, 50 `status` calls in 44 ms (0.9 ms each,
a new connection each time); `deno run -A mxp.ts status` takes 51 ms wall including Deno's start.

## Where it connects

First match wins: `MXP_REST_URL` + `MXP_REST_TOKEN`; `MXP_REST` + `MXP_TOKEN` (what a trusted child of the gateway
gets); `rest.json` in `$MXP_STATE`, else `~/.local/state/mxp` (port and token, mode 0600, written by the daemon).
`rest.json` is read on every call, so a restarted daemon is found. Deno needs `--allow-read`, `--allow-env` and
`--allow-net=127.0.0.1`.

## What the clients guarantee

- Loopback only: a URL that is not 127.0.0.1, localhost or ::1 is refused, so the token cannot be sent elsewhere.
- Redirects are not followed. Python ignores proxy variables. Deno's `fetch` would send even loopback requests
  through `HTTP_PROXY`, so `mxp.ts` refuses to run until `NO_PROXY` lists `127.0.0.1` (found by running the tests
  with a proxy set; `NO_PROXY=*` and `localhost` are not honoured by Deno for this).
- The token travels only in the `x-mxp-token` header, never in the URL, and never appears in an error message
  (a server text that echoes it is rewritten to `<token>`).
- `name=` (or `MXP_NAME`) is sent as `token.name`, the way the gateway's trusted children do. The audit then
  shows `via name`. 1 to 40 characters of `A-Z a-z 0-9 _ -`. The gateway refuses a name that calls the tool of the
  server with the same name, and it applies its loop and depth rules (at most 4 levels) to named callers.
- Size caps: a request over 2 MiB (the gateway's body limit) is refused before it is sent; an answer over 32 MiB
  (`max_bytes` / `maxBytes`) is refused; an error text is cut to 2000 characters.
- Errors are `MxpError` with the server's text and `.status` (401 no or wrong token, 404 unknown tool in
  `describe`, 502 a failed call, unknown server or a refused chain). A tool that reports `isError` raises with its
  text.

## Tests

```
cd clients/python && python3 -m unittest             # 45 tests, 0.9 s, fake server, no daemon
cd clients/ts && deno test -A                        # 25 tests, 1 s
MXP_LIVE=1 python3 -m unittest                       # adds the live test: status and search, read-only
MXP_LIVE=1 deno test -A
```

The fake servers copy the contract in `crates/mxp-core/src/rest.rs` (Host and Origin guards, token or
`token.name`, JSON `{"error"}` bodies, 2 MiB body limit). They do not run the real gateway, so a change in
`rest.rs` is only caught by the live test. The test tokens are built at run time.

## Not done

- Not verified: a tool call through the real gateway (`call` was only tested against the fake server; the live
  tests make no `call`), Node (one manual call under Node 26 worked; there is no Node test run) and Node 20
  (needs the types stripped, not tried), Windows and macOS.
- `unix socket instead of TCP` (no token on the wire at all) and stubs generated from `/v1/catalog` are open.
- A bash client outside codemode (`mx` exists only inside the codemode sandbox), and the Rust `mxp-client` crate
  that would replace the bridge copy in codemode, are not written.
