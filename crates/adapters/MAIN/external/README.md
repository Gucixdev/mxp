# external

Small helpers around the model and the machine it runs on: shrink noisy output, cut rambling from text, save a checkpoint of your work, free disk space safely, and read-only system reports (memory, processes, ports, security, backups, logs, crashes).

**For everyone.** Little tools that save money and lose nothing. One squeezes a wall of repeated log lines into a few.
One removes the "Sure! I would be happy to help!" padding from text. One saves a snapshot of your files and the chat.
One shows what could be deleted to free disk space, without deleting anything until you say so. One tells you what is
wrong with the computer: a disk reporting corruption, no recent backup, a program that keeps crashing.

**For engineers.** Rule based, local, no model inside. English and Polish. State lives in `~/.local/share/mxp/external`
(override: `MXP_EXTERNAL_DIR`).

## Try it

`external.lean`, `{"text": "compiling a\ncompiling a\ncompiling a\nwarning: x 1\nwarning: x 2\n<red>error<reset>: boom\n"}`
(with real colour codes in the text):

```
compiling a  (x3)
warning: x 1  (x2, digits differ)
error: boom
-- 83 -> 63 bytes, ~5 tokens saved
```

`external.terse`, `{"text": "Sure! I would be happy to help. Basically, the build is actually failing because of a missing file. Let me know if you need anything else!"}`:

```
I would be happy to help. The build is failing because of a missing file.
-- 65 bytes, ~17 tokens saved
```

Note what stayed: `terse` works from fixed rules and kept "I would be happy to help." It removes what the rules name,
nothing more.

## Tools

| Tool | What it does |
|---|---|
| `lean` | Strips colour codes, folds repeated lines (also lines that differ only in digits) into one with a count, prunes noise. Takes `text` or a `path`; `max` caps the result. |
| `terse` | Removes filler openers and closers, padding words and phrases, in English and Polish. |
| `checkpoint` | `save` copies files or folders (and optionally the newest session transcript) into a named folder with a manifest; `list` shows them; more actions restore or inspect. |
| `clean` | Frees disk space at the least expected loss (the smart-optimizers idea). `plan` (default) is a dry run, `apply` deletes exactly that plan and only with `confirm=true` and under `max` (default 5G), `where` shows what holds the space, `check` is one line. Only rebuildable things are candidates (cache roots, trash, folders with a `CACHEDIR.TAG`); anything a process has open, profile data and anything that cannot be removed is skipped. |
| `sys` | Read-only reports, one `action` each: `mem`, `state`, `ports`, `audit`, `backup`, `logs`, `crashes`. Details below. |

`checkpoint list` returns entries like `{"checkpoint": "20261223-222449-mxp-readme", "files": 1, "note": "live test", "session": false}`.

## sys

What it looks at is limited on purpose: metadata only. It never reads input devices, keystrokes, the screen, the clipboard,
window titles, file contents, another process's memory, `/proc/PID/environ` or `/proc/PID/cmdline` (process names come from
`comm`). `clean apply` is tested only on made-up home folders.

| action | reads | gives |
|---|---|---|
| `mem` | `/proc`, `/sys` | RAM, swap, zram, VRAM, what could be switched off |
| `state` | `/proc` | disk, load, processes by name, state, memory and CPU time; zombies and stuck ones; listeners once each |
| `ports` | `/proc/net` | what listens and on which interfaces |
| `audit` | file modes, kernel settings, `/proc/net` | security findings, each with its fix as text; a port that listens on several sockets is one finding |
| `backup` | `/proc/self/mountinfo`, `/sys/fs/btrfs`, folder names and ages | btrfs filesystems (allocation, per-device error counters), snapshot stores and how old the newest is, backup tools on `PATH`, snapshot/backup/scrub timers; findings HIGH to INFO with the fix |
| `logs` | runs `journalctl -p err`, `systemctl --failed` | errors of this boot (or the last `days`) folded by shape, with counts and age; failed units |
| `crashes` | runs `coredumpctl list` | crashes of the last `days` (default 14) grouped by program and signal |

`logs` and `crashes` are the only actions that start a program, and only these three with fixed arguments
(`journalctl`, `systemctl --failed`, `coredumpctl list`); the caller supplies a number of days and nothing else. Messages
are folded, cut to 140 characters, and long tokens are replaced by `***`. Core files and snapshots are never opened.

`sys backup` on the machine this was written on (two btrfs disks, one snapshot, no backup tool):

```
btrfs 1f010442 data on sdb1: data 620.5G of 677.0G allocated, metadata 4.2G of 5.0G
  mounts: /mnt/disk2 (/), /mnt/disk2/containers (/@containers)
btrfs 28c615f6  on sda2: data 82.4G of 110.2G allocated, metadata 1.7G of 3.5G
snapshots /snapshots: 1 entries, newest 75 d old, oldest 75 d old
tools on PATH: none
5 findings:
HIGH   btrfs 1f010442 devid 1: corruption_errs = 1794
       fix: sudo btrfs scrub start -B <mount> to see which files are damaged, ...
MEDIUM the newest snapshot is 75 d old
MEDIUM no timer makes snapshots or backups
LOW    no btrfs scrub timer
INFO   no backup tool for a copy off the disk
Read only: mounts, kernel counters, folder names and ages; no snapshot or file was opened, nothing was run.
```

The error counters count since they were last reset, so a number that does not grow is old damage.

`sys crashes`:

```
crashes, last 14 days: 29 in 5 programs
x13  SIGSEGV   /usr/local/bin/viewer  (last 3 d ago, core file kept)
x13  SIGABRT   /opt/game/game.x86_64  (last 4 d ago)
...
```

Source files: `src/sys/backup.rs` (the btrfs and snapshot report), `src/sys/logs.rs` (journal and crash grouping, the only
place that starts programs), `src/sys/audit.rs`, `src/sys/state.rs`, `src/sys/mem.rs`; the disk cleaner is `src/sys/plan.rs`,
`scan.rs`, `reclaim.rs`, `inuse.rs`, `discover.rs`, `usage.rs`, `browsers.rs`.

## Good to know

- The token counts are estimates (bytes divided by a constant), good for comparing, not for billing.
- `cargo test -p external` runs 40 tests; `backup.rs` has a test that scans its own source and fails if it starts a program or opens a
  file with `File::open`; `logs.rs` has one that fails if it calls `run` for any program besides the three above.
