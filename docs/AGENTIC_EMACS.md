# agentic-emacs: an Emacs profile that models drive

Status: design, 2026-12-24. Nothing is built. Every number below was measured on this machine on 2026-12-24 with a
probe profile under `target-dev/agentic-emacs/probe/` (kept, not committed), unless the line says NOT CHECKED.
One machine, one run per measurement unless a count is given, so read timings as orders of magnitude.

The wish (user, 2026-12-24): a separate Emacs profile named `agentic-emacs` where the model works (magit, licence
tools, docs, eglot, boilerplate, whatever helps a model), while the user keeps their own editor. Other models than
Claude must be able to use it. LSP, gitforge and maybe mediactx may become parts of it over time, but mediactx and
gitforge stay as they are, because people without Emacs use them. Nothing is removed. Vim, VS Code and Codium are out of
scope (contributions welcome). Boil stays its own adapter. In the app adapter order (user) emacs comes first, so this is
the first adapter in `crates/adapters/apps/emacs/` (the folder exists, empty).

## Summary

- Emacs 31.1 is installed with native compilation, tree-sitter support, sqlite and libxml. eglot, flymake, project, xref,
  imenu, org (with ox-md and ox-html), vc, ediff and treesit are built in. magit, tempel, yasnippet, markdown-mode,
  wgrep: not in a clean `-Q` Emacs (0 of 9 names tried were found).
- A separate profile works: `emacs --batch --init-directory=DIR` starts in 50 to 54 ms (14 runs), reads no file of the
  user's profile, and runs unchanged inside the codemode sandbox and inside a fresh `bwrap` with the network off.
- 18 packages installed into that profile in 40 s and 20 MB; 17 are GPL-3.0-or-later by header, 1 is MIT. All carry a
  git commit in their package file, so pinning to commits works from data we already have.
- Recommended driver: one `emacs --batch` process per call under `bwrap` for every stateless tool (about 0.1 to 0.6 s
  with packages loaded), and one own daemon with its own socket only for `lsp`. A daemon cannot live inside a codemode
  call (measured: killed at the end of the call), so the adapter must be its parent.
- Gate before phase 2: after phase 1 compare token cost and latency of 5 real jobs with and without the adapter. How
  sure am I that it pays beyond LSP and licence headers? About 60 percent; magit reads add little over gitforge.

## 1. What is installed now

| Item | Measured | How |
|---|---|---|
| Emacs | GNU Emacs 31.1, pacman `emacs 31.1-2`; native-comp yes, treesit yes, sqlite yes, libxml yes, json yes, gnutls yes | `emacs --version`, `emacs --batch -Q --eval` |
| Built in, found by `locate-library` | eglot, flymake, project, xref, eldoc, imenu, org, ox-md, ox-html, ox-latex, ox-odt, vc, ediff, smerge-mode, tempo, transient, jsonrpc, editorconfig, copyright, lisp-mnt, rust-ts-mode | 21 of 21 tried |
| Not found in a clean Emacs | magit, yasnippet, tempel, consult, vertico, markdown-mode, rg, wgrep, gptel (and company, corfu, dash, licenses, spdx, reuse, ox-pandoc) | 0 of 9 main names; 0 of 16 total |
| tree-sitter grammars | 0 of 11 found (rust c python bash json toml markdown elisp javascript typescript yaml); the library `libtree-sitter.so.0.26` is installed | `treesit-language-available-p` |
| Language servers on PATH | clangd, rust-analyzer, gopls, typescript-language-server, bash-language-server, marksman: 6; not found: pyright, basedpyright, ruff, taplo, lua-language-server | `command -v` |
| Other tools | git, gh, rg, fd, shellcheck, cc, make, uv, node, python3, bwrap 0.13.1 present; pandoc, zip, pdflatex, aspell, hunspell, reuse, scancode, licensee, ctags absent | `command -v` |
| The user's own profile | names only, read-only listing: 46 entries in its `elpa` folder, among them magit, tempel, consult, vertico, markdown-mode, wgrep, with-editor; no yasnippet. Not opened, not loaded, not changed | `ls` |
| A running Emacs | none seen, but the sandbox has its own process list, so NOT CHECKED whether the user's Emacs runs | `pgrep` |

Sandbox facts (codemode run): `$HOME` is read-only (a write failed with `Read-only file system`), the working folder is
writable, `/tmp` is a tmpfs. Emacs batch ran there 7 of 7 times.

## 2. Profile layout, packages, licences, pins

The profile lives in the MXP data folder, not in `~/.config/emacs` and not in `~/.emacs.d`:

```
$XDG_DATA_HOME/mxp/agentic-emacs/        (default ~/.local/share/mxp/agentic-emacs/)
  profile/            --init-directory points here: init.el, early-init.el, lisp/mxp-agentic.el, elpa/, tree-sitter/
  packages.lock       one line per package: name, git url, 40-char commit, licence id
  run/                mode 700, holds the daemon socket `mxp-agentic`
  backups/            copy of every file before an edit, by date
  var/                writable state: eln-cache, eglot logs (the only writable part of the profile)
```

The repository ships only the skeleton (`init.el`, `lisp/mxp-agentic.el`, `packages.lock`, installer) under
`crates/adapters/apps/emacs/profile/`; an install step copies it and builds `elpa/` from the lock. `user-emacs-directory`
becomes the profile folder (printed back as that path, measured). The user's editor (frost, or any Emacs) never reads it.

Writes: a normal run wrote 0 files under the profile (checked with a marker file after two tool runs), so the profile can
be mounted read-only and `var/` bound writable. That `eln-cache` and native compile land in `var/` is NOT CHECKED.

### Package list (installed in the probe, 40 s, 20 MB, 18 packages with dependencies)

Licence is read from the package header (SPDX line where one exists, otherwise the "GNU General Public License ...
either version 3 ... any later version" text, which I read as GPL-3.0-or-later). Commit is the 12-character prefix
stored in the package's `-pkg.el` on 2026-12-24; the lock keeps 40 characters.

| Package | Why it is in | Licence (source) | Commit |
|---|---|---|---|
| built in: eglot, flymake, project, xref, imenu, org, vc, treesit, jsonrpc | LSP client, diagnostics, project root, outline, export | GPL-3.0-or-later, as part of Emacs; header of each file NOT CHECKED | Emacs 31.1 |
| magit 20261208.925 | status, diff, log views | GPL-3.0-or-later (SPDX) | f9c653858739 |
| magit-section, with-editor, llama, cond-let | magit dependencies | GPL-3.0-or-later (SPDX) | 602760478f6d, 160c8cfe18ca, 6850d0c91b62, 09292a770014 |
| tempel 20260705.1258 | templates as plain data, first choice | GPL-3.0-or-later (text) | c5fdc3806b48 |
| tempel-collection | 72 `.eld` template files; 24 templates found for C | GPL-3.0-or-later (text) | 5b9dd2385c97 |
| yasnippet, yasnippet-snippets | 2,456 snippet files for 124 modes (9.8 MB of the 20 MB) | GPL-3.0-or-later (text); licence of each snippet file NOT CHECKED | dd570a6b2236, 606ee926df68 |
| markdown-mode | outline and edits of Markdown | GPL-3.0-or-later (text) | 7cecdebb7226 |
| wgrep | edit many files from search results (replace with preview) | GPL-3.0-or-later (text) | b4d69280d8a6 |
| lice | 16 licence texts, inserted as a header in the comment style of the mode (MIT header in 25 ms) | GPL-3.0-or-later (text); last release 2022 | 0b69ba540571 |
| spdx | SPDX id data (release 2026-11-25), `spdx-insert-spdx` | GPL-3.0-or-later (SPDX) | 53396ac5c357 |
| license-templates | more licence texts, not yet tried | GPL-3.0-or-later (text) | c53a4e9f748b |
| devdocs, request | docs lookup from devdocs.io, needs the network, off by default | GPL-3.0-or-later (text) | 4b4fa0c97f7b, 6f419b5cdd2d |
| flymake-shellcheck | diagnostics for shell files without a language server (shellcheck is installed) | GPL-3.0-or-later (text) | 1ad9acb599e6 |
| apheleia | format with external formatters, optional, phase 3 | MIT (SPDX) | 3a837640d1b1 |

Not in, with the reason: consult, vertico, corfu, company (interactive menus, no value for a batch driver); gptel
(model calls inside Emacs duplicate MXP); magit-forge (duplicates gitforge, needs a sqlite database and tokens); lsp-mode
(eglot is built in and needs no node or python helper); treesit-auto (grammars are installed by our own script).

GPL and MXP: the profile is GPL software that MXP starts as a separate process and talks to over argv, a JSON file and
a socket. Nothing is linked and no GPL source is copied into the MXP tree (MIT), so using it is fine. This is my reading,
about 85 percent sure, not legal advice; the lock file records each licence so an audit is one `rg`.

Pinning. `packages.lock` pins each package by git url and commit. Install = `git clone`, `git checkout COMMIT`, then
`package-vc-install-from-checkout` (NOT CHECKED, the probe used the MELPA archive). The MELPA tarball name has a version
(`magit-20261208.925`) but whether old tarballs stay online is NOT CHECKED, so git commits are the pin. A test compares
the installed commit of every package with the lock and fails on a drift. Grammars for tree-sitter need `git`, `cc` (both
present) and the network; they are pinned the same way (NOT CHECKED, `treesit-install-language-grammar` not run).

## 3. How an MXP adapter drives it

### Batch per call or a daemon

| | `emacs --batch` per call | own daemon, own socket |
|---|---|---|
| Start | 50 to 54 ms bare (14 runs). With packages: eglot 171 to 379 ms, magit 264 to 592, org-md 259 to 366, tempel 121 to 134, all seven 595 to 627 ms (3 runs each) | `--bg-daemon` 59 to 89 ms bare; loading the same seven once took 1,067 ms |
| Per call after start | 0 (every call pays the start) | 1 ms per `emacsclient --eval` (10 and 22 ms on the first two) |
| Memory | none between calls | 41.5 MB bare, 109.9 MB after loading the seven |
| State between calls | none, so no hidden buffers | yes: LSP connection, open buffers, leaks |
| Sandbox | each call under its own `bwrap`, dies with it | the daemon is one long process; its sandbox is fixed at start |
| Hung call | `timeout` kills it (rc 124, measured) | the client is killed but the daemon stays busy (measured: after a 3 s client timeout a 10 s `sleep-for` kept it busy, the next eval waited, 15 s for the whole check) |
| Clean up | exit | needs a supervisor and a watchdog |

Decision: batch for every tool except `lsp`; a daemon only for `lsp`, because a language server such as rust-analyzer
indexes for a long time (NOT MEASURED here). clangd needs no daemon: connect 467 ms, diagnostics 20 ms after the first
`flymake-start`, whole run 576 ms in a plain call and 579 ms inside `bwrap --unshare-all` (1 run each).

Daemon facts measured: (1) a daemon started inside `codemode.run` was gone in the next call (`Connection refused`, stale
socket left behind), so the adapter process must start `emacs --fg-daemon=SOCKET` itself and own it. (2) The socket folder
must be mode 700; with mode 755 Emacs exits with `not a safe directory because it is accessible by others (755)`.
(3) Start with `--fg-daemon=/abs/path/run/mxp-agentic` and `emacsclient -s /abs/path`: this never touches the default
socket folder, so the user's own server cannot be hit. (4) A stale socket from a killed daemon did not block a new start (1 run).
(5) Without DISPLAY the daemon prints a GTK warning and still works.

Request path: the adapter writes the request as JSON to a file in a tmpfs, runs
`emacs --batch --init-directory=PROFILE -l lisp/mxp-agentic.el --eval '(mxp-agentic-run "REQ")'` and reads one JSON line
from stdout (`json-serialize` is built in). The Elisp side parses with `json-parse-string` and dispatches by a fixed list
of symbols, so no request text is ever evaluated. An error inside Elisp exits 255 (measured), which the adapter maps to a
reply with the Emacs message. Open files with `enable-local-variables` and `enable-dir-local-variables` set to nil, so a
`-*- eval: ... -*-` line or a `.dir-locals.el` in an untrusted tree cannot run code (the setting is standard, the test in
section 6 is what checks it; NOT CHECKED today).

Sandbox argv (as in docs/ISOLATION.md section 2): `bwrap --ro-bind / / --bind CWD CWD --tmpfs $HOME --tmpfs /tmp --dev /dev
--proc /proc --unshare-all --die-with-parent`, the profile read-only, `var/` writable, `--share-net` only for `doc lookup`.
Measured: Emacs with the profile read-only started and ran in this shape; clangd diagnostics ran in it (579 ms). Writes
outside CWD fail, so an edit can only touch the project. rust-analyzer and gopls under this shape: NOT CHECKED.

### Tools

Nine tools, each with an `action` argument, so the tool list stays small (target at most 5,500 bytes; mediactx has
4 tools in 2,615 bytes, gitforge 6 tools in 5,059; the real number is NOT MEASURED until it is built). Text by default,
`as=json` for the same data. Positions are `file:line`, like graphify, so a result feeds `graphify.show` unchanged.

| Tool | Actions | Reply cap | Notes (measured where a number is given) |
|---|---|---|---|
| `open` | `read` (path, from, to), `info` | 8 KB, then `[cut: N of M bytes, use from=...]` | numbered lines; info = encoding, mode, project root, git state. A 3,000,000 byte one-line file loaded in 59 ms, so the cap must be ours |
| `edit` | `apply` (path, list of `old`/`new` or line ranges), `format` | 4 KB diff | dry run unless `confirm=true`; copy to `backups/` first; write through a temp file and rename |
| `search` | `grep`, `replace` | 8 KB, 100 hits | regex over the project via xref and rg; `replace` shows the diff first (wgrep) |
| `outline` | (path) | 300 entries | imenu, then LSP document symbols when a server is attached. Markdown measured: 145-line ROADMAP.md (135,901 bytes) gives 6 entries, 92 bytes; README.md 14 entries, 245 bytes; GITFORGE.md 11 entries, 286 bytes. The pseudo entry `*Rescan*` (position -99) must be dropped |
| `lsp` | `diagnostics`, `definition`, `references`, `hover`, `rename`, `symbols` | 50 items, 6 KB | rename is a dry run: sample C file, `add` to `sum`, 2 edits in 4 ms. Diagnostics sample: `5 error undeclared identifier 'y'` |
| `git` | `status`, `diff`, `log`, `blame` | 4 KB, 8 KB diff | read only; a 1-file change gave a 247-byte status and a 224-byte diff. Writes stay in `forge.change` |
| `licence` | `check`, `header`, `text` | 2 KB | `header` inserts one of 16 lice texts or an SPDX line; `check` reads headers and `LICENSE` and compares with `adapters.license` data |
| `template` | `list`, `expand` | 4 KB | tempel first (24 for C), yasnippet second (2,456 files); `expand` returns the text with fields as `${name}` or fills them from `vars`. yasnippet `main` in C expanded in the probe |
| `doc` | `export` (org to md, html), `lookup` (info, man, devdocs) | 8 KB | org to md 238 ms; the default adds a table of contents and anchors, so pass `:with-toc nil`. odt and pdf need `zip` or `pdflatex`, both absent: the error must say so |

No `elisp` tool in phase 1 to 3 (default off, see open questions). Errors have one shape, as in mediactx: what failed, then
the call that fixes it, for example `no language server for .rs in this project; installed: rust-analyzer; call lsp
action=start language=rust`. Classes: `not_found`, `timeout`, `no_server`, `unavailable` (a missing binary such as
pandoc), `cut`, `refused` (path outside CWD, local variables), `emacs` (exit 255 with the Emacs message, 2 KB max).

Timeouts: 10 s per batch call, 30 s for the first LSP connect, 10 s per LSP request (clangd connect was 0.5 s; rust-analyzer
NOT MEASURED). Inside Emacs a `with-timeout` covers waits; a busy Lisp loop is not covered (NOT CHECKED), so the adapter
also kills the process at timeout plus 2 s. For the daemon the kill is a restart (test 14).

## 4. Overlap with the existing adapters

| Adapter | What overlaps | Verdict |
|---|---|---|
| graphify (7 tools) | `outline` of one file, `search` | keep. graphify is the cross-file graph (calls, imports, 9,600 lines of Rust); `outline` is one file and also works for Markdown, Org and Elisp. The two agree on the `file:line` form |
| gitforge (`forge`, 6 tools, widget) | `git` status, diff, log, blame | keep, never remove. `git` is read only and is the lowest priority: gitforge already has the views, so magit adds little for a model (my view, 70 percent sure). Writes stay in gitforge. People without Emacs keep gitforge |
| LSP folder (empty today; roadmap row `lsp`, P2) | `lsp` tool, same five servers | replace later, in part. Same tool names and arguments (`diagnostics`, `definition`, `references`, `hover`, `rename`, `symbols`), so a model sees one vocabulary. eglot already is an LSP client, which saves the own Rust client the row proposes. The Rust `lsp` adapter stays planned as the no-Emacs path; whichever is installed answers |
| mediactx (4 tools) | `doc export` (org to md) | keep. mediactx converts documents, images, video and fonts to Markdown; the Emacs `doc` goes the other way for Org. No removal, and the Python server has no Emacs dependency |
| boil (templates, design only) | `template` | keep boil separate. boil finds and scores remote templates; `template` expands local ones by name (tempel, yasnippet). Later a boil result can be saved as a tempel `.eld` file (not designed) |
| codemode `adapters.license` | `licence` | keep as the data source (its `spdx.json` and checks); `licence header` only inserts text. Two tools must agree on the same file (test 9) |
| context7, deepwiki | `doc lookup` | keep. They stay the source for library docs; `doc lookup` covers Emacs info, man pages and optionally devdocs |
| codemode snippets (rgq, rgf) | `search` | keep. `search replace` is what snippets lack |

Order of work among the app adapters (user): emacs, blender, godot, gimp, then the rest.

## 5. How other models use it

A model sees nine plain MXP tools with JSON arguments and a one-line example in each description. It needs no Elisp, no
key chords and no buffer concept: every call names a file and a position or a pattern and gets text back. Any client that
speaks MCP through MXP (Claude, Codex, Gemini, a local model) gets the same list. Rules that make a small model succeed,
copied from mediactx: one `path` argument, short lists instead of nested options, the fixing call inside every error,
dry runs by default so a wrong first guess changes nothing, replies capped at 8 KB with the way to get the rest.

The profile is also usable by a person: `emacs --init-directory=$XDG_DATA_HOME/mxp/agentic-emacs/profile` opens the same
setup (NOT CHECKED in a window), so the model and the user can look at the same project in a separate Emacs.

## 6. Tests

Each test names the failure that exists today. Base failure for all of them: `mxp call emacs.open` returns `no server
"emacs"` (measured). Where the probe found a trap, the trap is named.

| # | Test | What it asserts | Failure today |
|---|---|---|---|
| 1 | `fake_emacs_roundtrip` | adapter plus fake emacs: `tools/list` at most 5,500 bytes, one reply per tool | no adapter; `no server "emacs"` |
| 2 | `open_slice_cap` | a 3,000,000 byte one-line file returns at most 8,192 bytes and a `[cut:` line | raw read returns all 3,000,000 bytes (Emacs loaded it in 59 ms, nothing caps it) |
| 3 | `edit_dry_run_backup` | no write without `confirm=true`; a backup exists before the write; kill during the write leaves the old or the new file whole | built-in Edit writes at once, no backup |
| 4 | `outline_skips_rescan` | imenu pseudo entry `*Rescan*` (-99) never appears in the reply | a first outline script failed with `args-out-of-range (-99 ...)` |
| 5 | `lsp_diag_needs_start` | clangd on a 6-line C file returns the error on line 5 within 5 s | without `flymake-start` the probe got an empty list after 10,015 ms |
| 6 | `lsp_rename_dry_run` | `add` to `sum` shows 2 edits, changes nothing; with `confirm=true` changes both | no rename tool (graphify cannot rename) |
| 7 | `git_read_only` | `status`, `diff`, `log` leave `.git` untouched (mtime and file list) | NOT CHECKED whether magit refreshes `.git/index`; a plain `git commit` in the probe tried to GPG-sign because of the user's global git config, so every git call sets `GIT_CONFIG_GLOBAL` and `GIT_OPTIONAL_LOCKS=0` |
| 8 | `licence_header_insert` | `header mit` in a `.c` file gives a `/* ... */` block with the year and holder; an unknown id lists the 16 ids | no tool; lice call in the probe needed the name `lice:licenses`, a wrong guess gave `void-function` |
| 9 | `licence_check_agrees` | `licence check` and `adapters.license` give the same verdict on 5 sample files | two tools with no cross-check |
| 10 | `template_expand` | tempel and yasnippet `main` for C give a `main` function; an unknown name lists the 5 closest | no tool |
| 11 | `doc_export_no_toc` | org to md has no `Table of Contents` line; `odt` without `zip` returns `unavailable` naming zip | default export adds a TOC and anchor lines (measured); pandoc, zip, pdflatex absent |
| 12 | `timeout_kills` | fake emacs sleeping 60 s is killed at timeout plus 2 s, reply class `timeout`, 0 child processes left | no adapter; a hung real run is only stopped by an outer `timeout` |
| 13 | `daemon_socket_mode_stale` | the adapter creates `run/` with mode 700, refuses mode 755, restarts over a stale socket | `emacs --bg-daemon` in a 755 folder exits with `not a safe directory`; a daemon started in `codemode.run` dies with the call |
| 14 | `daemon_busy_watchdog` | a `sleep-for 10` request: the watchdog restarts the daemon, the next request answers within 2 s | the measured client timeout left the daemon busy, the next eval waited about 7 s |
| 15 | `profile_pins_and_read_only` | installed commits equal `packages.lock`; a run leaves 0 files newer than a marker under the profile; a file with `eval:` local variable and a `.dir-locals.el` run nothing | no lock exists; the read-only part passed in the probe (0 of 2 runs wrote), the local-variable part is NOT CHECKED |

Fake-emacs path (no Emacs needed in CI): the adapter takes the binary from `MXP_EMACS_BIN`. `tests/fake-emacs` is a
shell script of about 60 lines that reads the request file path from its arguments and, by the tool name, prints a
canned JSON line, exits 255, sleeps 60 s, prints 10 MB of garbage, or prints half a line. Tests 1, 2, 3, 12 and the error
mapping of 4 to 11 run against it. Tests 5, 6, 8, 10, 11, 13, 14, 15 run against the real Emacs and clangd and are
skipped with a printed reason when `emacs` or `clangd` is missing (never skipped silently). A mutation check per test:
break the code on purpose and see the test go red, as the roadmap row on test aggressiveness asks.

## 7. Phases with line estimates

Estimates are guesses, plus or minus 50 percent, from the sizes of mediactx.py (7,041 bytes) and the 9,600 lines of
graphify; none of this is measured.

| Phase | Content | Lines |
|---|---|---|
| 0 profile | `init.el` 60, `lisp/mxp-agentic.el` with 9 tool functions 450, installer script 90, `packages.lock` 25 | 625 |
| 1 adapter, batch only | Rust shell in `apps/emacs`: bwrap argv, request file, caps, error mapping 700; `tools.json` 150; `tests/fake-emacs` 60; tests 1 to 4, 6 to 12, 15 about 600 | 1,510 |
| 2 lsp daemon | supervisor, socket, watchdog 400; Elisp side 150; tests 5, 13, 14 about 250 | 800 |
| 3 widget and extras | dashboard widget (what ran, per tool counts, daemon state) 200; apheleia format, devdocs, grammar installer 250 | 450 |
| 4 fold-in (only after the gate) | LSP names shared with the Rust `lsp` adapter, optional gitforge read views through `git` | 300 |

About 3,700 lines in all. Phase 1 alone is useful for licence headers, templates, outline and org export, and is the gate:
five real jobs, same task with the built-in tools and with this adapter, count tokens and seconds, keep the adapter only
if it wins on at least 3 of 5.

## 8. Open questions with defaults

| Question | Default if no answer |
|---|---|
| Batch or daemon first? | batch for all tools, daemon only for `lsp` in phase 2 |
| An `elisp` tool for models that know Elisp? | off; if wanted, a separate tool in a named opt-in profile, never in the default list |
| tempel or yasnippet as the main template engine? | tempel first (plain data, 72 files, readable by a model), yasnippet for its 2,456 community snippets; both ship |
| Is the profile shared with the user's frost or any Emacs? | no; separate folder, never the user's `~/.config/emacs`, never their server socket |
| Where do packages come from? | git commits in `packages.lock`; MELPA only to read the first commit ids |
| Network during install only? | yes; runs have the network off, except `doc lookup devdocs` with `--share-net` |
| Install grammars for tree-sitter? | yes for rust, c, python, bash, json, toml, markdown, yaml, pinned; skipped without `cc` |
| Is `git` (magit) worth shipping? | ship the read views last (phase 4); a gitforge read view is the first choice for models |
| Do LSP, gitforge or mediactx move into the profile? | no code moves; LSP shares names and answers through whichever adapter is installed; gitforge and mediactx stay as they are |
| Which user-level go is needed? | a yes to create the data folder profile (about 20 MB, one install run with network) and to add a `[[server]]` entry in the live `servers.toml`; nothing in the live file is touched by this design |

## 9. Not checked

rust-analyzer and gopls inside the sandbox and their start times; memory of a daemon with 3 language servers; the
install by commit (`package-vc-install-from-checkout`); grammar installation; whether magit's refresh writes `.git`;
`enable-local-variables nil` against a hostile file; `eln-cache` placement; headers of the built-in files and of the
snippet files; whether the user's own Emacs is running; the real size of `tools/list`; markdown to HTML (no
`markdown-command` looked for); the profile opened in a graphical window; a second client using the daemon at once.
In the probe, `git commit` with the user's global git config tried to GPG-sign and gpg said it created a keybox (inside the sandbox; whether that reached the real
`~/.gnupg` is NOT CHECKED, I did not list or read that folder); all probe repositories now use `GIT_CONFIG_GLOBAL=/dev/null`.

## 10. Evil as the edit language (added 2026-12-24 after the user's wish)

The user asked for evil mode and any mode the profile needs, so that the model can describe an edit as a short key string instead of sending whole files or long diffs (fewer context tokens, less boilerplate).

Measured on this machine (Emacs 31.1, probe profile, 3 runs):

- `evil` 20261116.845 (needs `goto-chg`, installed with it) installs from MELPA in about 8 s. Licence: GPL by header (a separate process, like the other 18 packages; the pinned commit goes in the package table).
- In `--batch`, `execute-kbd-macro` runs normal-mode keys and ex commands. Input `foo bar baz / line two / line three`, keys `w ciw XX <esc> j 0 dd`, then `:%s/line/LINE/g RET` gave `foo XX baz / LINE three` and the message `Replaced 1 occurrence`. Wall time 187 to 366 ms per call (first run 366 ms, then 187 and 200 ms).
- Org mode is built in (ox-md, ox-html were found in section 1); no extra org package is needed for the planned `doc` tool. Extra org packages: NOT wanted until a job needs one.

Design consequence: the `edit` tool takes `keys` (an evil key string, at most 2,000 bytes) next to the plain `replace` form. It runs in the same sandbox as every other tool, on one file, with `undo-redo` on, and answers with the unified diff (cap 4 KB) and the new line count. Nothing outside the named file is writable. Hostile cases for the test list: a key string that opens a shell command (`:!`, `:r !`), `:w otherfile`, `:e` of a path outside the cwd, `M-x` through `<f10>` or `C-x` chords, an infinite macro (`100000@q`), a 5 MB file. Each must be refused or time out at 5 s, and the file must stay unchanged on refusal.

NOT CHECKED: `evil-collection`, text objects of other packages, how keys behave in a buffer with a major mode that rebinds `RET`, tree-sitter structural edits, and whether the refusal list above can be enforced by a key allow-list instead of a block list (the allow-list is the safer default).

## 11. Package list (exhaustive first version, 2026-12-24)

Sources: the 18 packages already in the probe profile plus evil (section 1 and 10); the public dotfiles of a well-known Emacs user (Tsoding, repository `rexim/dotfiles`, read on 2026-12-24: `.emacs`, `misc-rc.el`, `org-mode-rc.el`; the repository shows no licence, so only the choice of packages is taken, no code copied; his videos were NOT read); the usual battle-tested packages. Availability was checked on 2026-12-24 against the archive indexes of MELPA, GNU ELPA and NonGNU ELPA: 101 of 104 names found; NOT found: `eglot-booster` (GitHub only), `lean4-mode` (GitHub only), `openscad-mode` (the MELPA name is probably `scad-mode`, NOT checked). Licence per package is NOT CHECKED except where noted; all are separate processes, so GPL is fine to use. Every package is pinned to a commit before it is used.

State: `in` = in the probe profile now, `built-in` = ships with Emacs 31.1, `todo` = to install on the user go (the user said on 2026-12-24 to download what is needed).

| Group | Package | State | Why (one line) |
|---|---|---|---|
| Git | magit, magit-section, with-editor, llama, cond-let | in | status and diff as text; adds little over gitforge, kept for hunks and rebase |
| Git | forge, diff-hl, git-timemachine, git-link, magit-delta | todo | GitHub and GitLab from magit, gutter, history of one file, permalink, readable diffs |
| Modal editing | evil, goto-chg | in | key strings as the edit language (section 10) |
| Modal editing | evil-collection, evil-surround, evil-commentary, evil-numbers | todo | bindings for modes, surround, comment, increment |
| Org | org (ox-md, ox-html, babel) | built-in | notes, export, literate files |
| Org | org-cliplink, org-download, org-modern, org-ql, org-roam, denote, org-transclusion | todo | link with title (his list), images into a page (agentic wiki), looks, queries, linked notes |
| Templates | yasnippet, yasnippet-snippets, tempel, tempel-collection | in | boilerplate by trigger word; tempel is data, easier for a tool |
| Templates | auto-insert, skeleton, tempo | built-in | new-file headers without packages |
| Licences | lice, license-templates, spdx | in | licence text and SPDX header per file |
| Docs | devdocs, markdown-mode, markdown-toc, helpful, info | in / todo | offline docs, Markdown, contents, help |
| Docs | pdf-tools, nov | todo | read PDF and EPUB (pdf-tools builds a C helper: NOT checked in the sandbox) |
| Format and lint | apheleia (MIT), flymake-shellcheck, editorconfig | in / todo | formatters on save, shell lint, project style |
| LSP | eglot, flymake, project, xref, imenu | built-in | measured: clangd through eglot in batch 576 ms |
| LSP | consult-eglot, dape, eglot-booster, treesit-auto | todo | symbol search, debug adapter, faster JSON, grammar install (0 of 11 tree-sitter grammars present today) |
| Search | rg, wgrep (in), ag, deadgrep | in / todo | ripgrep UI, edit results in place; ag is on his list |
| Completion | vertico, consult, orderless, marginalia, embark, corfu, cape | todo | minibuffer and in-buffer completion, modern stack |
| Completion | ido-completing-read+, smex, company | todo, optional | his stack; kept as an alternative to vertico and corfu |
| Editing | multiple-cursors, move-text, paredit, expand-region, avy, puni, vundo, undo-fu | todo | on his list: multiple-cursors, move-text, paredit; the rest is common |
| Terminal | vterm, eat | todo | a shell inside Emacs; vterm needs libvterm (NOT checked), eat is pure Elisp |
| Keys and help | which-key | todo | shows key hints |
| Lean and 3D | lean4-mode, scad-mode, gdscript-mode | todo | proofs, OpenSCAD, Godot (lean4-mode from GitHub) |
| Languages (his list, 31) | scala, d, yaml, glsl, tuareg, lua, less-css, graphviz-dot, clojure, cmake, rust, csharp, nim, jinja2, markdown, purescript, nix, dockerfile, toml, nginx, kotlin, go, php, racket, qml, rfc, sml, haskell, typescript (+tide), elpy, uxntal, powershell, proof-general | todo | install on demand by file extension, not all at once (each adds load time, NOT measured) |
| Languages (his local modes) | simpc, c3, jai, porth, fasm, basm, noq, teal, umka | idea | single-file modes in his repository: read for ideas, no copy (no licence) |
| Themes | gruber-darker-theme, zenburn-theme | todo, optional | irrelevant in batch; only for a human who opens the profile |
| Request | request | in | HTTP from Elisp |

Counts: 18 in the probe plus evil and goto-chg = 20 in; about 60 todo; the 31 language modes are installed lazily. The profile stays under the size budget only if the language modes are lazy: measure after phase 0 (today 20 MB for 18 packages, start 121 to 627 ms with packages loaded).

Rule for the list: a package enters `in` only after (1) its licence line is read from its header, (2) its commit is pinned, (3) one test of the tool that uses it exists. Everything else stays `todo`.

