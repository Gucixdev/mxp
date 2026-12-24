# Inventory of local tools: Emacs or adapter

Survey of 2026-12-24, read only. Question: for each of the user's own tools and the test frameworks on this
machine, is the right home an Emacs package, an MXP adapter, a codemode snippet, or nothing (leave alone).
Of each tool I read the header block (first 5 to 14 lines, which is its usage text) and the tests that name it.
I did not read function bodies. Lines are `wc -l`. Tests are `@test` names or check calls that name the tool.

## Decision rule

- EMACS: it lives in a buffer (LSP, flymake, evil, org, magit, ert, gdscript-mode, dape, a mode for a file type).
- ADAPTER: a headless process with its own state, sandboxed, or used across languages and projects (Godot
  tests, builds, image and video jobs). It gets typed arguments and a result the model can read.
- SNIPPET: one command line that repeats; save it with codemode `save_as` and call it by name.
- LEAVE: needs the user at the keyboard, root, the screen or the network, or is only a library for other scripts.
- A small Emacs bridge may call a snippet and show the result as flymake diagnostics.
- Each verdict has one reason and a sureness in brackets: high (measured here), med (read, not run), low (guess).

## 1. public/bash/src (34 entries, 24 bats files)

bats suite measured: 23 files, 446 `@test`. With 8 s per file, 394 finished: 105 ok, 289 not ok, 52 not
finished. The failures are mostly exit 127: the suite expects `lib/`, `templates/`, `godot`, `bake`, `roblox`,
`sprites` and `metadata_cleaner` under src, and none of them exists there now (checked with `[ -e ]`).
The tests lag the tree; fixing that is a user decision, not part of this survey.

| Tool | What it does | Lines | Tests | Verdict: reason |
|---|---|---|---|---|
| claude_maintain | checks the Claude config folder for rot, -f moves broken skill links | 129 | yes 1 | LEAVE: edits a folder outside the sandbox [high] |
| cleaner | finds disk bloat per package manager, asks once, deletes | 140 | yes 1 | LEAVE: deletes caches and needs root, the user decides [high] |
| dirprefix | prefixes files with their folder name and rewrites references; -n dry run | 97 | no | SNIPPET: one repo, has a dry run [med] |
| dspq | parallel atomic download queue for shell scripts | 113 | yes 3 | LEAVE: library that scripts source [high] |
| evq | file-backed event queue for shell scripts | 98 | yes 3 | LEAVE: library that scripts source [high] |
| ezcontainers | TUI for docker, podman, pods, QEMU VMs | 814 | syntax only | LEAVE: a lazytui screen, the agent uses the docker CLI [med] |
| findfat | biggest files and dirs under a path | 68 | yes 6 | LEAVE: `dv` does the same and is on the sandbox PATH [high] |
| firefox-snapper | snapshot, diff, restore of a Firefox profile | 631 | no | LEAVE: touches the user's browser profile [high] |
| fixmedia | ffprobe and ffmpeg diagnosis, writes a fixed- copy next to the file | 332 | yes 23 | ADAPTER: headless ffmpeg job, sits beside mediactx [med] |
| leads | reads public search endpoints for sales leads | 515 | yes 25 | LEAVE: a business scraper, not the dev loop [high] |
| leakfinder | samples /proc for growth of memory, fds, threads, zombies | 346 | yes 16 | SNIPPET: `leakfinder -t 10 -- CMD` prints a text report [med] |
| logbucket | support bundle with redaction (journal, dmesg, packages) | 208 | yes 6 | LEAVE: reads system logs outside the sandbox [low] |
| manwriter | turns a script header into a man page | 133 | yes 6 | SNIPPET: file in, file out, one call [high] |
| morph | mv for formats: magick, ffmpeg, assimp, fontforge, pandoc by extension | 110 | yes 7 | ADAPTER: five converters behind one typed call, mediactx has ImageMagick [med] |
| mxp | start, stop, status of the MXP daemon | 90 | no | LEAVE: the agent must not control its own daemon [high] |
| nmap | presets in front of nmap | 53 | yes 4 | LEAVE: a scan needs the user to name the target [high] |
| repos | status, fetch, fast-forward pull, push over all repos of a folder; Lean model | 271 | yes 20 | ADAPTER: overlaps forge.repo, the needmerge branch rule is the new part [med] |
| scenario (bash) | older macro recorder, 397 lines | 397 | syntax only | same as the C version in section 2 |
| screenshot | screenshot on Wayland or X11 with whatever tool exists | 400 | yes 2 | LEAVE: captures the user's screen, banned for agents [high] |
| skilltree | tree of Claude skills and what their descriptions cost | 91 | yes 1 | LEAVE: reads skill folders outside the sandbox [med] |
| sniff | tcpdump summary: protocols, talkers, DNS names | 184 | yes 1 | LEAVE: capture needs root [med] |
| split | takes a folder out into its own GitHub repo with history | 92 | no | LEAVE: creates a public repo, the user's call [high] |
| t1.1 | man page fixture for the manwriter test | 19 | n/a | LEAVE: test fixture, not a tool [high] |
| todo | todo.txt capture | 50 | yes 8 | EMACS: org-capture does it inside the buffer [med] |
| trash | writes to the freedesktop Trash | 68 | yes 5 | SNIPPET: the sandbox writes only in cwd, the real Trash is outside, so move to target-dev/ [med] |
| wifi | Wi-Fi picker over nmcli, iwctl, wpa_cli | 351 | syntax only | LEAVE: password prompts and system network [high] |
| archive_download, bend, warp | three files with 0 lines | 0 | no | LEAVE: empty, nothing to wire [high] |
| distro/bake | one NAME.bake file to a container, rootfs tarball or QEMU VM; made for agents | 461 | yes 26 | ADAPTER: headless build with show, build, check phases [med] |
| distro/distrohopper | live ISO of another distro in a QEMU window | 137 | no | LEAVE: opens a window and downloads ISOs [high] |
| distro notes | distrolist, readme, 2 more bakes (templeos, comfyui), 21 empty files | 51 | no | LEAVE: notes and stubs [high] |
| launchers/agx | npx-like runner for MCP servers and CLIs from a registry | 260 | yes 25 | ADAPTER: `agx run NAME` is a stdio command a servers.toml entry can call [med] |
| launchers/gh | lazygit-style TUI, gh passthrough, peek and grab without cloning | 1224 | yes 45 | LEAVE: forge.* serves agents, magit serves buffers [med] |
| launchers/hf | Hugging Face Hub TUI over the real hf | 408 | yes 4 | LEAVE: TUI and multi-GB downloads [med] |
| launchers/flatseal | Flatpak permission TUI | 734 | syntax only | LEAVE: interactive, system state [high] |
| launchers/protonlauncher | Windows exe through Proton, one prefix per game | 454 | yes 9 | LEAVE: games need the screen [high] |
| launchers/comfylauncher | ComfyUI install, start, models, doctor; 6 helpers of 595 lines | 623 | yes 7 | LEAVE: GPU service, helpers may become an adapter later [low] |
| launchers/blenderlauncher | Blender build downloader and version manager | 481 | syntax only | LEAVE: the dcc adapter drives Blender, install is the user's [med] |
| launchers/btth | Bluetooth picker over bluetoothctl | 60 | syntax only | LEAVE: pairing needs the user [high] |
| launchers/templeos | TempleOS in QEMU | 94 | yes 12 | LEAVE: a toy VM with a window [high] |
| launchers empty | gh_peek, gh_lense, gh_grab, protonup, modeltiara | 0 | no | LEAVE: 5 empty files [high] |
| lean4/check | compiles every .lean, fails on sorry or extra axioms | 25 | yes 5 | SNIPPET: headless proof gate with one exit code [med] |
| lean4/repos.lean | proof model of the repos tool | 161 | via check | LEAVE: a proof file, checked by lean4/check [high] |
| tools/runall | runs every check of every holyc project, one table | 64 | no | SNIPPET: one call replaces many, --full adds benchmarks [med] |
| tools/leaninit | scaffold for a lean4 folder | 87 | no | LEAVE: one-time scaffold [high] |
| tools/split, tools/dirprefix | byte-identical copies of src/split and src/dirprefix (cmp) | 189 | no | LEAVE: duplicates, delete one set later [high] |

## 2. public/caveutils/notcoreutils

One C file and one man page per tool, built with make. `tests/run` has 30 `same` or `rc` call sites that
expand to 57 checks (README). It covers tgates, cloc, colorado, netcat, man, sudo, xcb, wlcb and tree; tests/fzf,
gtop, snip, wlcb, xcb add 22, 14, 22, 16 and 10 checks. The binaries `cb cloc dv gtop man netcat scenario shot
snip tree tgates colorado fzf` answered `command -v` inside the sandbox; `cloc crates` ran there and counted
46,895 lines of Rust in this repository.

| Tool | What it does | Lines | Tests | Verdict: reason |
|---|---|---|---|---|
| cb | clipboard manager, owns the X11 selection, keeps a history | 567 | no | LEAVE: the agent must not read the clipboard [high] |
| cloc | lines of code per language, --table or --files | 226 | yes 4 | SNIPPET: already in the sandbox, `cloc --table .` [high] |
| colorado | stdin colorizer for log levels, strings, IPs | 90 | yes 7 | LEAVE: colour is for people, agents want plain text [high] |
| dv | disk view, biggest entries first | 209 | no | SNIPPET: already in the sandbox, replaces findfat [high] |
| gtop | system monitor TUI | 2494 | yes 14 | LEAVE: a live TUI, no buffer and no result to parse [high] |
| man | minimal man page viewer, own gunzip | 360 | yes 1 | SNIPPET: `man NAME` as text, in the sandbox [high] |
| netcat | TCP pipe, connect or listen once | 100 | yes 3 | LEAVE: curl and the mxp network tools cover it [med] |
| scenario | keyboard and mouse macro recorder and player (evdev in, uinput out) | 439 | no | EMACS: scenario.el for the user only; the agent never runs record or play [high] |
| shot | screenshot, screen recording, area selection on Wayland | 357 | no | LEAVE: captures the screen, banned for agents [high] |
| snip | command snippet manager with tags, fzf pick | 413 | yes 22 | LEAVE: a shell key for the user, codemode snippets are the agent side [med] |
| tree | tree(1) clone, compared with the real tree on 53 option sets in 2 locales | 895 | yes, tree-test | SNIPPET: already in the sandbox, `tree -L 2` [high] |
| tgates | ternary logic gates, tested over all inputs | 90 | yes, loops | LEAVE: a toy, nothing to wire [high] |

scenario detail: `scenario.c` opens `/dev/input/event*` read only to record and `/dev/uinput` to play, and its
own header warns that a keyboard recording holds every key typed, passwords included. Rule for MXP: deny
`scenario record|play|show` in codemode, and write `scenario.el` as M-x commands the user starts by hand
(compilation buffer for `record`, list of recordings, play with a confirm). I never ran it.

## 3. private/godot/gdtoolbox (Godot 4.7 addons)

A plugin loader plus tools. Counts are `.gd` lines per tool folder (`fd` + `cat | wc -l`); README table rows read.
Godot here is 4.7.2.stable. I made a throwaway project in `target-dev/inventory/gdproj` (symlink to the addons,
XDG folders inside the repo), ran `godot --headless --import` (4 s), then each test script with `--script`:

| Script | Exit | Time | Output |
|---|---|---|---|
| scene_preprocess/test_preprocess.gd | 0 | 333 ms | `scene_preprocess check: ok` |
| spring/test_spring.gd, scatter/test_scatter.gd, mats/test_mats.gd | 0, 0, 0 | 232, 732, 442 ms | `check: ok` each |
| devbots/test_map_bot.gd | 0 | 1755 ms | `map bot check: ok` |
| devbots/test_bots.gd | killed | 25 s cap | real-time physics, still printing walk and jump lines |
| cpp/test/state_buffers.gd | 0 | 242 ms | SCRIPT ERROR, then `FAILS=0` |

False green: the C++ layer is not built here (no `cpp/bin`, godot-cpp is not vendored), so `FsmState` does
not exist, the script errors, and it still prints `FAILS=0` and exits 0. An MXP godot adapter must count
`SCRIPT ERROR` and `ERROR:` lines as failures, not trust the exit code.

| Tool | What it does | Lines | Tests | Verdict: reason |
|---|---|---|---|---|
| own/editor/better_filesystem | file browser dock replacing FileSystem | 1326 | yes (test_bfs) | LEAVE: lives in the Godot editor, Emacs and dired already browse [med] |
| own/editor/devbots | test bots: walk, jump, reachability map, soak, audit | 2076 | yes 2 scripts | ADAPTER: audit.gd and bots run headless and return a report [high] |
| own/editor/scene_preprocess | checks and bakes before F5, CLI `run.gd` for CI | 457 | yes 1 script | ADAPTER: made for CI, `--script run.gd -- scene` [high] |
| own/editor/godotexp godot_build | export CLI: python build.py, presets, zip | 1035 | no | ADAPTER: a build, headless, cross-platform [med] |
| own/editor/dock_collapse | arrows that close side docks | 148 | no | LEAVE: editor UI [high] |
| own/editor/external_nodes | groups addon classes in Create New Node | 142 | no | LEAVE: editor UI [high] |
| own/extra_nodes/ezui | spring UI, radial menu, inventory | 7230 | no | LEAVE: game nodes, run in the game [high] |
| own/extra_nodes/ezanim, ezsave | AnimPlayer; save slots | 808, 327 | no | LEAVE: game nodes [high] |
| own/extra_nodes/mats, scatter, spring | material layers; MultiMesh fill; spring-damper | 1069, 405, 201 | yes 3 scripts | LEAVE: game nodes, their tests ride the godot adapter [high] |
| community/script-ide | Script editor as an IDE | 2687 | no | LEAVE: Emacs is the script editor, the user's rule [high] |
| community/godot_mcp_server | editor side of an MCP bridge | 9275 | no | ADAPTER: the live-editor channel a godot adapter would talk to [low] |
| community/InstanceDock, inspector_tabs, mesh_inspector, plugin-sync | scene dock, inspector tabs, mesh stats, sync script | 1396, 754, 153, 30 | no | LEAVE: editor UI [high] |
| tools/cpp | one GDExtension: Fsm, Hfsm, buffers, jump, hitboxes, movers, ECS | 42631 C++ | yes 5 scripts | ADAPTER: needs a scons build, then headless scripts [med] |
| tools/cpp GDScript side | 21 .gd files, tests in cpp/test (704 lines) | 2042 | yes 5 scripts | ADAPTER: same runner as above [med] |

## 4. public/caveutils/autodemo and ergokeys

| Tool | What it does | Lines | Tests | Verdict: reason |
|---|---|---|---|---|
| autodemo | scripted demo recorder: `.demo` script to animated WebP, with a privacy gate | 2543 C (+338 fx) | yes 1 script, 38 checks | EMACS: autodemo-mode, check as flymake, render as compile, already planned in AGENTIC_EMACS.md [high] |
| ergokeys | simulates fingers on a layout, scores shortcuts, proposes cheaper ones | 3706 C | yes 4 files, 1667 lines | EMACS: thin ergokeys.el scores the binding at point; the C core stays [med] |

Test counts for ergokeys are pattern matches (106 + 44 + 78 in test_parse, test_opt, test_model) plus a
190-line cli-tests and a fuzzer; treat them as rough. `autodemo` and `ergokeys` are not on the sandbox PATH.
I did not build or run either (the build writes outside the repo, which is read only).

## 5. Tools installed on this machine (`command -v`, versions run)

| Tool | Present | Verdict: reason |
|---|---|---|
| bats | 1.14.0 | SNIPPET: `bats --tap FILE` with a per-file timeout; bats-mode edits, codemode runs (AGENTIC_EMACS.md) [high] |
| shellcheck | yes (0.11.0 per AGENTIC_EMACS.md) | EMACS: flymake-collection backend, 6 diagnostics measured there [high] |
| shfmt | 3.14.1 | EMACS: format on save through apheleia [med] |
| godot | 4.7.2.stable | ADAPTER: headless import and `--script`, XDG paths inside cwd [high] |
| gdformat, gdlint | NO | EMACS: flymake and apheleia once gdtoolkit is installed; blocked today [med] |
| frama-c | NO | LEAVE: absent, nothing to wire [high] |
| clangd | 23.1.5 | EMACS: eglot, 576 ms in batch per AGENTIC_EMACS.md [high] |
| rust-analyzer | yes | EMACS: eglot, config only; not started here [med] |
| bash-language-server | yes | EMACS: eglot for .sh next to shellcheck; not started here [med] |
| typescript-language-server | yes | EMACS: eglot; not started here [med] |
| pyright, ruff | NO | LEAVE: absent, nothing to wire [high] |
| deno | 2.9.8 | SNIPPET: `deno test`, snippet `deno-adapters` exists [high] |
| cargo | 1.100.0 | SNIPPET: `ctest` snippet exists [high] |
| emacs | 31.1 | EMACS: the host of every EMACS verdict above, I did not open it [high] |

### Which Godot test addon do the user's projects use

None. I looked for the folders `gut` and `gdunit4` (depth 6, private/godot), and for the words `gdunit`,
`addons/gut`, `GutTest` in .gd, .md, .bats, .cfg, .sh, .toml files, one top folder at a time under
public and private (under the github folder). Hits: 1 generated PROJECT_MAP.md in
private/godot/unused/core/python that lists gdUnit4 classes (an old project, its `addons/` now holds only
toolbox), and 1 test in bash/src/tests/godot.bats that says a `godot test` wrapper uses GUT when
`addons/gut/gut_cmdln.gd` exists (that wrapper is missing from the tree). The user's own pattern is a plain
script: 14 files `extends SceneTree` (12 are tests) with `ok()` and `eq()` helpers and `quit(1 if fails else 0)`, run by
`godot --headless --path P --script X.gd`. Verdict: no GUT or gdUnit4 adapter now; run the SceneTree scripts,
and pick up GUT or gdUnit4 only if a project adds one (high on the search, med on the recommendation).

## Top 10 to build first (value over cost)

1. Snippet `bats` (`bats --tap FILE`, 8 s cap, summary line). About 10 lines. 446 tests exist, 289 of the 394
   that finished fail today, so a runner that groups exit 127 shows the stale paths at once.
2. Godot headless runner (adapter or snippet): sets XDG_* inside cwd, `--import`, `--script`, fails on
   `SCRIPT ERROR`. 12 test scripts, of 7 tried 5 pass in 0.2 to 1.8 s, 1 is a false green and 1 was cut at 25 s.
3. Emacs shell group: flymake-collection (shellcheck), shfmt via apheleia, bats-mode. Config only, 6
   diagnostics already measured.
4. eglot entries for clangd, rust-analyzer, bash-language-server, typescript-language-server. 4 servers
   installed, 0 configured by me here.
5. Guard in codemode: refuse `scenario record|play|show`, `shot`, `screenshot`, `cb`. A few lines, closes the
   one real safety hole in the list.
6. autodemo-mode (about 350 lines per the plan in AGENTIC_EMACS.md): 38 existing checks give a ready oracle.
7. Snippets `leakfinder`, `lean4-check`, `runall`: each one command line, headless text out.
8. gdscript-mode plus gdtoolkit (gdformat, gdlint absent now): formatter and lint in the buffer.
9. `godot_build`, `fixmedia` and `morph` as adapters (mediactx for the last two).
10. scenario.el for the user and ergokeys.el: nice, low risk, lowest value for agents.

## Gaps found while using MXP

- No godot adapter: to run a test I built a project by hand and set XDG_DATA_HOME, XDG_CONFIG_HOME and
  XDG_CACHE_HOME to folders inside the repo, because the sandbox is read only elsewhere.
- One codemode call is cut at 60 s: the whole bats suite (23 files) took 55.9 s at 8 s per file and still left
  52 tests unfinished; there is no background or resume mode for a long test run.
- bats prints one BW01 warning block per failing `run`; the output is hundreds of lines, so `tail` or a count is
  needed. A bats snippet should print only the summary.
- The sandbox PATH has cb, cloc, dv, gtop, man, netcat, scenario, shot, snip, tree, tgates, colorado, fzf but not
  trash, repos, todo, findfat, autodemo, ergokeys: `command -v` said NO for each.
- Missing on the machine: gdformat, gdlint, frama-c, pyright, ruff (all `command -v` NO).
- `scenario` and `shot` are executable in the sandbox, so only a policy guard stops an agent from recording keys.
- `fd -g` on a name pattern also matched paths: my first test count per addon (21 to 26 each) was wrong and
  I redid it by reading the test files.

## Not checked

- Function bodies of every tool; only headers, README rows and tests were read.
- `make test` of notcoreutils, tests of autodemo and ergokeys (builds write outside the repo).
- The C++ layer: not built, so the 4.7.2 headless run of its tests never reached real code.
- test_bots.gd to the end (killed at 25 s); the 52 unfinished bats tests; why each of the 289 fails beyond
  the exit 127 samples.
- Other notcoreutils tools (fzf 5646 lines, notts, sudo, wlcb, xcb) and caveutils siblings (netman, nnn, qlogin,
  watchdog, rewrite, caveutils-rs, gael); other /data/dev folders (base, bench, company, containers, desktop,
  export, models, sdk, untrusted, venvs, vms, worktrees), github/unused and github/ghpushallsafely.
- Whether lean, elan, valgrind, heaptrack exist here; whether eglot really starts the 3 other servers.
- Whether sandboxed `leakfinder`, `logbucket`, `sniff` see the host processes and logs.
- Anything with the user's Emacs, Firefox or Blender, and reading any input device (by rule).
