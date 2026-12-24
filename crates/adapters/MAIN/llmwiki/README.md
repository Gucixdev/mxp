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

## Dashboard widget

`widget.js` is the llmwiki tab of the MXP dashboard, read only (it calls `read`, `search` and `lint`, never `write` or
`ingest`). Turn it on with `widget = "/path/to/mxp/crates/adapters/MAIN/llmwiki/widget.js"` in the `[[server]]` entry named
`llmwiki`. Open it at `#w-llmwiki/overview`, `#w-llmwiki/overview|WIKI`, `#w-llmwiki/pages|WORDS` or
`#w-llmwiki/lint|WIKI`.

- **Wiki.** The server has no tool that lists wikis, so a box at the top takes the wiki name (default `default`).
- **overview.** Page count, link count, orphan pages and lint findings as tiles, findings by kind as bars, the 5 newest
  edits from `log`; a click opens the page.
- **pages.** Newest edit first, 30 rows at a time; a row shows title, size, links in and out and the date of the last
  edit. The search box calls `search` (limit 30). A click shows the page text, its sources, the pages it links to and the
  pages that link to it, as text.
- **lint.** The findings of `lint` by kind (broken link, orphan, no source, uncited source), each with its page; a click
  opens it.
- **Counted by the widget.** The server has no tool for link counts, sizes or backlinks, so the widget reads the newest 60
  pages and counts them itself; above 60 pages the counts say so and are a lower bound. The date is the last `log` line
  that names the page (the log has dates, no times).
- Every text is masked for token-like strings and key=value secrets, and drawn as text, never as markup.
- `deno test --no-check --allow-all widget.test.ts` runs 9 tests against a fake DOM and a fake wiki server.
- A widget runs as a second script in the frame of the shell, so its top-level names must not repeat `root`, `pending`, `hand`, `seq`, `own` or `last` (the first version declared `let seq` and the browser refused it). `deno test --no-check --allow-all ../widget-scope.test.ts` runs the five widgets of the repo in one vm context with those names declared; it failed on this widget before the rename to `gen`.

## Good to know

- A wiki name is a plain name (`notes`), not a path.
- Search counts words, it does not understand meaning.
- `cargo test -p llmwiki` runs 1 test.
