# refs

Looks things up for you: the current docs of a library, and what a software license lets you do.

**For everyone.** Two questions come up all the time and models answer them from memory, which goes stale. "How do I
use this library right now?" is answered from [Context7](https://context7.com), which keeps current docs. "Can I
mix this GPL code into my MIT project?" is answered from the official SPDX license list, offline.

**For engineers.** A Rust server. `resolve` and `docs` call the Context7 HTTP API through `curl` and need the network;
`license` is an embedded copy of the SPDX data (740 licenses, 86 exceptions) and a small expression parser. Only
`license text` fetches anything.

## Try it

`refs.resolve`, `{"name": "tokio", "query": "spawn a task"}` (first rows):

```
id                 title  snippets  trust  bench  description
/tokio-rs/tokio    Tokio  3110      9.3    68.49  Tokio is an asynchronous runtime for Rust with a task scheduler, ...
/websites/rs_tokio Tokio  9919      9.7    72.58  Tokio is an event-driven, non-blocking I/O platform and runtime ...
```

Pick an id and ask `refs.docs`, `{"library_id": "/tokio-rs/tokio", "query": "spawn a task"}`. Skip `resolve` when you
already know the id.

Can I use these together? `refs.license`, `{"action": "compat", "inbound": ["GPL-3.0-only", "Apache-2.0"], "outbound": "MIT"}`:

```json
{"outbound": "MIT", "note": "not legal advice", "results": [
  {"inbound": "GPL-3.0-only", "verdict": "no",  "why": "strong-copyleft would force the whole result to GPL-3.0-only; take the idea, write your own code"},
  {"inbound": "Apache-2.0",   "verdict": "yes", "why": "permissive: keep its notice; the combined work is effectively governed by Apache terms too"}]}
```

## Tools

| Tool | What it does |
|---|---|
| `resolve` | Library name to Context7 ids, with snippet counts, trust and benchmark scores. |
| `docs` | Current docs and code examples for one question; `version` and `language` narrow it, `max` caps the size. |
| `license` | `lookup` (one id), `search` (words, family, OSI), `check` (validate and normalize an expression), `choose` (answers about your project to a license), `compat` (can these inbound licenses go into this outbound one, static or process linking), `text` (the license text, cached, placeholders filled). |

`license check` of `mit or (gpl-2.0-or-later with classpath-exception-2.0)` returns `valid: true` and the normalized
`MIT OR (GPL-2.0-or-later WITH Classpath-exception-2.0)`.

## Good to know

- `compat` and `choose` are a guide, not legal advice; the answer says so.
- Context7 needs no key for these calls. Text of licenses is cached in `~/.local/share/mxp/licenses` (`MXP_LICENSE_DIR`).
- `cargo test -p refs` runs 4 tests.
