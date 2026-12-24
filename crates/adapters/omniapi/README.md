# omniapi (folder of the `openapi` manifest)

`openapi` is an MCP server over the free tiers of 200+ language-model providers with failover, plus the media and
local-graphics tools that go with them. It holds only AI models and providers. The code is not in this folder: it is
its own repository (Gucixdev/openapi), started by path from the MXP config:

```toml
[[server]]
name = "openapi"
command = "uv"
args = ["run", "--quiet", "--script", "/path/to/openapi/src/openapi.py"]
manifest = "/path/to/mxp/crates/adapters/omniapi/tools.json"
```

`tools.json` is the tool list of that server: 18 tools, 18,095 bytes, written with `mxp manifest openapi
crates/adapters/omniapi/tools.json`. With it the gateway can search the tools without starting the server; the server
starts on the first call. Write it again after the server's tools change. `crates/adapters/openapi` is a symlink to this
folder, so a manifest path in an existing `servers.toml` still resolves.

| Group | Tools |
|---|---|
| Language models, with failover and a daily budget | `ask`, `council`, `best`, `research`, `list_models`, `budget`, `stats`, `status` |
| Media | `image`, `video`, `speak`, `transcribe` |
| Generic REST bridge | `api`, `services` |
| Local graphics programs | `blender`, `gimp`, `krita`, `godot` |

The rewrite is the TypeScript library [omniapi](../MAIN/codemode/omniapi/README.md) inside codemode. The language-model
tools `ask`, `council`, `best`, `list_models`, `research`, `budget`, `stats` and `status` already exist there as
`adapters.models` (free providers groq, gemini, openrouter, sambanova, cerebras, nvidia; tested on fake servers only; see
[its README section](../MAIN/codemode/adapters/README.md)). Still only in this server: `image`, `video`, `speak`,
`transcribe` (`omni.media` in the library covers the first, third and fourth), `api` and `services` (`omni.api`), the
suspicious-provider mode of `research`, and the four graphics tools that start local programs.

Prompts sent through `ask` and `council` leave the machine for the provider that answers; the keys live in the
openapi repository's own key file, not here.
