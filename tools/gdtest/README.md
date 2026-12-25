# gdtest

Runs Godot `extends SceneTree` test scripts headless and says PASS or not, without trusting the exit code.

Why: `godot --headless --script X.gd` exits 0 after a runtime error in a helper function. A test that prints
`FAILS=0` after `SCRIPT ERROR: Invalid call` is green by exit code and wrong. gdtest fails a script when its output
holds a `SCRIPT ERROR` or `ERROR:` line, whatever the exit code.

## Files

| File | What |
|---|---|
| `gdtest.sh` | the runner |
| `test.sh` | tests of the runner against `test/` (16 checks, 4.3 s) |
| `test/` | fixture project: `test_pass`, `test_fail` (exit 1), `test_false_green` (error, then exit 0), `test_hang` (no quit), `test_parse_error` |

Snippet `gdtest` (codemode, bash) runs `tools/gdtest/gdtest.sh` with its arguments. It needs cwd = the repo root.

## Usage

    tools/gdtest/gdtest.sh [--timeout N] [--project DIR] [--glob GLOB] [--ignore REGEX] [--import] PATH...

- `PATH`: a script, or a folder searched for `--glob` (default `test_*.gd`). One project per run.
- Project: `--project DIR`, else the nearest folder up from the first PATH with `project.godot`, else a scratch
  project in `target-dev/gdtest/scratch`.
- `--timeout N`: seconds per script, default 20. Only the process the run started is killed (`timeout -k 2`).
- `--ignore REGEX`: drop matching output lines before classifying. For known environment noise only.
- `--import`: run `godot --headless --import` first. Scripts that use `class_name` types need it once per project.
- `HOME` and `XDG_*` point into `target-dev/gdtest`. Full logs: `target-dev/gdtest/logs/run-*/NN-name.log`.
- Exit 0 when all PASS, 1 otherwise, 2 on a usage error.

Classes, first match wins: `TIMEOUT` (exit 124 or 137), `SCRIPT-ERROR` (a `SCRIPT ERROR` or `^ERROR:` line),
`FAIL` (non-zero exit), `PASS`. Output is at most 60 lines: one line per script with ms, the counts, the first 5
relevant lines of each non-pass, the log folder. Above 30 scripts the PASS lines are hidden and counted.

## Real output

Fixtures, 3 s timeout (4 of the 5 are non-pass on purpose):

    $ tools/gdtest/gdtest.sh --timeout 3 tools/gdtest/test
    FAIL            246ms  test_fail.gd
    SCRIPT-ERROR    230ms  test_false_green.gd
    TIMEOUT        3005ms  test_hang.gd
    SCRIPT-ERROR    233ms  test_parse_error.gd
    PASS            230ms  test_pass.gd
    pass 1  fail 1  script-error 2  timeout 1  total 5  (timeout 3s each)
    -- FAIL test_fail.gd (exit 1, log target-dev/gdtest/logs/run-20261225-000127-2/01-test_fail.log)
       FAIL: expected 2, got 3
    -- SCRIPT-ERROR test_false_green.gd (exit 0, log target-dev/gdtest/logs/run-20261225-000127-2/02-test_false_green.log)
       SCRIPT ERROR: Invalid call. Nonexistent function 'no_such_method' in base 'Nil'.
                 at: check_buffers (res://test_false_green.gd:6)
    -- TIMEOUT test_hang.gd (exit 124, log target-dev/gdtest/logs/run-20261225-000127-2/03-test_hang.log)
       no exit after 3s, last output:
       Godot Engine v4.7.2.stable.official.ed1daf0bf - https://godotengine.org
       waiting
    -- SCRIPT-ERROR test_parse_error.gd (exit 1, log target-dev/gdtest/logs/run-20261225-000127-2/04-test_parse_error.log)
       SCRIPT ERROR: Parse Error: Expected expression for variable initial value after "=".
                 at: GDScript::reload (res://test_parse_error.gd:4)
       ERROR: Failed to load script "res://test_parse_error.gd" with error "Parse error".
          at: load (modules/gdscript/gdscript_resource_format.cpp:46)
    hint: project has no .godot class cache; class_name parse errors need --import
    logs: target-dev/gdtest/logs/run-20261225-000127-2

The `test_false_green` line is the point: exit 0, yet SCRIPT-ERROR. The hint line is shown on the fixtures too
(they have no `.godot` folder and no `class_name` types, so here it is noise).

Real scripts of the user's gdtoolbox (project `target-dev/gdtest/gdtoolbox-proj`: a `project.godot` plus an
`addons` symlink to the toolbox, imported once with `--import`, 3.8 s). The C++ extension is not built here, so its
loader prints `ERROR: Error loading extension` at every start; `--ignore` drops exactly that noise:

    $ tools/gdtest/gdtest.sh --project target-dev/gdtest/gdtoolbox-proj \
        --ignore '[Ee]xtension|dynamic library|open_library|open_dynamic_library|load_extensions' \
        $TB/own/extra_nodes/spring/test_spring.gd $TB/own/extra_nodes/scatter/test_scatter.gd \
        $TB/own/editor/devbots/test_map_bot.gd $TB/cpp/test/state_buffers.gd
    PASS            230ms  .../extra_nodes/spring/test_spring.gd
    PASS            727ms  .../extra_nodes/scatter/test_scatter.gd
    PASS           1727ms  .../editor/devbots/test_map_bot.gd
    SCRIPT-ERROR    232ms  .../cpp/test/state_buffers.gd
    pass 3  fail 0  script-error 1  timeout 0  total 4  (timeout 20s each)
    -- SCRIPT-ERROR .../cpp/test/state_buffers.gd (exit 0, log ...)
       SCRIPT ERROR: Parse Error: Could not find base class "FsmState".
       ...

`state_buffers.gd` is the known false green: exit 0 and `FAILS=0` while its C++ class is missing.
`$TB` is `addons/toolbox/tools` of the toolbox repo.

## Measured

| Case | ms (one run) |
|---|---|
| fixtures: pass, fail, false green, parse error | 226, 230, 229, 231 |
| fixture hang, timeout 3 s | 3007 (killed 7 ms late) |
| `test.sh`, 16 checks, 5 godot starts | 4261 |
| `--import` of the toolbox project | 3800 |
| test_spring, test_scatter, test_map_bot | 230, 727, 1727 (a second run: 241, 706, 1751) |
| test_bots, timeout 5 s | 5006 (cut; no verdict) |

A godot start with an empty script costs about 225 ms here (one machine, one run each, no repeats beyond those shown).

## Limits

- Needs `godot` on PATH, `$HOME/.local/bin/godot`, or `GODOT=...`. Tested on 4.7.2 only.
- It reads output text. An error that Godot does not print as `SCRIPT ERROR` or `ERROR:` is missed, and a test
  script that prints nothing and exits 0 is PASS. A test that wants to fail must `quit(1)` or raise an error.
- `ERROR:` lines from the engine itself (a missing extension, a bad project setting) fail every script of the run.
  That is on purpose; `--ignore` is the explicit way out and is not applied by default.
- A script that needs a real window, GPU or audio is not covered (headless). Not tried.
- Not tried: GUT, gdUnit4 (the user has neither), Windows and macOS, scripts that spawn child processes
  (the timeout kills the godot process, a grandchild may survive; guess, not tested).
- The false-green fixture and the timeout fixture are the only proof of those classes; no test of `--import` or
  `--ignore` runs in `test.sh` (the real run above is the only evidence).

## Gaps found while using MXP

Every friction met while building this, in order.

1. No write or edit tool in this run. Files were made with `cat > file <<'EOF'` inside a JSON string, edits with a
   python heredoc. Each backslash and quote needs one more level of escaping; one `sd` edit went wrong (below).
2. `sd` treats `$NAME` in the replacement as a capture group. A replacement with `$CLASS`, `$rel`, `$log` became
   empty strings and damaged 4 lines of `gdtest.sh`; repaired by line number with python. A snippet `edit`
   (literal find and replace, `sd -F` style, shows the diff) would have avoided it. `bak` was not used for the
   new files I was still writing (guess: not needed, the damage was in a file with no earlier version).
3. `pgrep -f NAME` inside a `codemode.run` matches the run's own `bash -c` command line when the code mentions
   NAME: the first check "no godot left running" reported 2 leftovers that were the wrapper. Fix in test.sh: the
   pattern is `godot.*--script.*test_hang[.]gd`, which the wrapper does not contain.
4. A snippet that exits 1 comes back as an `<error>` block although stdout is complete. For a test runner exit 1
   is the normal answer for a red result; a snippet flag "exit 1 is a result, not an error" would help.
5. `codemode.run` printed `hint: for code, graphify.find ...` on stderr in 2 of about 25 runs, unrelated to the task
   (shell commands over `.gd` files).
6. Godot needs a project folder, a writable `HOME` and `XDG_*`, and `--import` once; none of that is in the
   inventory's adapter list as a unit. The runner now owns it, but `godot_build` and a later godot adapter would
   repeat it. Candidate: one shared `tools/lib/godot-env.sh`.
7. The sandbox is read-only outside cwd: `--project` pointing at the toolbox repo cannot work if Godot writes
   `.godot/` there, so a project with an `addons` symlink inside `target-dev` is needed. Worked; the symlink
   target stays read-only.
8. `test_bots.gd` printed only the Godot banner in 5 s here, while the inventory saw walk and jump lines in 25 s.
   Guess: output to a file is block-buffered, so the last-output lines of a TIMEOUT can be empty. Not checked with
   `stdbuf` or a pty.
9. Guess, not checked: the snippet score (`fails`) counts a red test result (exit 1) as a failure of the snippet itself.
