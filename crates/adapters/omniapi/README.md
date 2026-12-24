# omniapi (folder of the old `openapi` manifest)

The rewrite of this server is the TypeScript library [omniapi](../MAIN/codemode/omniapi/README.md) inside codemode. This
folder keeps `tools.json`, the tool list of the Python server, until that server is switched off; `crates/adapters/openapi`
is a symlink here, so the manifest path in an existing `servers.toml` still resolves.

An MCP server over the free tiers of 200+ LLM providers with failover (`ask`, `council`, `best`, `models`,
`budget`), plus Obsidian, Notion, Gmail and Outlook helpers. The code is not in this folder: it is its own
repository (Gucixdev/openapi), started by path from the MXP config:

```toml
[[server]]
name = "openapi"
command = "uv"
args = ["run", "--quiet", "--script", "/path/to/openapi/src/openapi.py"]
manifest = "/path/to/mxp/crates/adapters/omniapi/tools.json"
```

`tools.json` is the tool list of that server (38 tools, 35 KB), written with `mxp manifest openapi
crates/adapters/omniapi/tools.json`. With it the gateway can search the tools without starting the server; the
server starts on the first call. Write it again after the server's tools change.

Prompts sent through `ask` and `council` leave the machine for the provider that answers; the keys live in the
openapi repository's own key file, not here.
