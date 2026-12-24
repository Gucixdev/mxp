# lazywebui: a small TypeScript/JavaScript library for dashboard widgets

A design, not a change: nothing here is built and no file under `crates/` was edited. Facts were measured or read on 2026-12-24
(file named). A number marked guess is an estimate of mine, +-30%. Anything not run or read is marked NOT CHECKED. Confidence is
stated as sure (measured or read), likely or guess. The user's wishes are in the ROADMAP row `lazywebui`; this file is the design the
row asked for.

## 0. Decisions in one table

| Question | Decision (default) | Sure? |
|---|---|---|
| One library or reuse lazyUI-rs? | Separate small plain-JS library. Borrow ideas and formats, not code: the TSV translation catalog and the `@key` marker of lazyUI-rs, the keyed pure `view`, headless-first tests and tokens-as-data of rune | likely |
| Language | JavaScript with JSDoc types, checked by `tsc --checkJs` (tsc 6.0.3 installed). The file the browser gets is the file that is read and tested: no build step that can go stale. Tests are `.ts` for deno 2.9.8 | likely |
| Core size | 3 files, 1,480 lines at most: `lazywebui.js` 750, `lw-diagram.js` 480, `lw-test.ts` 250 (guess). Themes, translation table and the library's own tests are counted apart | guess |
| Delivery to a widget frame | The shell fetches the library once and passes it in the `init` message; the frame runs it as a script BEFORE the widget. One global name: `lw` | sure for the mechanism, read in `dashboard.html` |
| Widget shape | A migrated widget is one call `lw.widget(({own, root}) => ...)`: zero top-level names, so it cannot clash with `root, pending, hand, seq, own, last` | sure |
| Tree | Plain data, 25 node types, handlers are action ids not functions, so a test asserts on the tree and a snapshot is indented text | sure |
| Diagrams | `lw-diagram.js` draws graph, sequence, tree and chart as an SVG tree, no mermaid, no other script. Capped at 120 nodes | likely |
| Themes | Plain JSON files outside the core: `dark` (today's look), `matrix`, `modern`. The core holds no colour literal and no font name | sure |
| Fonts | Matrix uses Misc Fixed 6x13 converted once to WOFF2 (3,120 bytes measured), embedded as `data:`; needs `font-src data:` in the frame CSP. No Google Fonts | sure for size, NOT CHECKED in a browser |
| Translation | One TSV table `en`, `pl`, `t(key)`, a build-time codemode snippet fills `pl` with a free model, a person reviews | likely |

## 1. Evidence, measured today

- Widgets: graphify 689 lines (the ROADMAP row says 572: the file grew since), gitlab 455, codemode 405, llmwiki 233, mem0 219 = 2,001.
  Shell `crates/mxp-core/src/dashboard.html`: 223 lines, 35,671 bytes, included with `include_str!` in `rest.rs`.
- Widget test files: 5, 1,580 lines (codemode 454, graphify 255, llmwiki 328, mem0 322, gitlab 221). Each carries its own `Txt`/`El`/`makeEl`
  fake DOM, `mount`, `click`, `tick`, `assert*`, and four also `assertPhone` and `assertNoMarkupElements`: 287 lines of the same helpers
  (counted by a script over function bodies, +-10).
- Element helper: one per widget (`h` in four, `el` in graphify). `mask` is defined in graphify, mem0, llmwiki (1 each) and not found by
  grep in codemode and gitlab. `note` is defined in all five. `TOUCH` (the 44 px string) appears 9 to 19 times per widget.
- Lines that build elements (grep `h(`, `el(`, `createElement`): llmwiki 41, mem0 58, codemode 149, gitlab 125, graphify 123. Lines that parse
  server text: 12 to 36 per widget. Parsing stays; only drawing moves into the tree.
- The shell frame (`BOOT` in `dashboard.html`): CSP `default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; img-src data:`,
  so no `font-src` and fonts from `data:` are blocked. `init` carries `css` = the whole shell stylesheet, so every widget already reads the
  `--bg --fg --dim --card --line --ok --busy --bad --cold --start` variables: a theme that sets those 10 names also re-colours the five
  old widgets with no change in them.
- Frame globals: `root, pending, hand, seq, own, last`, guarded by `crates/adapters/MAIN/widget-scope.test.ts` (48 lines). No widget contains
  the name `lw` (grep: 0 hits).
- Rune: the user's "a bit like Rune" is `anomalyco/rune`, the GPU Rust UI framework (the lazyUI-rs reference file says so; it is NOT the
  scripting language). Taken: pure `view`, keyed identity, a tree dump for agents, tokens as JSON, `stick_bottom` for chat and logs, newest
  request wins. lazyUI-rs README (read) lists four backends on one tree, the `cli` one with `lazyui tree` JSON for agents, and a TSV
  catalog with plurals. lazytui `DESIGN.md` has a `matrix` theme (phosphor green on black), colours below.

## 2. Files, budget and how a widget gets the library

New folder `crates/mxp-core/web/` (the folder of the shell source; `include_str!` paths stay relative):

| File | Holds | Lines (guess) |
|---|---|---|
| `lazywebui.js` | node constructors and validation 120, mask + catalog + `t()` 110, theme validate/apply 70, renderer with keyed patch, focus and keyboard 300, app loop (`widget`, `mount`, actions, latest-wins, debounce, route, `call`) 110, dump and call ring 40 | 750 |
| `lw-diagram.js` | `layout` of graph 230, sequence 80, tree 50, chart 70, text alternative 40 | 480 |
| `lw-test.ts` | fake DOM 70, tree printer and snapshot 80, mock `own` with scripted answers 50, text renderer for a terminal 50 | 250 |
| total | | 1,480 |

Budget rule: 3 files, 1,500 lines (user rule). Themes (`web/themes/*.json`), the table (`web/i18n.tsv`) and the library's own tests
(`web/lazywebui.test.ts` 200, `web/lw-diagram.test.ts` 150, guess) are data and tests, counted apart; this is my reading of the rule, open
question 1. If the total passes 1,500, cut in this order: the terminal text renderer, `tree` diagrams, the call ring.
Browser-shipped code is `lazywebui.js` + `lw-diagram.js` = 1,230 lines, about 55 KB unminified (guess, 45 bytes a line); mermaid.min.js is
3,572,661 bytes and elk.bundled.js 1,649,276 (both measured with `curl | wc -c`), dagre.min.js 50,992.

Delivery, decided: the shell serves the files through one route `GET /v1/web/{name}` with an allow-list of 4 names (the two scripts,
`i18n.tsv`, `themes/NAME.json`), each `include_str!` (about 30 Rust lines, guess). The shell fetches them once and sends them in `init`
(`{t:"init", ..., lib:[src1, src2], theme, lang, table}`); `BOOT` runs them as `<script>` elements before the widget script (+6 lines).
Why not the other two options: bundling the library into each widget copies 750 lines five times and fixes a bug five times; putting it
in `BOOT` makes the shell source carry it and every frame, also old widgets, pay for diagrams. Collision-proofing: the library is one
`const lw = Object.freeze((() => {...})())` and declares nothing else at top level; `widget-scope.test.ts` runs library + widget as two scripts
of one vm context (it runs the widget alone today) and its name list gets `lw`. A migrated widget has no top-level name at all because the
body sits inside `lw.widget(fn)`. The freeze guards against accidents, not against the widget: the frame is the security boundary (sandbox
`allow-scripts`, no network), as today.

## 3. The tree and the renderer

A node is `{t, k?, ...props, c?: Node[]}`; `k` is the key, `c` the children. Constructors are `lw.panel({title}, ...kids)` and return that
object; a prop that is not in the type's allow-list throws with the path (`view/panel[2]/button: unknown prop "onclick"`). No function
and no HTML ever sits in a node, so `JSON.stringify(tree)` is the whole truth. A button has `act` (a string) and `arg`; the app has
`update(state, {a, arg}, fx)`. `fx.call(tool, args)` is `own.call` with errors thrown and a cut answer reported; `fx.latest(key, promise, then)`
lets the newest request per key win (a stale answer is dropped: the hand-made `gen` counters of llmwiki go away).

Node types (25). Texts are strings or `"@key"` (section 7). Every text prop goes through `lw.mask` unless `raw:true` (default off).

| Type | Props | Used for |
|---|---|---|
| `topbar` | `title, tabs[{id,label,badge}], cur, act, right[]` | the bar that is always on top: sticky, 44 px, scrolls sideways on a phone |
| `panel` | `title, open?, fold?` | a section with a title; `fold` makes it a disclosure |
| `title` | `text, level 1..3` | headings (level 1 only once per page) |
| `label` | `text, tone` | one line; `tone` is `ok warn bad dim accent` |
| `text` | `text, wrap` | multi-line block, `white-space:pre-wrap`, replaces `pre` |
| `note` | `text, tone` | a sentence like the `note()` in all five widgets |
| `chip` | `text, tone, hint` | pill, delivery badge, tier |
| `button` | `text, act, arg, tone, disabled, busy, ask` | 44 px; `ask:true` = press twice (index all, stop) |
| `switch` | `text, on, act, arg, disabled` | `role=switch`, `aria-checked`, the connectors on/off |
| `search` | `ph, v, act, wait_ms 300, secret` | debounced; `secret:true` = password field, write only, value never kept in the tree |
| `select` | `opts[[v,label]], v, act` | 44 px |
| `table` | `cols[{id,label,tone}], rows[{k,cells,act,arg,more}], empty` | a row folds into a card under 480 px; `more` is the opened detail node |
| `tiles` | `items[{k,label,value,hint,tone}]` | the counters of llmwiki, `repeat(auto-fit,minmax(min(100%,140px),1fr))` |
| `bars` | `rows[{k,label,v,max,text,tone}]` | the lint bars |
| `heatmap` | `rows[], cols[], cells[[n]], max, tone, title` | the 7 x 24 calls grid; divs with `title` and a text alternative |
| `list` | `c: row[]` | list of rows |
| `row` | `act, arg, c` | a whole row is one 44 px button when `act` is set |
| `link` | `text, href` | https only, `rel=noopener`, new tab |
| `kv` | `pairs[[k,v]]` | key and value lines of the server cards |
| `diagram` | `kind, data, alt?` | section 4 |
| `canvas` | `id, h` | escape hatch for graphify's force graph over the node cap; the widget draws through `lw.canvas(id, fn)`, the tree holds only the id |
| `thread` | `stick:"bottom", empty, c: bubble[]` | Chat: `role=log`, `aria-live=polite`, keeps position when the user scrolled up |
| `bubble` | `from "you"/"client"/"system", name, ts, state, text` | Chat message; `state` is `sent read lost reply`, drawn as a chip |
| `inputrow` | `ph, v, act, max 2000, left, disabled, why` | Chat input: Enter sends, Shift+Enter is a newline, counter `18/20 free` in `left`, `why` replaces the box when not paired |
| `log` | `lines[{k,ts,kind,tone,text}], stick, max 500, paused` | Live: kinds `start end err gap`; only the last 500 lines are in the DOM; `paused` shows "N new" when scrolled up |

Chat tab and Live page (CHAT.md sections 4 to 6) need exactly: `topbar` with the Chat tab first, `select` for the session, `switch` for
"chat on" and "names only", `thread`/`bubble`/`inputrow`, `log`, `note` for the "no ack" line, `chip` for the badge, `button` 44 px. A
live source is `app.sub(state, push)` returning an unsubscribe function; the Live page passes an `EventSource` there. These two pages run in
the trusted shell page, not in a frame: `lw.mount(element, app)` serves both places, the CSP of the frame does not apply there.

Renderer rules (each is a test, section 8): `document.createElement` only for a fixed tag table (div, span, button, input, select, option,
table, thead, tbody, tr, th, td, a, details, summary, and svg tags inside `diagram`); text only through `textContent`; attributes only
from a fixed list (`role`, `aria-*`, `title`, `type`, `placeholder`, `value`, `href`, `rel`, `target`, `tabindex`, `data-k`); `style` only
through `style.setProperty` of a custom property name from the theme, never a CSS string built from data; patch by key, so a re-render keeps
the same element, the focus, the caret and the scroll (llmwiki `go()` empties the view with `textContent = ''` and rebuilds, today).
44 px: class `lw-t` gives `min-height:44px;min-width:44px` to every node with `act`, input and select. 360 px: one column, no width above
360 px in the generated CSS, tiles and tables reflow, `@media(max-width:480px)`. Keyboard: native buttons (Enter and Space), roving focus
with arrow keys inside `list` and `table`, Escape clears a `search`, `/` focuses the first `search`. No animation in the core
(reduced motion is then trivially met).

Snapshot text (the tree printed, one node a line, props sorted, strings quoted, 2 spaces a level), a shape (written by hand for this design, not the output of a run):

```
panel k=pages title="pages"
  search ph="search pages" v="" act=find wait_ms=300
  table cols=[page,size,in,out,date]
    row k=bubblewrap act=open arg=bubblewrap
      cell "Bubblewrap"  cell "0.1 KiB"  cell "1"  cell "2"  cell "2026-12-23"
  note tone=dim "Links, sizes and backlinks are counted over the newest 60 of 75 pages"
```

## 4. Diagrams drawn by the library

How the existing tools work (read from their docs through context7 and deepwiki on 2026-12-24, no source copied):
mermaid draws a flowchart with a layout engine: ELK by default since v12 and the older dagre by option; labels may carry sanitized
HTML (DOMPurify), which is the part this design does not want. Its sequence diagram uses no graph layout: actors get an x from their
widths, messages go down a shared vertical position, each message measured. dagre runs four phases: cycle removal (DFS feedback arcs, or
the Eades-Lin-Smyth greedy), ranking (network simplex by default, longest path as an option), ordering (barycenter sweeps over the layers,
keeping the best crossing count), coordinates (Brandes-Koepf). Licenses read from the LICENSE files on GitHub today: mermaid MIT, dagre MIT,
d3-dag MIT, elkjs and ELK EPL-2.0, d2 MPL-2.0. Nothing is copied; the code is written from the published phase names, simpler, and ELK
and d2 are not reused (size 1,649,276 bytes for elk.bundled.js, weak copyleft not analysed).

`lw-diagram.js` registers `diagram` kinds. Each kind is a pure `layout(data) -> geometry` (testable with no DOM) and a `draw(geometry)` that
builds SVG with `createElementNS` from a fixed tag list (`svg g rect path text line title desc marker`), numbers through `Number().toFixed(1)`,
text through `textContent`. Colours come from the tokens by class (`var(--card)`, `var(--line)`, `currentColor`), never literals.

| Kind | Input | Layout | Cap | Lines (guess) |
|---|---|---|---|---|
| `graph` (flowchart, module graph from graphify, skill flow) | `{dir TB/LR, nodes[{id,label,tone,act}], edges[{from,to,label,tone}]}` | layered: DFS back edges reversed; longest-path ranks plus one pull-down pass; dummy nodes for edges over 1 rank; 4 median sweeps keep the order with the fewest crossings; x by neighbour mean with left and right packing, 2 passes; edges as cubic paths through the dummy points; label width from `measure()` (canvas in a browser, 8 px a character in tests) | 120 nodes, 300 edges, label 40 chars | 230 |
| `sequence` (session, gateway, server calls) | `{actors[{id,label}], msgs[{from,to,text,kind,ok}]}` | actors in a row, one row per message, 28 px plus label height, self-call loop, reply dashed | 12 actors, 200 messages | 80 |
| `tree` (hierarchy, skills tree) | `{id,label,c}` | indent tree, one row per node, leaves left | 400 nodes, deeper levels folded | 50 |
| `chart` (bar, line, sparkline) | `{kind,series[{name,pts[[x,y]]}],x,y}` | nice ticks (1, 2, 5 steps), polyline, bars | 500 points | 70 |

Not included: class, state, ER, gantt, pie, git graph, mind map (mermaid has them; no widget asked, NOT asked of the user). `heatmap` is a
core node (divs), not a diagram. Above the cap the diagram draws the 120 nodes of highest degree, says "N more hidden" as a `note`, and
the text alternative still lists all. Node boxes are at least 44 px high so a node with `act` is a touch target. Accessible text
alternative: every `svg` has `role=img`, `<title>`, `<desc>` and next to it a `details` holding the same data as text, built by one shared
`alt(kind, data)` (graph: one line `A -> B: label` per edge plus lonely nodes; sequence: numbered lines; tree: nested list; chart: a table of
values). The snapshot of a diagram is that alt text plus a geometry table (`id x y w h`), so a test needs no pixels. Time for 120 nodes and
300 edges: NOT MEASURED, guess below 50 ms; the phase 4 gate measures it with `performance.now()` in deno and fixes the cap from the number.

## 5. Test side

`lw-test.ts` is imported by every widget test (relative path, no network: `../../../mxp-core/web/lw-test.ts` from `crates/adapters/MAIN/NAME/`,
`../../mxp-core/web/lw-test.ts` from `crates/adapters/gitlab/`; deno `--allow-read`, NOT CHECKED inside the codemode sandbox with another
cwd, the `dfile` snippet runs with cwd = repo root like the widget tests today). It exports:

- `FakeDoc`: elements with `style.cssText`, `dataset`, `setAttribute`, `createElementNS`, `append`, `focus`, `all()`, `find(type, text)`, and
  setters that throw on `innerHTML`, `outerHTML`, `insertAdjacentHTML`, `srcdoc` (the behaviour of the 5 private copies, once).
- `loadLw(doc)`: evaluates the two library scripts in a `Function` with the fake globals, as the widget tests do today with `new Function`.
- `mockOwn(handler)`: `own.call` with scripted answers, returns the call log; an `Error` from the handler becomes `{isError:true}` like the
  gateway; `own.on`; a virtual clock (`tick(ms)`) so debounce and `wait_ms` are exact, no `setTimeout(60)` sleeps.
- `run(widgetSource | fn, {arg, handler})` -> `{tree(), text(), press(act, arg), type(act, text), key(name), calls, root}`; `press` finds the node
  in the tree by `act`, not by its position in the DOM.
- `snap(tree)`, `expectSnap(name, text)`: compares with `widget.snap` next to the test; `LW_UPDATE=1` writes `widget.snap.new`, never over the
  old file (rule: no delete, review the diff, `mv`).
- `assertPhone(tree)`, `assertTextOnly(doc)`, `assertNoSecret(doc, values)`, `assertReadOnly(calls, allowed)`: the helpers that four or five test
  files copy today.
- `renderText(tree, width)`: the tree as plain text lines for a terminal (the lazytui idea): `deno run lw-test.ts --text widget.js` prints a
  widget with the mock server, so an agent sees a page without a browser.

One command: `deno test --no-check --allow-read crates/mxp-core/web/` and per widget the existing `dfile` snippet. Type check:
`tsc --noEmit --allowJs --checkJs --strict --target es2022 crates/mxp-core/web/lazywebui.js` (flags only, no config file).

Debug and hot reload (dev only): a widget opened at `#w-NAME/_lw` shows `lw.dump()` (the snapshot text of the current tree), the last 50 calls
(tool, argument bytes, ms, ok, answer cut or not, text masked) and the tokens in use; about 40 lines in the library. Hot reload: with `?dev=1` the
shell polls `GET /v1/widgets/NAME` every 2 s, compares the text and rebuilds the frame when it changed (about 15 lines in the shell). Off otherwise.

Real browser later (not run now; the playwright MCP is installed, it has its own browser, the user's browser is never used): a codemode snippet
starts a deno file server on 127.0.0.1 with a random port (never 9191 or 9192) that serves `web/` and a fixture page with the mock `own`,
sending the same CSP as `BOOT` as an HTTP header. Then `browser_navigate`, `browser_resize` to 360 x 800 and 1280 x 800, `browser_evaluate`
reads `getBoundingClientRect()` of every `.lw-t` (height at least 44), `getComputedStyle(root).fontFamily` and `document.fonts.check()`,
`browser_console_messages` must hold zero CSP errors, `browser_press_key` drives Tab, Enter, Escape, `browser_take_screenshot` per theme.

## 6. Themes and fonts

Theme file `web/themes/NAME.json`, plain data, at most 80 lines and 8 KB with the font data excluded:

```
{"name":"matrix","scheme":"dark",
 "colors":{"bg":"#000600","fg":"#00ff41","dim":"#00aa2d","card":"#002409","line":"#9d4edd","ok":"#00ff41","busy":"#d2ff00",
           "bad":"#ff463c","cold":"#00aa2d","start":"#beffcd","bar":"#002409","sel":"#00ff41"},
 "font":{"family":"Fixed6x13","fallback":"monospace","size":13,"line":13,"size_phone":26,"src":"data:font/woff2;base64,..."},
 "shape":{"radius":0,"gap":6,"pad":6,"touch":44}}
```

Tokens: the 10 names the widgets use today plus `bar` (top bar background) and `sel` (selected row or tab); `font`; `shape`. `touch` below 44
is clamped to 44. `dark.json` repeats today's `:root` values exactly (`--bg:#0e1116` and the rest; a test compares the two, so phase 3 changes
nothing on screen). `matrix` takes the colours of lazytui `lt_theme_matrix` (read in `theme.c`: background RGB 0,6,0, text 0,255,65, accent
190,255,205, warn 210,255,0, error 255,70,60, frames purple 157,78,221). `modern.json` has `schemes: {light, dark}` chosen by
`prefers-color-scheme` or the user's switch, system font stack, radius 8, gap 12, pad 16; its colour values are chosen in phase 3 under the
same contrast rule. Contrast rule, measured today on `#000600`: matrix text 14.99:1, lazytui's own dim `#005a18` only 2.41:1 (below the 4.5:1 of
WCAG AA), so `dim` is `#00aa2d` at 6.62:1; bad 6.04, busy 17.59, purple frame 4.45 (a line, not text). Today's dark theme: dim 5.25, text
13.82. A test computes the ratio of `fg`, `dim`, `ok`, `busy`, `bad` against `bg` and `card` for every theme file and demands 4.5.

Loading: the shell lists themes with `GET /v1/web/themes` (the three built in, plus `*.json` in a `themes/` folder next to `servers.toml`, so
someone adds a theme by dropping one file). The pick is kept in the shell's `localStorage` (frames have no storage), applied by the shell to its
own page and sent to frames in `init` and later as `{t:"theme"}` (1 new line in `BOOT`: it replaces the text of `<style id=th>`). The library
validates a theme before use: a colour must match `#rgb|#rrggbb|#rrggbbaa`, numbers are numbers within limits, `family` is `[A-Za-z0-9 _-]{1,40}`,
`src` must start with `data:font/woff2;base64,` and be at most 16 KB, other keys are rejected. Variables are set with `style.setProperty`; the
`@font-face` text is built from the validated fields only, so a theme cannot inject CSS or run code. The core has no colour literal and no font
name: a test greps both library files for `#[0-9a-f]{3,8}`, `rgb(`, `hsl(` and font family words.

Bitmap font path, run today as a prototype (script kept at `target-dev/lazywebui-design/font/pcf2woff2.py`, 38 lines): `PIL.PcfFontFile`
(Pillow 13.0.0) reads the bitmaps of `6x13-ISO8859-2.pcf.gz` (4,557 bytes, installed, from the `xorg-fonts-misc` package); fontTools 4.68.0
`FontBuilder` writes a TTF whose glyphs are squares (one rectangle per run of set pixels, 100 units a pixel, em 1,300 units, advance 600);
`woff2_compress` (installed) packs it. Result: 191 glyphs, TTF 29,500 bytes, WOFF2 3,120 bytes, 4,160 base64 characters. fontTools' own WOFF2
writer needs the `brotli` module, which is not installed, hence the binary. All 18 Polish letters are present (ISO8859-2 slots checked, `ł`
and `ą` printed as pixels). No `pcf2bdf` or `bdftopcf` on the machine. Limits: Latin-2 only (no box drawing or katakana; the Unicode file
`6x13.pcf.gz`, 72,390 bytes, needs a PCF reader for its 16-bit table: not done); rendering in a browser, sharpness at a device pixel ratio
other than 1, and `font-smooth` support are NOT CHECKED; sizes are 13 px and 26 px only (`size_phone`). License: `LICENSE.font-misc-misc`
in `/usr/share/licenses/xorg-fonts-misc/` was read and says "Public domain font. Share and enjoy."; the same words are in the COPYRIGHT property
of the 6x13-ISO8859-2 file. That 6x13 belongs to that sub-package is likely, NOT CHECKED against the upstream tree. The generated font must keep that
notice in its name table (the prototype does not yet).

CSP: `BOOT` gets `font-src data:` and nothing else (`default-src 'none'` stays, no `connect-src`, so the library cannot send anything). Without
it the browser blocks the `data:` font and the widget keeps the fallback font; red test below. Google Fonts: not supported by default, the
reasons are in the ROADMAP row (the IP leaves the machine, the CSP forbids it, offline use breaks). A self-hosted OFL font goes in as a
`data:` URI in a theme the same way (104 OFL fonts found by `mediactx.fonts`, per the row). A Google-hosted option would need `font-src
https://fonts.gstatic.com` and `style-src https://fonts.googleapis.com` and is NOT designed.

## 7. Translation

One table `web/i18n.tsv`, the format of lazyUI-rs (read in its `src/i18n.rs`): header `key<TAB>en<TAB>pl`, `#` comments, escapes `\n \t \\`,
`{name}` placeholders, plural keys `files#one files#few files#many files#other`. `t(key, args, n)` looks up `pl-PL`, `pl`, `en`, then returns
the key itself and records it in `lw.missing`. In a tree a text starting with `@` is a key, resolved at render time, so changing the
language re-draws with no rebuild and a snapshot is taken in `en`; `@@x` is the literal `@x`. Texts that come from a server or a tool are
never keys and never translated. Polish plural: 1 is `one`, last digit 2 to 4 except 12 to 14 is `few`, else `many` (10 lines). Language:
`navigator.language` if the table has it, else `en`; a switch in the top bar; kept in the shell's `localStorage`. Keys are named
`owner.thing` (`llmwiki.hint`). Size: NOT COUNTED, guess 250 keys for five widgets and the shell, about 30 KB with `pl`.

Build-time auto-translation: a codemode ts snippet `lw-translate` (about 70 lines, guess). It reads `i18n.tsv`, takes the rows whose `pl` is empty
in batches of 30, and asks `adapters.models.ask(prompt, opt)` (the adapter exists: its functions are `ask best budget configure council
list research score stats`, read from its source). Only providers the user lists as free are used (`models.list()` shows which are keyed;
whether `ask` can be limited to free ones by itself: NOT CHECKED, the snippet filters by an argument). The prompt fixes the rules: keep
`{placeholders}`, `@`, `\n`, tool and server names unchanged, short UI wording. Checks on each answer: same placeholder set, same escapes, not
empty, length at most 2.5 times the English. It writes `i18n.pl.new.tsv` (new name, never over the old file) and prints `key | en | pl` for
review; a person or agent reads it, then `mv`; the commit is the user's. The `en` column is the source and is never edited by the script. At run time
the dashboard sends no text anywhere: a test greps the library for `fetch`, `XMLHttpRequest`, `WebSocket`, `EventSource` (the shell may use
`EventSource` for Live; the library itself must not), and the frame CSP has no `connect-src`.

## 8. Tests, each with the failure it has today

`lazywebui.test.ts` (about 200 lines) and `lw-diagram.test.ts` (about 150); the last column is why the test is red or impossible today.

| # | Test | Failure today |
|---|---|---|
| 1 | a view result survives `JSON.stringify` and has no function value | no tree exists: a widget's output is DOM calls, only a fake DOM can see it (5 private copies, 287 helper lines) |
| 2 | each of 25 types rejects an unknown prop and an unknown type, error names the path | a typo in `className` or `style` is silent in the 5 widgets |
| 3 | hostile strings (`<img src=x onerror=1>`, `</script>`, `javascript:`) make no element outside the tag table; fake doc throws on `innerHTML` and friends | the check lives in 4 test files separately; gitlab guards by an `ATTR` list in the widget itself |
| 4 | one mask vector set (token, `key=value`, PEM block, 28+ char random run) is hidden in every text prop; paths and hashes are not | `mask` has 3 definitions (graphify, mem0, llmwiki) and none found in codemode and gitlab |
| 5 | every node with `act`, `input`, `select` has class `lw-t`, CSS gives 44 px; diagram nodes at least 44 px | `assertPhone` copied in 4 files, reads inline strings |
| 6 | no width above 360 px in generated CSS; table folds to cards at 480 px | same copies |
| 7 | keyboard: Enter on `search` fires `act`, Escape clears, Enter on `inputrow` sends, Shift+Enter inserts a newline, arrow keys move in `list`, focus survives a re-render by key | no widget test covers a key; Chat has no input at all |
| 8 | re-render with the same keys keeps the same element objects (focus, scroll) | llmwiki `go()` sets `viewEl.textContent = ''` and rebuilds on every tab and answer |
| 9 | two searches, the older answer arrives last: the state shows the newer | hand-made `gen` counters in llmwiki and others |
| 10 | an answer with `\n[cut:` yields `cut:true` and a visible note | `noCut` exists in llmwiki only |
| 11 | route table: `overview`, `pages|WORDS`, `overview|WIKI`, a link tab | each widget parses `own.arg` itself |
| 12 | theme validation: bad colour, `}` or `url(` in a value, remote font `src`, `touch` 30, a 40 KB font: rejected or clamped; 3 shipped themes pass; contrast 4.5:1 | no theme file, no validation |
| 13 | rendered with each theme, the frame style holds that theme's variables and its `@font-face`; in a real browser `fontFamily` equals the theme font | the shell font is `ui-monospace`, not the matrix font |
| 14 | the library files hold no colour literal, font name or network word | the rule of the row is not enforced anywhere |
| 15 | the `BOOT` string contains `font-src data:` and no other new source | the CSP has no `font-src`, a data font is blocked |
| 16 | catalog parse (escapes, placeholders), plurals 1, 2, 5, 12, 22, lookup chain, `@key`, `@@x`; every `@key` in the sources is in the `en` column | all texts are inline English in five widgets and the shell |
| 17 | a missing key shows the key and lands in `lw.missing`; the suite fails when `missing` is not empty after the snapshot run | an untranslated text is invisible today |
| 18 | `dump` and the `_lw` route show the tree and the last 50 calls, masked | no way to see a widget's state without a browser |
| 19 | `widget-scope.test.ts` runs library + widget as two scripts; no widget redeclares `lw`; a migrated widget has no top-level name | it runs the widget alone and guards 6 names |
| 20 | graph layout is deterministic (same input, equal geometry), a cycle `A->B->A` terminates, boxes in a rank do not overlap, edge ends touch their nodes, all inside the viewBox | no layout exists; graphify draws a force graph on canvas only |
| 21 | 121 nodes draw 120, say "1 more hidden", and the alt text lists 121 | no cap, no alt text on graphify's canvas (zero text for a screen reader) |
| 22 | every diagram has `role=img`, `<title>`, `<desc>`, a `details` text alternative with every edge or message | none |
| 23 | sequence order, 12 actor and 200 message caps, chart ticks (0..97 gives 0, 20, ..., 100), hostile labels stay text | none |
| 24 | `lw-translate` on a 3-row fixture with a fake `models.ask`: placeholders kept, nothing overwritten, bad answers listed | no script exists |

## 9. Migration

Order, smallest first, each phase ends with the old test names still passing (same tool calls in the same order, checked from the mock's
call log) and a snapshot per view. Old widgets keep working during all phases because: the library is only an extra script defining one name,
the shell still sends the whole stylesheet in `css`, and the theme variables are the same 10 names; each widget moves in one commit; before
each phase the old file is copied to `target-dev/lazywebui-design/` (a rule of this work, nothing is deleted); parser functions and the
`__test` export stay, so parser tests do not change.

| Phase | Work | New lines (guess) | Gate |
|---|---|---|---|
| 0 | Chat subset of the library (constructors, renderer, `thread bubble inputrow log topbar panel button label note chip switch select`, mask, `t()`), `lw-test.ts`, `dark.json`, `/v1/web` route, `BOOT` +6, scope test | 650 + 250 + 40 + 36 Rust and shell + 120 tests | tests 1 to 10, 19 green; CHAT.md phase 1 can build on it |
| 1 | llmwiki 233 -> about 150; test 328 -> about 190 | | 7 old test names green, innerHTML 0, top-level names 0, 3 snapshots, call log equal |
| 2 | mem0 219 -> about 140; test 322 -> about 190 | | same gate, 3 snapshots |
| 3 | `matrix.json`, `modern.json` (+ `dark.json` check), font embed, CSP, theme picker, `i18n.tsv`, `lw-translate`, `lw-font` snippets | 70 + 75 + 15 + 120 + 45 | tests 12 to 17, 24; one browser look per theme |
| 4 | `lw-diagram.js` + its tests; first use: a `graph` for graphify's module links | 480 + 150 | tests 20 to 23, time measured, cap fixed from the number |
| 5 | codemode 405 -> about 270, test 454 -> about 280; gitlab 455 -> about 300 (its 20 lines of `.gf-*` CSS become tokens), test 221 -> about 140 | | same gate per widget |
| 6 | graphify 689 -> about 480, test 255 -> about 190; canvas stays only above the node cap | | same gate; the projects page tests unchanged |
| 7 | the shell: Overview, Rules, Chat, Live as `lw` views; `dashboard.html` shrinks to a loader; about 700 lines of views (guess +-40%) | | only after 1 to 6 are accepted; not designed further here |

Totals (guess +-30%): widgets 2,001 -> about 1,340 lines (-33%); widget tests 1,580 -> about 1,000 (-37%); new: 1,230 browser library, 250
test side, 350 library tests. Before 3,581, after about 4,170: about +590 lines (+16%). The library does not make the code smaller; what it
buys is a themeable look, translation, diagrams without mermaid, a tree to assert on, and Chat and Live at a smaller cost than a sixth hand-made UI.
Deno and tsc versions are the ones installed (2.9.8, 6.0.3); `deno bundle` exists but is not needed.

## 10. Open questions, each with the default I would take

1. Do the library's own tests, the themes and the table count in the 3-file, 1,500-line rule? Default: no, only `lazywebui.js`, `lw-diagram.js`, `lw-test.ts`.
2. Polish UI texts wanted now, or English only? Default: English first, `pl` filled by `lw-translate`, switch in the top bar.
3. Matrix frames purple as in lazytui, or green? Default: purple lines, green text.
4. Font coverage: ISO8859-2 only (191 glyphs), or convert the Unicode 6x13? Default: ISO8859-2.
5. A text syntax for diagrams (`A --> B`)? Default: no, data only; a 15-line helper later if an agent wants to write them.
6. Node cap 120? Default: 120 until phase 4 measures.
7. Theme and language per browser or per dashboard? Default: per browser, in the shell's `localStorage`.
8. Chat and Live inside the shell page, not in frames? Default: yes, they are trusted code.
9. Strings of third-party widgets: shared table only, or a table inside `widget.js`? Default: shared table, an unlisted text stays English.
10. Drop-in themes from a folder next to `servers.toml`? Default: yes, validated as in section 6.
11. Global name `lw` or `lazywebui`? Default: `lw` (shorter in widgets; one name guarded either way).
12. JavaScript with JSDoc or TypeScript source plus a generated file? Default: JavaScript with JSDoc.
13. A real-browser run in the routine checks? Default: manual at the end of phases 3 and 4, through the playwright MCP, not in `ctest`.
14. Keep graphify's canvas force graph above the cap? Default: yes, as the `canvas` node.

## 11. What was not checked

Any browser behaviour (font rendering, CSP effect, tap targets): NOT CHECKED, no browser was opened. Run time of the layout: NOT MEASURED.
The line counts of the new files and of the migrated widgets are guesses. `rest.rs` routing beyond the `/v1/widgets/{name}` and
`include_str!` lines was not read. lazyUI-rs: only its README, `i18n.rs` header and `references/rune.md` were read; its `tree` JSON field
names are quoted from that reference, the command was not run, so tree compatibility is a later goal (a `to_lui` export), not a claim.
The `models` adapter was listed, not called. Confidence: high on the measured numbers and the delivery mechanism, medium on file sizes and
the layout plan, low on anything that needs a browser.
