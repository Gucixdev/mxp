# agentic-emacs

A separate Emacs profile for models. It is not your Emacs: it has its own folder, its own
HOME, its own socket and its own packages, and it never reads `~/.emacs.d`, `~/.config/emacs`
or your running Emacs. A model edits and checks files through one bash command, `aemacs`,
and gets short text back. Design and measurements: `docs/AGENTIC_EMACS.md`.

What it is for: read a file with line numbers, find things, change text, run vim-style key
strings (`w ciw XX <esc> j 0 dd`), and ask for diagnostics from the checkers that exist
anyway (shellcheck, the byte-compiler, the Godot engine). Language servers are off unless asked for.

## Install and run

    tools/agentic-emacs/install.sh [STATE_DIR]      # once, needs network: evil goto-chg bats-mode shfmt gdscript-mode
    export AEMACS_STATE=STATE_DIR                   # default: $XDG_DATA_HOME/mxp/agentic-emacs/profile
    tools/agentic-emacs/bin/aemacs help
    tools/agentic-emacs/test.sh                     # 190 checks, about 18 s

The code folder is read-only in use. All state (packages, caches, backups of files before a
save, last full output) lives in `AEMACS_STATE`. Every call is one `emacs --batch` run
(about 120 ms). `aemacs start` starts a daemon with its own socket (`AEMACS_SOCKET`, default
`aemacs`); calls then take about 25 ms and keep buffers, eglot servers and undo history.
`aemacs stop` stops it by pid.

## Five commands, real output

Run in a scratch folder; paths are shown as given. The last line of each call goes to stderr:
bytes in, bytes out, milliseconds, batch or daemon.

    $ aemacs read notes.md 1 6
    # notes.md  lines 1-6 of 17  mode=fundamental-mode
         1	# Title
         2	
         3	Some text.
         4	
         5	## First part
         6	
    aemacs: read in 12 B, out 129 B, 303 ms, batch

    $ aemacs outline notes.md
    # notes.md  17 lines  mode=fundamental-mode  4 entries
         1  # Title
         5  ## First part
        11  ## Second part
        15  ### Deep
    aemacs: outline in 8 B, out 133 B, 105 ms, batch

    $ aemacs grep needle notes.md
    # 1 lines for needle
    notes.md:13:More text with the word needle in it.
    aemacs: grep in 15 B, out 71 B, 105 ms, batch

    $ aemacs keys demo.txt 'w ciw XX <esc> j 0 dd'
    # demo.txt  keys ran, saved, end state normal at line 2, now 2 lines
    --- before
    +++ after
    @@ -1,3 +1,2 @@
    -foo bar baz
    -line two
    +foo XX baz
     line three
    aemacs: keys in 30 B, out 153 B, 168 ms, batch

    $ aemacs diag sample.sh
    # sample.sh  2 diagnostics (0 error, 0 warning), backends: sh-shellcheck-flymake
    4:13 note SC2035: Use ./*glob* or -- *glob* so names with dashes won't become options.
    6:9 note SC2086: Double quote to prevent globbing and word splitting.
    aemacs: diag in 9 B, out 238 B, 433 ms, batch

Other commands: `replace` (stdin: old text, a line holding only `@@@@`, new text; refuses a text
that is missing or occurs twice unless `--all`), `write`, `insert`, `delete`, `diff`, `save`,
`revert`, `fmt` (shfmt), `bats` (run bats, show failures), `eval` (limited Lisp), `buffers`,
`status`. Output over `AEMACS_CAP` bytes (default 8192) is cut at a line end, the first line says
how many lines there are and where the rest is.

## Guards

- Edits are applied to a buffer and written only when they succeed. An edit that leaves a Lisp
  file with unbalanced brackets is refused and the file stays as it was.
- Files that look binary (NUL in the first 8 KB), directories, missing files and files over
  16 MB are refused. A file that changed on disk is re-read, unless the buffer holds unsaved
  edits: then the call fails and says so.
- Before a save the old file is copied to `$AEMACS_STATE/backups`.
- `keys` accepts letters, digits, `<esc> RET TAB SPC DEL`, arrows and `C-r C-o C-d C-u C-b C-f
  C-e C-y C-v C-h C-n C-p`. It refuses M- and C-x chords, function keys, shell, file and quit
  commands (`:!`, `:r !`, `:w`, `:e`, `:q`, `ZZ`, `!!`, `gf`), `\=` replacement expressions, and
  a key string that ends inside an operator. More than 20000 commands stop the run. The
  buffer is restored on every error.
- `eval` runs only forms whose calls are on an allow list.
- LSP is off. `AEMACS_LSP=c,rust,bash,typescript` turns eglot on for those languages when the
  server (clangd, rust-analyzer, bash-language-server, typescript-language-server) is on PATH.
- Byte-compiling an Emacs Lisp file can run code, so `diag` skips it unless the folder is named
  in `AEMACS_TRUSTED` (colon separated).

## Limits

- `keys` starts at line 1 in normal state; marks and registers across calls are untested (guess: they survive in a daemon);
  recording a macro with `q` inside a key string does not record (measured: a later `@a` did
  nothing).
- `AEMACS_LSP` and `AEMACS_TRUSTED` are read when Emacs loads the profile, so a running daemon
  ignores them: restart it with the variable set.
- `.md` files open in fundamental-mode (no markdown-mode installed); `outline` uses a regexp
  fallback for md, rs, py, go, ts and bats.
- Temp files for stdin are emptied after a call, not deleted (the profile never deletes files);
  empty files pile up in `$AEMACS_STATE/tmp`.
- A daemon started in a sandboxed shell (as codemode.run) dies when that call ends; start it
  in the same call that uses it, as `test.sh` does.
- The Godot checker needs `godot` on PATH and checks the file as saved on disk.
- Only clangd was run through the eglot opt-in. Not checked: rust-analyzer, bash-language-server,
  typescript-language-server; encodings other than UTF-8; other systems than Linux.

## Files

    bin/aemacs            bash wrapper: socket, batch fallback, absolute paths, output cap
    early-init.el init.el package dir, settings, loads lisp/aemacs-api.el
    lisp/aemacs-api.el    read outline grep replace write insert delete save revert diff eval
    lisp/aemacs-keys.el   evil key-string runner and its guards
    lisp/aemacs-diag.el   flymake backends, Godot checker, eglot opt-in
    lisp/aemacs-shell.el  shfmt, bats
    lisp/aemacs-install.el, install.sh   package installer
    test.sh test/         ert tests, wrapper tests, fixtures

Licence of this folder: MIT. The installed packages are GPL and stay in `AEMACS_STATE`; they
are not copied here (evil, goto-chg, shfmt, reformatter, gdscript-mode: GPL-3.0-or-later;
bats-mode: GPL-2.0-or-later).
