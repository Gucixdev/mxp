# Third party

This crate does not contain or link code from dcc-mcp. It speaks the HTTP API of their servers and uses the names of
their JSON fields (`slug`, `tool_slug`, `arguments`, `kind`, `hint`, `candidates`, `next_step`, and the `/v1/*` paths).

| Project | Licence | Notice |
|---|---|---|
| dcc-mcp-core | MIT | Copyright (c) 2024 Hal |
| dcc-mcp-blender | MIT | Copyright (c) 2024 Long Hao |

The Blender extension archive that dcc-mcp-blender assembles has a manifest with `GPL-3.0-or-later`, while its source
is MIT. This crate uses neither the archive nor the source.

Rust dependencies: `serde_json` (MIT or Apache-2.0) and `ureq` with rustls (MIT or Apache-2.0).
