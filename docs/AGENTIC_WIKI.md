# agentic wiki: Markdown files as the truth, links, images, imports and refresh (design)

Status: design only, 2026-12-24. Nothing here is built, no crate was changed, cargo was not run (the workspace was being moved while this was
written). `agentic wiki` is the new name of `llmwiki` (user wish, same day). Every number is measured on this machine today unless marked
guess (plus or minus 40 %) or NOT CHECKED. How sure: the measurements of section 1 are sure (run against the release binary of 2026-12-23
23:25, source unchanged since); the design is likely, not tested; section 10 lists what I could not settle.

## 0. Decisions in one table

| Question | Decision (default) | Sure? |
|---|---|---|
| What is the truth | The `.md` files. Index, backlinks, search data and history are derived or additive and can be deleted and rebuilt (history excepted: it is a copy of old text) | sure |
| Where the user's braindumps and skills live | A wiki can be a `mount`: its pages folder IS the user's folder, read only first, no copy. Copy-import stays for URLs, doc sites and GitHub wikis | likely |
| Network | The server stays offline (as llmwiki is today). Fetching, crawling and refresh are codemode snippets that call the new `import` and `sources` tools | likely |
| Link syntax | `[[target]]`, `[[target\|text]]`, `[[target#Heading]]` and plain `[text](page.md)`; target first, as today and as Obsidian | sure for today, NOT CHECKED for Obsidian order |
| Overwrite | Never silent: `write` takes `base` (version of the text the caller read), the server refuses when the file changed, and the old text goes to `.history/` first | sure |
| Images | png, jpg, webp, gif by magic bytes; SVG is converted to png by `mediactx.edit` or refused; 5 MiB cap; stored next to the page under the content hash | likely |
| Refresh | Per source: `never` (default), `on_read:Nd`, `schedule`. Conditional GET. Only `kind: doc` mirror pages are replaced, and only when not edited by hand; otherwise a pending change waits for approval | likely |
| Rename | Adapter, crate and binary `agentic-wiki`; alias `llmwiki` for one release (30 days by default) | likely |

## 1. Today, measured

Five tools (`ingest`, `write`, `read`, `search`, `lint`): `src/main.rs` 358 lines, `tools.json` 4,800 bytes, `widget.js` 233 lines, `widget.test.ts`
328 lines with 9 Deno tests, 1 cargo test. Depends on rmcp, serde, schemars, tokio, anyhow only (no network crate, no hash crate).

| Part | What it is today |
|---|---|
| Folder | `$MXP_WIKI_DIR` or `~/.local/share/mxp/wiki/<wiki>/` with `raw/<id>.md` (source, id = 32-bit FNV of the text), `pages/<name>.md`, `index.md` and `log.md` (both rebuilt on every write) |
| Page | Optional front matter with one key, `sources: id, id`. Title = first `# ` heading. Links `[[name]]`, `[[name\|text]]`, `.md` stripped, found by scanning the whole text, code fences included |
| Search | No index: each call reads every page. 14 ms for 2,000 pages of 20 lines (measured). Score = word count, titles 5 times |
| Write cost | `index.md` is rebuilt from all pages on every write: 2,000 writes took 18.3 s (9.2 ms each); one write at 2,000 pages 16 ms. N imports cost N squared; 10,000 pages would be about 80 ms per write (extrapolation, not measured) |
| Widget | Read only. No tool lists pages or counts links, so it reads the newest 60 pages one call each and counts links itself |
| Reliability | `docs/CRASHLOG.md`: llmwiki 8 of 16 calls failed over 3.9 days (cause per call NOT CHECKED here) |

**The 0-page finding.** The wiki folder exists (created 2026-12-24 00:18) and holds 0 files. Nothing ever wrote to it, and no tool reads the
user's Markdown. What exists and could fill it: the skills folder in the user's home has 50 folders and 66 `SKILL.md` files, about 1.9 MB of
`.md` (the byte count includes its `.trash` folder); `docs/` of this repo has 16 files, 583,804 bytes; 5 files named `*braindump*.md` under
the dev folder (the user's other braindump locations: NOT CHECKED, he has to name them); 2,662 `.md` files under the dev folder at depth 7,
mostly repo docs. bstruct already holds 178 skill rows copied from the skills folder, so skills have two copies today.

**Defects found by running the binary** against a throwaway wiki under `target-dev/agentic-wiki/probe-wiki`:

| Probe | Result | Consequence |
|---|---|---|
| `write` with front matter `title`, `tags`, `source` | file on disk is `# A\nbody`, 8 bytes: all three keys dropped without a word | hand-made front matter (skills have it) is destroyed on the first write |
| Two writes to one page | folder then holds `pages`, `log.md`, `index.md` only; the first text is gone | no history, no undo |
| `write` has no version argument | the second write replaces whatever is on disk, also a hand edit made in between | a file edited in frost or nnn is lost silently |
| `ingest` with `/etc/hostname` | stored as a source (14 bytes); any file the server can read can be copied into `raw/` | needs an allow list of roots |
| `[[../../x]]` | reported as a broken link, nothing opened; safe, but no reason code | keep safe, add reason |
| Page with 10,000 links | `write` answer 68,952 bytes, `lint` answer 149,049 bytes, both uncut | answers must be capped (the gateway cut is 24 KiB, source NOT located in `mxp-core`) |
| Code reading | `walk` uses `is_dir`, which follows symlinks: a link loop is not guarded (NOT run); raw ids are 32 bits, a 50 % collision at about 77,000 sources | use `symlink_metadata`, a 64-bit or longer hash |

## 2. Page format, links, backlinks, rename

Layout per wiki (current names kept, so there is nothing to migrate: 0 pages):

```
<wiki>/pages/<name>.md                 the truth, hand editable
<wiki>/pages/<name>.assets/<hash12>.png  images of that page (section 3)
<wiki>/raw/<id>.md                      converted upstream text, never edited; id = first 16 hex of sha256
<wiki>/.history/<name>/<utc>-<hash8>.md  copy of the text before every overwrite (section 7)
<wiki>/.pending/<name>.md               an upstream version waiting for approval (section 5)
<wiki>/.index/pages.tsv, links.tsv      derived, delete at will
<wiki>/sources.toml                     per source: url, scope, license, refresh policy, etag, checked_at
<wiki>/.wiki.toml                       mode = "own" or "mount", root = "<folder>", edit = false
```

Front matter: a flat YAML subset (`key: value`, `key: a, b` or `key: [a, b]`); anything else is kept as text, never parsed.

| Field | Meaning | Default |
|---|---|---|
| `title` | shown title | first `# ` heading, else the name |
| `tags` | list | none |
| `kind` | `note`, `braindump`, `skill`, `task`, `doc` (mirror of a source) | `note` |
| `source` | URL, or `file:<root alias>/<relative path>` for a mount | none |
| `sources` | raw ids the page rests on (today's field, kept) | none |
| `fetched_at`, `checked_at` | UTC time of the last 200 and of the last check (304 or 200) | none |
| `etag`, `last_modified`, `hash` | validators of the last 200, and sha256 of the converted text | none |
| `license` | text or SPDX id of the source; `unknown` blocks export, see section 4 | `unknown` for imports |
| `refresh` | page override of the source policy | the source's |
| `status` | tasks: `open`, `done`; docs: `gone` when upstream answers 404 or 410 | none |

Rules: unknown keys survive every write byte for byte (fixes the 8-byte result above); a header without a closing `---` within 64 lines or
8 KiB is body text, `lint` reports `bad front matter` and the file is not rewritten by the tool; duplicate keys: first wins, `lint` warns; CRLF
and a BOM are read, the file keeps its line ending on write.

**Link resolution.** Links inside fenced and inline code are ignored (today they count). At most 2,000 links per page are indexed. In order:

| Step | Rule |
|---|---|
| 1 | Strip `.md` and `#anchor`; scheme (`http:`, `file:`), backslash, NUL or a control character means external or refused, never a page |
| 2 | Starts with `./` or `../`: relative to the folder of the page; if the result leaves `pages/` the reason is `outside`, nothing is opened |
| 3 | Exact name from the wiki root |
| 4 | Same, ignoring case, with space and `_` read as `-` |
| 5 | Unique base name in any folder (Obsidian style). Several matches: reason `ambiguous`, the candidates are listed, no guess |
| 6 | A name in `.index/renames.tsv` (section 2, rename): resolves with reason `moved` until the link is rewritten |
| 7 | Otherwise `missing`. A missing anchor is `bad-anchor` (target heading slug not found) |

**Broken-link report.** `links {broken:true}` and `lint` give rows `page, line, target, reason` (reasons: `missing ambiguous outside moved bad-anchor
remote-image missing-image`), count first, 200 rows per call with `offset`, the whole answer under 24 KiB.

**Backlinks.** `.index/pages.tsv` (name, mtime_ns, size, hash8, title, tags, in, out) and `links.tsv` (from, to, kind `link|image`, line). Read on call, no
watcher: each call compares mtime and size of every file with `pages.tsv`, reparses the changed ones, and rebuilds everything when the index is missing,
unreadable or of an older format. Today `lint` reads 2,000 pages in 21 ms, so a full rebuild is expected under 100 ms at that size (parse cost NOT
measured). One tool `links {page?, in?, out?, broken?}`; without `page` it returns one row per page, so the widget makes 1 call instead of 60 or more.
No SQLite and no full-text index until a measured search exceeds 100 ms (14 ms at 2,000 pages now; YAGNI).

**Rename.** `move {from, to, apply:false}` lists the pages it would rewrite (from `links.tsv`); with `apply:true` it rewrites `[[from]]`, `[[from\|x]]`,
`[[from#h]]` and `](from.md)`, keeping text and anchor, moves the file, its `.assets` folder and its `.history` folder, and appends `from to` to
`renames.tsv`. It refuses when `to` exists. Each rewritten page goes through the same history and version check as `write`. A crash halfway leaves
some old links, which still resolve through `renames.tsv` and show in `lint` as `moved`. Others for comparison (DeepWiki answers, below): Otterwiki and
Wiki.js do not rewrite inbound links by default; Obsidian does when its setting is on.

## 3. Images

| Question | Decision |
|---|---|
| Where | `pages/<name>.assets/<sha256 first 12 hex>.<ext>` next to the page (Otterwiki: sibling folder named like the page; Obsidian: choice of four places; Gollum: one `uploads/` folder). Same bytes, same name: dedupe by construction |
| In the page | Plain `![alt](<base>.assets/<hash>.png)`, relative: frost, nnn, GitHub and any viewer show it |
| Types | `png`, `jpg`, `webp`, `gif`, decided by magic bytes, never by extension or Content-Type; a mismatch is refused. Not decoded by the server; width times height read from the header must be at most 40 megapixels |
| SVG | Refused as stored. `attach` may convert it to png through `mediactx.edit` (its README lists svg among the formats it reads through ImageMagick; this exact conversion NOT run); the SVG source is not kept. Reason: a sanitizer would be new code we own, and an SVG can carry script when opened on its own |
| Size | 5 MiB per image, read as a stream that stops at the cap plus 1 byte (`mediactx` `fetch` reads up to 60 MB into memory, `read.py`), 20 MiB per page, `lint` warns above 500 MiB per wiki |
| Alt text | `attach {page, source, alt}` returns the Markdown line; imported images keep the source `alt`, else the file stem; `lint` reports `![](...)` |
| Remote images | Never loaded by the widget (CSP, below). Import downloads them under the same caps or leaves them and `lint` reports `remote-image` |
| Upload from the widget | NOT CHECKED: whether `<input type=file>` works in the frame (sandbox is `allow-scripts` only). Version 1 attaches by path or URL through the agent |

**Widget display.** The frame CSP is `default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:` (read in
`crates/mxp-core/src/dashboard.html`), so only `data:` images load, and `blob:` is not needed. The widget reads an image with `asset {page, file, off}`:
the server answers `{mime, w, h, bytes, b64}` with at most 16,384 base64 characters per call (under the 24 KiB cut), the widget joins the chunks and
sets `img.src = "data:" + mime + ";base64," + b64` only when `mime` is one of the four types. Shown up to 256 KiB (22 calls); larger images show a text
line with name, size and pixels. `alt` is set as a property, never markup. New `lazywebui` node `image {src, alt, max_h}` (not in its 25 types today).

## 4. Import

| Source | Mechanism | Exists today |
|---|---|---|
| Folder of Markdown (braindumps, skills, `docs/`) | `import {from:"dir", root, mode:"mount"\|"copy", apply:false}` in the server; dry run prints counts and the first 20 names | no: `ingest` takes one file, any path |
| One URL | snippet `wiki-fetch`: GET, convert with `mediactx.read` (markitdown 0.1.10, imported on first call, 1.3 s), `import` of text with `source`, `etag`, `license` | `mediactx.read` yes; its `fetch` has 40 s timeout, 60 MB cap, no robots, no host or address checks |
| Documentation site | snippet `wiki-crawl` (limits below) | no |
| GitHub wiki repo | snippet `wiki-github`: `git clone --depth 1 https://github.com/<owner>/<repo>.wiki.git` into a scratch folder (URL form from the GitHub docs, read through context7), then folder import in copy mode | git is installed (`/usr/bin/git`); the snippet does not exist |

**Folder import, one way, read only first.** The server reads only under roots the user named (`MXP_WIKI_IMPORT_ROOTS`, default none: the first
import needs his word). It never writes, renames or deletes in the source. `mount` (default for braindumps and skills): no copy, the wiki reads the
folder in place, derived data lives in the wiki folder, page name = relative path without `.md` (spaces and unicode allowed, unlike `good_name` today).
The isolation profile `masked` already shows the home folder read only (`docs/ISOLATION.md`, not tested for this), so a read only mount needs no new
right; editing in place (section 7) needs `rw` for that folder in the `servers.toml` entry, which needs his yes. `copy` (for GitHub wikis and
when he wants pages inside the wiki folder): same names, front matter kept as is, `source` and `hash` added; dedupe by sha256 of the text with CRLF
read as LF: same hash twice means one page; same path with a new hash is an update and goes through section 5. Skipped and counted in the report:
symlinks (not followed), files over 1 MiB, non-UTF-8, names that are not `.md`, a run over 2,000 files (that cap is a guess). Skills stay owned by
their repo (`SHARED-SKILLS.md`: the repo is the source until the exporter round-trips); a mount adds no third copy.

**Documentation site crawl** (`wiki-crawl`), all limits are defaults and arguments:

| Limit | Value |
|---|---|
| Scope | same host as the start URL (`www.` equal), path prefix = the start URL's folder; links elsewhere are not followed and not requested |
| Depth, pages | depth 3, at most 200 pages per run (hard maximum 200; the user's number) |
| Rate | 1 request per second for all requests of the run, or `Crawl-delay` of robots.txt when larger; one connection at a time |
| robots.txt | fetched once per host, agent token `mxp-wiki`, longest matching `Allow` or `Disallow` wins; 404 means allowed; a 5xx or timeout stops the run (my reading of RFC 9309, NOT CHECKED against the text) |
| Request | timeout 20 s, 2 MiB per page, content types `text/html` and `text/markdown` only, at most 3 redirects, each checked against scope again; loopback, private and link-local addresses refused (the crawler is the only network code, so the check lives once) |
| Loop guard | visited set on the normalized URL (lowercase host, no fragment, no `utm_*`, sorted query, `index.html` folded); a query string that makes more than 20 URLs of one path stops that path |
| Sitemap | NOT used in version 1 (fewer requests, more code); `sitemap.xml` is the first extension |
| Names | `<host with dots as dashes>/<path>`; in-scope links in converted text become `[[name]]`, images are attached under section 3 |

**License note per source.** Each page gets `license`. Value comes from the argument; for GitHub repos from `adapters.license.detect` (exists in
the codemode adapter list; its answer on a wiki repo NOT run); a plain site stays `unknown`. `lint` lists `unknown` pages by source, and the
wiki folder is outside any git repo, so nothing is pushed by accident. Source URL and `fetched_at` are always kept for attribution. Wikis of
GitHub have no license file by default: `unknown` unless the repo shows one. Link order inside GitHub wiki pages: Gollum is reported (DeepWiki) as
target first and text second, the same as ours; NOT CHECKED in `gollum-lib`, so the importer tests which of `[[a\|b]]` names an existing file.
Markitdown keeping `![alt](src)` and in-page links from HTML: NOT CHECKED.

## 5. Refresh

Policy lives on the source in `sources.toml` (a crawl is one source, 200 pages), a page may override with `refresh:`.

| Policy | Behaviour |
|---|---|
| `never` (default) | stored once; `sources` shows it as frozen |
| `on_read:Nd` | the server has no network, so `read` and the widget add one line `stale: fetched 12 days ago, policy on_read:7d` and the agent or a button runs `wiki-refresh page`. Honest limit: nothing fetches without a caller |
| `schedule:daily` or `weekly` | a timer calls `wiki-refresh --due`. `mxp-core` has no scheduler (0 hits for cron or schedule in `crates/mxp-core`); a systemd user timer on the user's machine would do, and installing it needs his yes. Default: none |

Step: conditional GET with `If-None-Match` and `If-Modified-Since`. 304: only `checked_at` changes. 200 with the same `hash`: validators updated. 200 with a
new hash: new `raw/<id>.md`, then the table below. A 200-page site is 200 requests, 200 s at 1 per second (calculation); most answers are expected to be 304.
A GitHub wiki needs one `git fetch` and the commit id per file instead.

| Page kind | Local text | Upstream | Action |
|---|---|---|---|
| `doc` | equals the last accepted upstream (`hash`) | changed | replace, old text to `.history`, new raw id, `fetched_at` set |
| `doc` | edited by hand | unchanged | nothing |
| `doc` | edited by hand | changed | local file untouched; upstream saved to `.pending/<name>.md`; `sources` lists it as `needs approval` with a diff; `merge` offers `git merge-file` output when it ends clean (exit 0), else he decides |
| `note` (model wrote it from the source) | any | changed | no rewrite; `lint` kind `source updated` names the pages that cite it, the agent revises them |
| any | any | 404 or 410 | `status: gone`; never deleted |

`sources {approve|keep|merge, page}` is the only way out of `needs approval`; `keep` records the upstream hash so the same change is not offered again.
New assets are added, old ones stay (`lint` lists unreferenced ones; nothing is removed by the tool). Same limits as section 4 for every request.

## 6. Rename plan: `llmwiki` to `agentic-wiki`

The name `agentic-wiki` passes the server-name check (`config.rs` refuses only `.`, space and `/`). `mxp-core` has no alias feature (0 hits for `alias`),
so the alias is a new `alias = ["llmwiki"]` field in the `[[server]]` entry, about 20 lines plus 2 tests (guess); fallback: a second entry for the same binary
(two processes on one folder; the write lock of section 7 keeps that safe). Old tool ids keep working for 30 days, then the alias is removed; "one release" is
not defined in this repo (NOT CHECKED), so the 30 days are my default.

| Place | Change | Count today |
|---|---|---|
| Crate folder, `Cargo.toml` member, package and binary name | `crates/adapters/MAIN/agentic-wiki`, `agentic-wiki` (the user is moving folders now: do it after) | 1 member line |
| `servers/servers.example.toml` | name, command, about, manifest | 3 lines |
| Live `servers.toml` | new entry, old kept as alias; needs the user's yes, not touched | 1 entry |
| Widget | id follows the server name: route `#w-agentic-wiki`; `widget-scope.test.ts` path; tests | 1 + 328 lines |
| `README.md` (root) | table row, tool list line, count line (`llmwiki 1`), crate row | 4 places |
| Docs | `ROADMAP.md` 11, `LAZYWEBUI.md` 13, `ISOLATION.md` 4, `SHARED-SKILLS.md` 2, `COVERAGE.md` 2, `bstruct/README.md` 1; `CRASHLOG.md` (2) stays as history | 33 lines |
| `hooks/prefer-mxp` | the hint text names llmwiki | 1 line |
| Snippets | NOT CHECKED (saved snippets were not listed) | ? |
| Data folder, `MXP_WIKI_DIR` | unchanged: 0 pages, nothing to migrate | 0 |

## 7. Widget edit mode

Built on `lazywebui` (`docs/LAZYWEBUI.md`, phase 1 ports this widget from 233 to about 150 lines first). Two nodes are missing there and are added: `editor
{v, max 262144, act}` (a `textarea`, 44 px, text only; `inputrow` is a chat line limited to 2,000) and `image` (section 3).

- **Version.** `read` answers with a header line `version: <sha256 first 16>`. The widget keeps it as `base`.
- **Save.** `write {page, content, base}`: under a lock file `<wiki>/.lock` the server hashes the file on disk; a different hash returns
  `changed on disk: you read X, the file is Y` and writes nothing. Otherwise: copy the old text to `.history/<name>/<utc>-<hash8>.md`, write a temp file in
  the same folder, check mtime and hash again, `rename` over the page (atomic). Editors like frost and nnn take no lock, so a window of about a millisecond
  remains between the second check and the rename; it cannot be closed without a kernel feature. History is the net: the old text is always in `.history`.
- **Agents that write blind** (no `base`, as today): allowed for a new page; for an existing page it is refused when its hash differs from the one the server
  last wrote (`.index/pages.tsv`), i.e. someone edited it by hand since. The error says: read the page first.
- **Conflict screen.** Shows both texts as text, your draft stays in the editor (memory only: the frame has no storage, closing the tab loses it), buttons
  `reload`, `copy mine` and `save over theirs` (press twice, re-reads the version, then saves with it).
- **History.** `history {page}` lists versions, `history {page, v}` shows one, `diff` of two, `restore` writes an old text through `write` (so it is
  also versioned). Keep all by default; `lint` warns when `.history` passes 50 MiB (guess).
- Textarea and text nodes only, no `innerHTML`, 44 px targets, 360 px layout. No Markdown to HTML in version 1: the preview is the source text plus
  link rows (`act` opens the page) plus images (section 3).

## 8. Tests, 15, each with the failure it has today

Rust unless marked. Hostile ones are marked (h). A local test HTTP server (no internet) serves the web cases.

| # | Name | What it asserts | Fails today because |
|---|---|---|---|
| 1 | `fm_unknown_keys_survive_write` | `title`, `tags`, `source`, an odd key and CRLF survive write and read | section 1, first probe: all keys dropped, 8-byte file |
| 2 | `fm_malformed_is_body_and_reported` (h) | unclosed `---`, 9 KiB header, BOM, duplicate keys: no panic, file not rewritten, `bad front matter` row | `lint` has no such kind; a header with `sources:` after garbage is silently misread |
| 3 | `link_outside_is_refused_with_reason` (h) | `[[../../x]]`, `[[/etc/hostname]]`, `[[a\\b]]`, `[[file:///x]]` give `outside`; a canary file outside `pages/` is never opened or echoed | passes the safety part, but the reason is only "does not exist" |
| 4 | `link_resolution_order` | the 7 steps of section 2 incl. `ambiguous` with candidates, code fences ignored | exact match only: 5 of 7 cases fail |
| 5 | `backlinks_rebuild_equals_incremental` | edit, add, delete, then delete `.index`: same rows | no backlink tool, no index |
| 6 | `move_rewrites_links_assets_history` | 3 link forms, anchor kept, assets and history moved, crash after the first rewrite still resolves via `renames.tsv` | no `move` tool |
| 7 | `page_with_10000_links_is_capped` (h) | `write`, `lint`, `links` answers under 24 KiB, count first, 2,000 indexed, time under 100 ms | section 1, 10,000-link probe: 68,952 and 149,049 bytes |
| 8 | `save_refuses_when_changed_between_read_and_save` (h) | read, edit the file from outside, save with `base`: refused, file and history untouched; blind write over a hand edit refused; every accepted overwrite leaves one history file | section 1, two-writes probe: silent overwrite, no history |
| 9 | `widget_edit_conflict_keeps_draft` (Deno) | the conflict screen shows both texts, the draft is not lost, `write` is called once, never with a stale `base` after "save over" without a re-read | no edit mode (widget reads only) |
| 10 | `image_50mb_is_refused_while_streaming` (h) | the server counts bytes sent: at most cap plus 64 KiB leave it, error names the cap, no file written | no `attach`; `mediactx` `fetch` would read up to 60 MB |
| 11 | `image_sniff_svg_and_pixels` (h) | png named `.jpg` refused, SVG with `<script>` never stored, 30000x30000 header refused, gif and webp accepted, name = hash | no image handling |
| 12 | `ingest_outside_roots_is_refused` (h) | `/etc/hostname` and a symlink to it are refused; a file under a named root works | section 1, `ingest` probe: stored |
| 13 | `crawl_terminates_and_obeys_robots` (h, TS) | A to B to A, endless `?page=n`, a redirect loop, an off-host link: at most 200 requests, depth 3, no off-host request, `Disallow` paths not fetched, spacing at least 1 s on a fake clock | no crawler; `mediactx.read` has no limits |
| 14 | `refresh_conditional_and_three_way` (TS) | 304 changes `checked_at` only; same hash no rewrite; local edited and upstream changed: local file byte-identical, one pending file; `approve` writes history first | no refresh, no `sources` tool |
| 15 | `import_folder_dedupe_read_only` (h) | two equal files, a symlink loop, non-UTF-8, a 2 MiB file, a page with spaces in its name: second run adds 0, the source tree hash is the same before and after | no folder import |

## 9. Phases

Line counts are guesses, plus or minus 40 %. `main.rs` would grow from 358 to about 1,960 lines, so it is split into modules (front matter, links,
index, store, tools). Tool count goes from 5 to 11 (new: `links`, `move`, `attach`, `history`, `import`, `sources`; `asset` is an argument of `read`);
`tools.json` 4,800 bytes to about 10,000 (guess); the byte cap of a tool list is NOT CHECKED, merge `history` into `read` if it is hit.

| Phase | Work | Rust | JS and TS | Tests (lines) | Gate |
|---|---|---|---|---|---|
| 0 | rename, alias, docs and snippets from section 6 | 60 | 0 | 40 | old and new ids answer; 9 widget tests green |
| 1 | front matter, link parser and resolution, index, history, safe write, capped lint, `links` | 610 | 0 | 340 | tests 1 to 5, 7, 8 |
| 2 | `.wiki.toml` mount, `import` of folders, allow list. The first 66 skills and the docs show up here | 250 | 0 | 120 | tests 12, 15; wiki shows pages for the folders he names |
| 3 | images: `attach`, sniff, caps, `asset` | 220 | 0 | 120 | tests 10, 11 |
| 4 | `move` | 140 | 0 | 60 | test 6 |
| 5 | widget edit mode, `editor` and `image` nodes in lazywebui (needs its phase 1) | 0 | 240 | 150 | test 9; a real browser look NOT yet done |
| 6 | `sources` tool, three-way, snippets `wiki-fetch`, `wiki-crawl`, `wiki-refresh`, `wiki-github` | 320 | 580 | 330 | tests 13, 14 |
| Total | | 1,600 | 820 | 1,160 | |

## 10. Open questions, each with the default I would take

| # | Question | Default |
|---|---|---|
| 1 | Mount (no copy) or copy for braindumps and skills? | mount, read only; copy only for URLs, sites, GitHub wikis |
| 2 | Which folders first? He has to name the braindump folders (only 5 `*braindump*.md` found) | none until named; then `docs/` of this repo, then the skills folder |
| 3 | One wiki or one per kind? | one per kind: `notes`, `braindumps`, `skills`, `tasks`, plus one per crawled site family |
| 4 | Server offline with fetch snippets, or network inside the server? | offline by code (README: no network inside). The sandbox does not enforce it: `docs/ISOLATION.md` gives this server network `on` with the gateway loopback kept |
| 5 | Timer for `schedule` policies? | none until he agrees to a systemd user timer |
| 6 | SVG: convert or refuse? | convert to png through `mediactx.edit` once that exact call is checked, refuse until then |
| 7 | Edit in place for a mount (needs `rw` in `servers.toml`)? | off; edits go to the widget only for `own` wikis until he says yes |
| 8 | Alias length and mechanism? | 30 days; `alias` field in `config.rs` |
| 9 | One `mem` server for mem0 and this (ROADMAP row on one memory server)? | the tools here do not change; only the prefix would. Decide after his answer |
| 10 | Image caps 5 MiB stored, 256 KiB shown, 40 megapixels? | as written |
| 11 | Hash: `sha2` crate (+1 dependency) or none? | sha256 |
| 12 | Delete anything (history, assets, pending)? | the tool never deletes; he prunes by hand |

## Sources read for this design (documents only, nothing copied)

| Project | License (as DeepWiki or Context7 reported) | Used for |
|---|---|---|
| Otterwiki | MIT | pages are Markdown files in a git repo, history by commits, `[[Page]]` links, no backlinks found, attachments in a sibling folder, rename moves the folder and does not rewrite links, no search index (reads files per request) |
| Gollum | MIT | `[[...]]` tags, case-sensitive lookup by default, uploads folder, history from git |
| Wiki.js | AGPL-3.0 | Markdown with front matter, git sync that treats the working copy as a cache, `updateLinks` option on move |
| Logseq | AGPL-3.0 | backlinks as a derived database (`:block/refs`), `assets` folder, a conflict screen for sync |
| Obsidian (help repo, Context7) | licence of the help text NOT CHECKED, the app is not open source | automatic link update on rename (setting), four attachment locations |

AGPL projects were read for ideas only. The DeepWiki answers are model summaries of the code, one question each, not verified against the source: likely, not sure.
