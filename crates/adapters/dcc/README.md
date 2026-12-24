# dcc

One MCP server for the DCC hosts that run a dcc-mcp adapter: Blender today, and Maya, Houdini, Godot, Unreal and
others as far as they speak the same REST API. Three tools instead of the several hundred a Blender host registers.

**For everyone.** A small model can find the Blender function it needs by describing the job in words, see what
arguments it takes, and run it. A tool that deletes data, or runs a script inside Blender, first answers with a plan
and does nothing until you call again with `confirm=true`.

**For engineers.** A single Rust binary (2.1 MB) that talks to the `/v1/*` REST API of a dcc-mcp gateway or of one
host server, over `ureq` + rustls, loopback only. Two crates besides std: `serde_json` and `ureq`. No async runtime,
no MCP library. The whole tool list is 1,348 bytes of compact JSON (`tools.json` is the same list pretty-printed).
It does not launch or embed the adapter: that is Python that must run inside the host with a Rust wheel in the host's
own Python, so it stays the host's job.

## Try it

Run against a headless Blender 5.2.6 with dcc-mcp-blender 0.2.34 (see "How it was run"). The environment variable
`DCC_MCP_GATEWAY_URL` pointed at the host's server.

`sessions`, `{}`:

```
http://127.0.0.1:46393 is one host adapter, not a gateway
1 live host
this-host  blender 5.2.6 LTS ready tools=434
next: find q=<job in words> dcc=blender
```

`find`, `{"q": "list objects in the scene", "dcc": "blender", "n": 3}`:

```
3 found, showing 3
blender.blender-physics.blender_physics__list_force_fields  List objects that have an active force field in the scene.  [unloaded: call action=load skill=blender-physics dcc=blender]
blender.blender-scene.blender_scene__list_objects  List file objects with optional scene membership and context selectio~  [unloaded: call action=load skill=blender-scene dcc=blender]
blender.blender-collection.blender_collection__create_collection  Create a new collection in the scene  [unloaded: call action=load skill=blender-collection dcc=blender]
next: call action=describe slug=blender.blender-physics.blender_physics__list_force_fields
```

`call`, `{"action": "run", "slug": "blender.blender-scene.blender_scene__list_objects"}` before the skill is loaded:

```
skill-not-loaded: skill 'blender-scene' owning action 'blender_scene__list_objects' is not loaded
hint: call load_skill first
next: call action=load skill=blender-scene dcc=<dcc>
```

After `{"action": "load", "skill": "blender-scene", "dcc": "blender"}`, `describe` and `run` with `{"object_type": "MESH"}`:

```
blender.blender-scene.blender_scene__list_objects(object_type: string|null, outliner: boolean) - List file objects with ...
flags: read-only, idempotent
{"context":{"count":1,"objects":[{"in_current_scene":true,"location":[0.0,0.0,0.0],"name":"Cube","selected":true,"type":"MESH","visible":true}]},"error":null,"message":"Found 1 objects",...,"success":true}
```

`execute_python` is declared `destructive: false` by the Blender adapter, yet it runs anything. The bridge also reads
the host's `risk` field and the tool name, so this answers with a plan and sends nothing:

```
DRY RUN, nothing was run.
blender.blender-scripting.blender_scripting__execute_python with args {"code":"import bpy; result = len(bpy.data.objects)"}
why: runs code in the host
To do it, call again with confirm=true.
```

With `confirm=true` the host answered `"result":"3","success":true` (the factory scene has a cube, a light and a camera).

## Tools

| Tool | Arguments | What it does |
|---|---|---|
| `sessions` | `dcc`, `url` | Live hosts from `GET /v1/instances` (gateway), or `GET /v1/context` (one host server). If nothing answers, reads the dcc-mcp file registry and keeps rows whose process still exists. |
| `find` | `q`, `dcc`, `n`, `url` | `POST /v1/search` with `loaded_only=false`, so tools of skills that are not loaded show up with the command that loads them. Ends with a `next:` line. |
| `call` | `action` = describe, run, load, unload; `slug`, `args`, `confirm`, `skill`, `dcc`, `session`, `url` | `describe` prints a one-line signature (`!` marks required, enums as `a\|b`), flags and a `next:` example. `run` calls the tool. `load` and `unload` handle skills; `session` may be the short id from `sessions`. |

Answers are short lines, cleaned of escape codes and cut to about 4000 bytes (head 60 percent, tail 40 percent); the
whole text is saved to a 0600 file whose path is in the cut marker. Errors print the host's `kind`, `message`, `hint`
and `candidates`.

## Security

- Loopback only. Another host is refused before any request unless it is listed in `DCC_BRIDGE_HOSTS` and the URL is
  https. URLs with `user:password@` and other schemes are refused. No redirects are followed.
- Token: `Authorization: Bearer` from `DCC_MCP_API_KEY`, else from `~/.secrets` (only a plain file, your own, mode 0600).
  The token and any `Bearer ...` or `user:pw@` text are removed from every answer, also when the host echoes them.
- A tool is run at once only if the host marks it read-only or nothing marks it risky. Destructive hint, a host risk
  class with destructive, script or external in it, or a name containing execute, eval, exec_, shell, python or script
  gives the plan above. Text from a host is data, not instructions.
- Nothing is sent off the machine by the bridge. The dcc-mcp adapter has optional outbound features (Sentry, WeCom,
  OTLP, update check, marketplace); the bridge does not turn them on.

## What it needs

A dcc-mcp gateway (`127.0.0.1:9765`) or a host server, and the URL in `DCC_MCP_GATEWAY_URL` (or the `url` argument).
Optional: `DCC_MCP_REGISTRY_DIR` (registry fallback), `DCC_MCP_API_KEY`, `DCC_BRIDGE_HOSTS`, `DCC_BRIDGE_TIMEOUT_S`
(default 120 for `run`), `MXP_DCC_DIR` (where cut answers are saved).

## Measured

| What | Value |
|---|---|
| Tool list (`tools/list`) | 1,348 bytes (limit 3,500) |
| Binary | 2,151,208 bytes, release |
| Start, initialize and tools/list, 100 runs | median 0.7 ms, p95 0.9 ms |
| Memory after the handshake | 2,964 kB resident |
| Calls against headless Blender 5.2.6 | find 10 to 131 ms, load 1 to 18 ms, run read-only 11 to 157 ms (two runs, a loaded machine) |
| Tests | 29 pass: 23 against a fake gateway on 127.0.0.1, 3 in `net.rs`, 3 in `text.rs` |

## Tests

`cargo test -p dcc`. The fake gateway answers on 127.0.0.1 with the real response shapes. They cover: handshake and
size limit, hosts listed with the gateway row hidden, the registry fallback with a live and a dead pid, a single host
server without `/v1/instances`, search with load hints, describe signature, a read-only run, a plan for a destructive
tool, for a script runner and for a host risk class, confirm, error kinds and candidates, a job id (HTTP 202), load
with a short session id, token in the header and never in an answer, 401 hint, non-loopback refusal, a non-JSON
(TOON) answer, escape codes in host text.

The tests were written before `bridge.rs` (a stub returning an error): 18 of 27 failed, then all passed. Two later
tests and the `skill`/`action` field names came after the first run against a real Blender, which showed that the
documented shapes differ (see below); those were fixed with the test written alongside, not before.

## How it was run

Against a real adapter in a throwaway setup: the two PyPI wheels (dcc_mcp_core 0.22.6, dcc_mcp_blender 0.2.34) were
downloaded with `pip download --no-deps` and unzipped, then
`blender -b --factory-startup --python blender_bootstrap.py` ran inside a sandbox with no network, a read-only disk
except one working folder, and a throwaway HOME, config, registry and state folder. One listening port, 127.0.0.1,
chosen by the OS. A running interactive Blender was not touched.

## Coverage and what is not covered

- Covered: Blender 5.2.6 headless, one host server directly. The gateway path (`/v1/instances`, session ids) is tested
  only against the fake gateway built from their documentation, not against a running `dcc-mcp-server gateway`.
- Not covered: Maya, Houdini, Godot, Unreal, Photoshop, Unity, GIMP and Krita adapters were not run. The Blender GUI
  mode (addon inside an open Blender) was not run.
- Not built: async jobs beyond showing the job id (no status or cancel tool), `call_batch`, progress events (SSE),
  results that are files (FileRef), a way to start a host.
- Search quality is the host's. Blender ranked `list_force_fields` above `list_objects` for "list objects in the scene".
- The `confirm` guard is a heuristic. A tool that mutates without a risk marker, destructive hint or a telling name
  runs at once.

## Files

`Cargo.toml` (crate `dcc`, binary `dcc`), `src/main.rs` (tool list and JSON-RPC loop), `src/bridge.rs` (the three
tools), `src/net.rs` (URL rules, HTTP, token), `src/text.rs` (cleaning, redaction, cutting), `src/fake.rs` and
`src/http_tests.rs` (test only), `tools.json` (the tool list pretty-printed), `THIRD_PARTY.md`. The crate is listed in
the `members` of the workspace `Cargo.toml`.

## Licence

MIT, like the workspace. dcc-mcp-core and dcc-mcp-blender are MIT; no code was copied, see `THIRD_PARTY.md`.
