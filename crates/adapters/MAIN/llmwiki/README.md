# llmwiki

A wiki the model writes and keeps tidy: sources go in untouched, pages link to each other, and a check finds what
broke.

**For everyone.** Instead of re-reading the same documents every time, the assistant files what it learned as short
notes that point to each other, the way a wiki does. Next time it reads the three right notes. You can read them too:
they are plain Markdown files in a folder.

**For engineers.** One folder per wiki under `~/.local/share/mxp/wiki` (override: `MXP_WIKI_DIR`): `raw/` holds
sources unchanged, the other `.md` files are pages, `index.md` and `log.md` are rebuilt on every write. Links are
`[[name]]`. No model and no network inside.

## Try it

`llmwiki.write`, `{"wiki": "notes", "page": "bubblewrap", "content": "# Bubblewrap\nThe sandbox that [[codemode]] runs code in: disk read-only, no network."}`:

```
created bubblewrap (84 bytes)
links to pages that do not exist yet: codemode
```

`llmwiki.search`, `{"wiki": "notes", "query": "sandbox network"}`:

```
bubblewrap	2	The sandbox that [[codemode]] runs code in: disk read-only, no network.
```

## Tools

| Tool | What it does |
|---|---|
| `ingest` | Store a source (a file or pasted text) in `raw/`, and list the pages that already mention its title words. |
| `write` | Create or replace a page, with the ids of the sources it rests on. Rebuilds `index.md`, appends to `log.md`. |
| `read` | A page; `index` lists all pages with a summary, `log` is the history, `raw/<id>` a stored source. |
| `search` | Pages ranked by word counts, titles count more. Use it before writing, to extend a page instead of duplicating it. |
| `lint` | Links to missing pages, orphan pages, pages without sources, sources no page cites. |

## Good to know

- A wiki name is a plain name (`notes`), not a path.
- Search counts words, it does not understand meaning.
- `cargo test -p llmwiki` runs 1 test.
