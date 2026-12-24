# gitforge

One MCP server for git and the sites that host it: your local repository, GitHub, GitLab, who wrote which line,
and fetching a file from a repo you have not cloned.

**For everyone.** A small model can use git through six tools (it was called `forge` before; see "Renamed from forge") instead of dozens. It can look at the state of a
project, find who changed a line and why, read an issue or a failed build, and, only when you allow it, commit, push
and open a pull request. Nothing is changed without `confirm=true`. Deleting a branch or tag does not exist in this server, and a force push exists only as `push force=true`
(a lease pinned to the remote commit, a written reason, a backup of the old remote head);
history rewrites (amend, reset, rebase) exist but save the old state first under `refs/gitforge/backup/`, and `undo`
puts it back.

**For engineers.** A single Rust binary (2.7 MB) that calls the system `git` with fixed argument lists and no shell,
and speaks the GitHub and GitLab REST APIs over `ureq` + rustls. No async runtime, no MCP library: the stdio JSON-RPC
loop is a few dozen lines in `src/main.rs`. The whole tool list is 5,522 bytes of compact JSON (5,346 before force push, 5,059 before phase P3, 4,028 before P2, 3,212 before the rename); the size test limit moved from 5,100 to 5,400 bytes for `repo audit` and `scan`, `change run` and the new parameters `limit`, `page` and `net`, then to 5,600 bytes for the parameter `force`. The tool count stays at six. `tools.json` is the same
list pretty-printed, 9,338 bytes (9,111 before force push, 8,671 before P3, 7,188 before P2), generated from the binary's own `tools/list`.

## Try it

`repo`, `{"action": "status", "path": "/path/to/mxp"}`:

```
main -> origin/main, ahead 0 behind 0
changed 45: M .gitignore, M Cargo.lock, M Cargo.toml, M README.md, ... (+33 more)
untracked 17: crates/adapters/MAIN/external/src/sys/, ... (+5 more)
```

`blame`, `{"action": "summary", "path": "/path/to/mxp", "file": "Cargo.toml"}`:

```
Cargo.toml
commits 1 by 1 authors; first 2026-12-23 (today), last 2026-12-23 (today) 0cc2ff5 Gucixdev: feat: MXP, ...
last 90 days: 1 commits
by commits: Gucixdev 1 (100%)
owns 14 lines: Gucixdev 13 (92%), Not Committed Yet 1 (7%)
```

`change`, `{"action": "commit", "msg": "wip", "files": ["a.txt", "n.txt"]}` first answers with a plan and touches
nothing:

```
DRY RUN, nothing was changed.
commit on main as Demo User <demo@example.com>: wip
stage 2: a.txt, n.txt
hooks do not run
To do it, call again with confirm=true.
```

With `files: ["."]` in a folder that holds a `.env`, it refuses: `.env (name looks like a key or credential file)`.

`change`, `{"action": "bisect", "step": "run", "base": "<good sha>", "cmd": "grep -q ok calc.txt", "confirm": true}` on a
six-commit throwaway repository finds the first bad commit, runs the command at three commits, and puts the checkout
back (the answer also ends with the tail of the last output, left out here):

```
first bad commit: ef70be9 2026-12-24 change 4
  where it changed: calc.txt:1, n.txt:1
runs: 3
bisect reset; HEAD is 95a81f0 change 6
```

Without `confirm=true` the same call prints `THIS EXECUTES CODE` and the plan, and runs nothing.

## Tools

Every tool takes `action`. Nothing here assumes a terminal: no prompt, no editor, no colour, no paging. `as=json` works on every `repo` view (status, log, diff, show, branches, compare, conflicts, hunks, tags, remotes, stash, audit, scan), every `blame` view (lines, history, who, summary), `forge` ci, job, issue and pr, and the plans of `change rebase`, `undo` and `bisect`: one object with a `view` field, so a dashboard widget or a phone page can read it without parsing text. `forge` lists take `n` (page size, 1 to 100) and `page` (from 1; a full page ends with `[page 1 is full: page=2 for more]`), and `as=json` returns the same data as `{"view", "items", "next_page", "spent"}` for a program to read. Every `forge` answer ends with what it cost, for example `[2 requests, rate limit 57 of 60 left]`. Paths default to the current folder. Answers are short lines, cut to about 4000 bytes
(head 60 percent, tail 40 percent); the whole text is saved to a file whose path is printed in the cut marker.

| Tool | Actions | What it does |
|---|---|---|
| `repo` | status, log, graph, diff, show, branches, compare, conflicts, hunks, tags, remotes, stash, audit, scan | The local repository. `audit` and `scan` are described under "Audit, scan and run (phase P3)" below. `status` says `in progress: rebase (2 of 5)` (or merge, cherry-pick, revert, bisect) when an operation waits. `diff` gives a per-file summary, or the patch with `file`; `ref=staged` for the index. `graph` draws the ASCII lanes of every branch (`n` commits). `branches` adds ahead/behind against `origin/HEAD`, else `main`, else `master`. `compare ref=a..b` gives ahead/behind, the commits and the changed files since the fork point. `conflicts` lists the files, their hunk counts and the marker lines. `hunks` lists the unstaged (or `ref=staged`) hunks with ids. `stash id=0` shows one entry. |
| `blame` | lines, history, who, summary | GitLens in text: who changed each line with the age of the change (`lines=10-20` or `:function`), the history of a range (`git log -L`) or file, ownership of a file or, with `lines`, of that range (lines per author and the last commit that changed it), a file summary. |
| `find` | code, added, changed, msg, author, path | `code` searches the working tree; `added` is `git log -S` (when did this text appear or vanish), `changed` is `-G`, `msg` and `author` search the log. `ref=all` searches every branch. |
| `forge` | info, tree, log, contributors, issues, issue, prs, pr, ci, job, releases | Reads GitHub or GitLab without cloning, chosen from the remote's host. `info` gives stars, forks, watchers, open issues and PRs, licence, language, archived, topics, dates. `tree` lists a folder at a ref (`file=`, `ref=`, `recursive=true`), `log` pages the commits (`ref`, `file`), `contributors` ranks by commits. `pr` bundles the PR, checks, reviews and comments; `ci ref=main` gives the latest runs of a branch and, on GitHub, the check runs of its newest commit (`checks on main: 7 success`); GitLab gives the latest pipelines; `ci id=N` bundles the jobs and the tail of the first failing log. |
| `change` | commit, stage, unstage, amend, fixup, branch, push, pr, issue, comment, undo, reset, rebase, resolve, bisect, stash, cherry-pick, revert, run | The only writer. Plan first, `confirm=true` to do it. `push` runs the publish gate (below). `stage` and `unstage` move one hunk (`id` from `repo hunks`) into or out of the index with `git apply --cached`; the file on disk is not touched. `amend` rewrites the last commit only while it is on no remote branch; `fixup id=<commit>` makes a `fixup!` commit. The P2 actions are described under "Rewrites, backups and undo" below; `run` (a command in a sandbox) under "Audit, scan and run (phase P3)". |
| `grab` | file, dir, asset | Fetch one file, a folder or the whole repo, or a release asset, without cloning. |

### Dashboard widget

`widget.js` is the tab of this server in the dashboard: one file, 455 lines, 33.7 KB, no framework and no network (the
dashboard runs it in a sandboxed frame with no storage and no token). It is read only. It shows the status of a
repository (branch, ahead and behind, the operation in progress, counts), the log as a list or as the graph, branches with
ahead and behind against the base, compare and stashes, the changed files with their patches, the push gate (a `change
push` without `confirm`, which writes one dry-run line to the audit), the audit (newest first, 20 lines a page, with an older button), and the CI runs of a ref
with the log of the failing job. Everything git sends is shown as text, never as markup. Buttons, inputs and rows are
44 px high, nothing needs a hover, and it fits 360 px. Writes stay with agents and `confirm=true`.

Turn it on with `widget = "/path/to/mxp/crates/adapters/gitlab/widget.js"` in the `[[server]]` entry (the example
config has the line). It needs a build that has `as=json` on the views; an older binary answers text and the widget
says to rebuild. Open `#w-gitforge/<absolute path>` to start on a repository. Tests:
`deno test --no-config --no-check --allow-read=. crates/adapters/gitlab/widget.test.ts` (8 tests, a fake DOM that refuses
`innerHTML`). The Audit tab calls `repo action=audit as=json`; its test uses a row sample taken from this binary. On a build
without the view the tab says so.

`forge` and `grab` take `repo`: `owner/name` (GitHub), `gitlab:group/project`, `host/group/project` or a URL. Without it
they read the remotes of `path` (`origin` first). Numbers may be sent as numbers or as text.

### From codemode

gitforge is its own server, and a codemode script reaches it as well. Two ways, both through the bridge of the run:

- `tools.gitforge.repo({action: "log", n: 3, path})` (typed by `check: true`) and `mx gitforge.repo '{...}'` in bash: the raw tools. `path` must be an
  absolute folder, because the server does not know the run's folder (`.` answers `not a git work tree`). On a gateway that still names the server `forge`,
  write `tools.forge` and `mx forge.repo`. Seen working on the live gateway with the older build.
- `adapters.forge` (codemode adapter `forge`, kind `dev`, with an on/off switch in the connectors list): `status()`, `log()`, `diff()`, `show()`, `blame()`, `find()`,
  `remote()`, `gate()`, `view(tool, args)` and `change(args)`. It sends the run's folder as `path`, caps answers at 8,000 bytes with a `[cut: ...]` footer,
  tries `gitforge` and falls back to `forge`, and `change` returns gitforge's own dry run as a plan until `confirm: true`. `grab` is not in it (it writes files).

```ts
console.log(await adapters.forge.status());
console.log(await adapters.forge.gate());   // the push dry run: what would go out, what publish-check says; never pushes
```

The switch hides `adapters.forge` only; `tools.forge` and `tools.gitforge` stay reachable from any run, as they always were. More scripts and what was checked:
[codemode adapters README](../MAIN/codemode/adapters/README.md#forge-a-connector-that-calls-a-gateway-server-2026-12-24).

## Security policy

Tokens
- Taken only from the environment (`GITHUB_TOKEN`, `GH_TOKEN`, `GITLAB_TOKEN`), then from `~/.secrets`, then from the
  `gh auth token` / `glab config get token` credential if that CLI is installed. `FORGE_NO_CLI=1` skips the CLIs.
- `~/.secrets` (lines `NAME=value`, optional `export`) is ignored unless it is a regular file of yours with mode exactly
  0600. A symlink is refused. The error says why it was ignored.
- A token is never printed, logged or put in a plan (plans name the source, such as `env GITHUB_TOKEN`). Every answer and
  error passes a redaction step: the tokens in use, `user:password@` in URLs, and values shaped like `ghp_`, `github_pat_`,
  `glpat-`, `xoxb-`, `AKIA...`, `sk-...`.
- A token is sent only to `github.com`, `gitlab.com`, a host that is a remote of the repository in `path`, or a host in
  `FORGE_HOSTS`. Redirects are followed by hand (5 at most), https only, and the token is dropped as soon as the host or
  port changes (GitHub sends tarballs and assets to a CDN). Plain http is accepted only for loopback, for tests.

Writes
- Nothing is written without `confirm=true`. Without it you get `DRY RUN` and the plan: the branch, the files, the commits
  that would be pushed, the title, the token source. A dry run makes no forge request at all.
- Not offered: a bare `--force`, deleting a branch or tag, `git clean`, `rm`, pushing tags, merge, rebasing merge commits, editing or closing issues. `amend` exists but refuses when HEAD is contained in any remote branch.
  `push` sends `refs/heads/<current>:refs/heads/<current>` only; a rejected push (the remote has newer commits) is an
  error that tells you to merge by hand, or to plan a force push (next section). `push` uses the credentials git already has, not the API token.
- `commit` uses `user.name` and `user.email` from the repository's git config. If either is missing it refuses and says
  so; it never invents an identity. It stages only the paths you list, refuses names such as `.env`, `*.pem`, `*.key`,
  `id_rsa*`, `.netrc`, `credentials*`, and refuses files, staged changes and messages that contain something shaped like a
  token or a private key. Branches are only created, never deleted.

Rewrites, backups and undo (phase P2)
- Every write that rewrites or moves something (amend, fixup, reset, rebase, cherry-pick, revert, stash pop and drop, bisect, an abort) first saves the old HEAD (or the stash commit) as `refs/gitforge/backup/<timestamp>-<what>` and adds a line to `.git/gitforge/backups.jsonl` (mode 0600; the folder is 0700). Nothing is deleted: the refs stay, `undo` never removes one. `reset kind=hard` also saves the uncommitted tracked changes as a second backup (`reset-worktree`, a stash-shaped commit).
- `undo` lists the backups, newest first (`as=json` too). `undo id=<id>` (or `id=last`) shows what would be restored; with `confirm=true` it moves the branch back (`reset --keep`, after saving an `undo` backup of where it was) or, for a saved stash, puts it back into the stash list. It refuses when another branch is checked out or an operation is in progress.
- `rebase base=<onto>` shows the plan: the commits of `base..HEAD` with a number and an action. With `plan=["reword abc1234 new subject", "fixup def5678", "drop 9abcdef"]` (actions pick, reword, squash, fixup, drop, edit; every commit exactly once, drop is explicit) and `confirm=true` it runs `git rebase -i --autostash` with `GIT_SEQUENCE_EDITOR` set to a generated one-line script that copies the prepared todo file; no editor opens. A reworded commit becomes `pick` plus an `exec git commit --amend -F <file>`. Commits that are on a remote branch (`git rev-list --not --remotes`) are refused unless `accept=["commit:abc1234"]` and `reason` name them; the override is echoed and audited. Merge commits in the range are refused. On a conflict the answer is `STOPPED: ...` with the files and marker lines, and `step=continue|abort|skip` goes on; `abort` saves a backup first.
- `resolve file=<path> take=ours|theirs|both` settles all hunks of one conflicted file, `id=<n>` one hunk (numbers come from `repo conflicts`). Markers are only removed, never written; the file is staged only when no marker is left; the original with its markers is saved under `.git/gitforge/resolve-*.orig`. Binary files, delete conflicts and broken markers are refused before anything is written.
- `bisect`: `step=start` (`base` = good, `ref` = bad, default HEAD), `good|bad|skip`, `result`, `reset`, and `step=run cmd=...`, which does all of it in one call. **`run` executes code**: the command runs through `sh -c` in your checkout at every commit the search visits, so it runs whatever those commits contain. It needs `confirm=true` (the dry run prints the plan and runs nothing), a clean tracked worktree, and a `timeout` (default 60 s per run, at most 600; a run over the limit is killed by `timeout -k 2` and stops the search instead of counting as bad). Output is cut to the last 30 lines. `bisect reset` runs at the end whatever the outcome. The command and the commits are audited.
- `stash step=push|apply|pop|drop`: `push` needs `msg` (`files` for a subset); `pop` and `drop` save the stash commit as a backup first. `cherry-pick ref=<commit>` and `revert ref=<commit>` show the diffstat in the dry run, refuse merge commits and a change that is already in HEAD, save HEAD, and stop with the conflict report like `rebase`.
- `reset ref=<commit> kind=soft|mixed|hard` (default mixed) shows the commits that would leave the branch and the files a hard reset overwrites. Every one of these refuses to start while another operation (rebase, merge, cherry-pick, revert, bisect) is in progress.
- `pr`, `issue` and `comment` text goes through the same gate as a commit message: a token-shaped string is refused outright (no override); a personal path (`/home/<name>/`, `/Users/<name>/`), this machine's login name or this repository's `user.email` needs `accept=["body:path:alice"]` (ids are `<title|body|comment>:<path|identity>:<what>`) and `reason`. The dry run says `BLOCKED` and names the ids; a dry run still makes no forge request.

Force push (`change action=push force=true`)
- For a branch that was rewritten on purpose (amend, rebase, a history repair). It never runs `--force`: the push carries
  `--force-with-lease=refs/heads/<branch>:<sha>`, where `<sha>` is the commit this server read from the remote and showed in
  the plan, so a push by someone else in between makes git refuse it.
- The dry run needs the network (`ls-remote`, and a `fetch` of that one branch so the old commits can be counted). It
  shows the branch, the remote head now and the local head, how many commits disappear from the remote with the first 20
  subjects (`(+N more)` after that), how many are added, the relation (`rewrite`: a common ancestor exists and some
  added commits carry the same change as removed ones, found with `git cherry`; `diverged`; `rollback`: the local branch is
  behind; `no common ancestor`), a warning with the author names when removed commits are by someone other than
  `user.email`, whether the branch is the remote's default branch, the lease, the backup ref, and an uncommitted work tree
  as a warning only. It also runs the publish gate of a normal push (`publish-check -H`, same override). The dry run
  is audited like every other.
- `confirm=true` needs `reason` (10 characters or more, why the rewrite is safe; a token-shaped reason is refused). It is
  refused when the remote branch moved after the last dry run, so what you read is what gets replaced. Then the remote head
  is saved as `refs/gitforge/backup/<timestamp>-force-<branch>` (log line with kind `force`, remote and the pushed sha), the
  lease push runs, and one `force-push` line goes to the audit with reason, old sha and new sha (`repo audit` shows
  `old=` and `new=`, and `as=json` has `old` and `new` fields).
- Blocked until named, like published commits in `rebase`: the default branch (`accept=["default-branch:<branch>"]`) and a
  history with no common ancestor (`accept=["unrelated-history:<branch>"]`), both with `reason`.
- Refused: detached HEAD, a remote without that branch (a plain push creates it), nothing to replace, a branch that only
  adds commits (a plain push does it), and the arguments `ref`, `name`, `mirror`, `delete`, `tags` and `all`: only the
  current branch is replaced, never a tag, and deleting stays unsupported. The remote is `branch.<name>.remote`, else `origin`.
- `undo id=<id>` of a `force` backup plans the push back: the same lease, pinned to the sha the force push left. It is
  refused when the remote moved after the force push (later commits would be lost). With `confirm=true` it saves the state it
  replaces as a new backup, so the restore can be undone too. The local branch is not moved.

Publish gate (`change push`, and the secret check of `commit`)
- `push` first runs the `publish-check` program on the repository (`publish-check -H <repo>`: working tree, history and the
  commits not yet pushed). It is found through `MXP_PUBCHECK=/path/to/publish-check`, else on `PATH`. Exit 0 pushes; findings
  are printed as `file:line` and block the push; a crash or unreadable output blocks it too. The dry run runs the check and
  says `BLOCKED` before you confirm anything.
- If the remote is not a folder on this machine (https, ssh: public or unknown) and the checker is missing, the push is
  refused and the message says to set `MXP_PUBCHECK`. A local bare remote may go without it; the answer says the check did not run.
- A reviewed false positive is passed by name: `accept=["src/a.rs:12", "docs/"]` plus `reason="why this is safe"` (at least
  8 characters). An entry is an exact `file:line`, a file, or a folder ending in `/`; `.`, `*` and entries under 3 characters
  are refused, so it is never a blanket. Findings not named still block. Both the accept list and the reason are echoed in the
  answer and written to `audit.jsonl` in the state folder (mode 0600, one JSON line per commit or push call, dry runs included).
- `stage` (a hunk's added lines), `amend` and `fixup` run the same scan and take the same `accept` and `reason`. `commit` takes them for its own scan (a token-shaped string, a literal PEM header). Findings are
  `file:line (what it looks like)`, so you can see which line to fix or accept.

Reading a repository you did not choose
- Every git call runs with `-c core.hooksPath=/dev/null -c core.fsmonitor=false -c protocol.ext.allow=never`,
  `GIT_CONFIG_NOSYSTEM=1`, `--no-ext-diff --no-textconv`, no pager, no prompt, no `GIT_EXTERNAL_DIFF`. A hook, an fsmonitor
  command or an external diff in the repo's config does not run (tested: the hook would create a file).
- Refs and paths from the model are checked (no leading `-`, no `..`, a short alphabet) and always follow `--`.
  Commands have a 60 s limit and an 8 MB output limit.
- Text that came from a forge or from a repo file is untrusted. Issue and comment bodies are printed on lines that start
  with `| ` and a footer says so; control characters and ANSI codes are stripped. Nothing from a forge is executed or
  followed except `Location` redirects described above.
- `grab dir` checks the archive with `tar -tv` before extracting: only regular files and folders, no `..`, no absolute
  or backslash names, no links or devices, at most 20,000 entries and 500 MB unpacked, one top folder. It extracts with
  fixed `tar` arguments (`--no-same-owner --no-same-permissions --keep-old-files`), never overwrites a file, and a refused
  archive creates nothing. Release assets are saved, never opened or run.

Audit, scan and run (phase P3)
- `repo action=audit` reads `audit.jsonl` in the state folder, newest line first, 20 rows by default (`limit` 1 to 200, `page` from 1; `n` still works as the count). `path` keeps one repository and the view also works outside a repository. It is read only and masks every string once more when it reads, so a line that an older build wrote with a token in it comes out as `[masked: ...]` or `***`; the writer now masks too. `as=json` gives `{view, total, page, limit, next_page, entries: [{ts, time, action, repo, dry_run, blocked, blocked_ids, branch, reason, accepted, detail}]}` and always stays under the 4000 byte cut by dropping rows from the end (`omitted` and `hint` say so). Real output, three lines of a throwaway repository:

```
2026-12-24 15:16 run         done  /tmp/demo  cmd=sleep 30 net=false timeout=1
2026-12-24 15:16 run         done  /tmp/demo  cmd=echo hi > out.txt; cat out.txt; touch /etc/x; echo rc=$? net=false timeout=60
2026-12-24 15:16 run         dry   /tmp/demo  cmd=cargo test net=false timeout=60
```

- `repo action=scan` looks for what `publish-check` looks for, in this binary, without that script: the working tree (tracked and untracked files that are not ignored; binaries, files over 1 MB, `*.lock`, `*.min.js`, `*.svg`, `vendor/` and `node_modules/` are counted as not read) and the commits that are not pushed (`@{u}..HEAD`, else the newest 2000). It reports secret shapes, `key = literal` assignments, a password in a URL, sensitive file names (`.env`, `*.pem`), personal paths, this machine's login name and this repository's `user.email`, comment lines with the marks of generated text, and in each unpushed commit an author or committer e-mail that is not a noreply address (shown as `d***@domain`), the login name in names and messages, and secret shapes in the lines the commit added (also when a later commit removed them). A line that contains `publish-check: ok` is skipped. Findings are `kind id what`, ids as `change push` takes them in `accept` (`src/a.rs:3`, `commit:c1eb0cc`, `commit:c1eb0cc:src/a.rs:3`). A value is never printed. `limit` and `page` page the findings; `as=json` gives `{view, clean, files, skipped, commits, range, total, page, next_page, findings: [{kind, id, text}]}`. Real output, with `MXP_PUBCHECK` pointing at nothing:

```
5 finding(s): 1 files read, 0 not read (binary, over 1 MB, lock or vendored), 1 unpushed commits (no upstream: the newest 2000 commits)
secret    commit:c1eb0cc:src/a.rs:3 added a line with a github token
secret    src/a.rs:3 contains a github token
filler    src/a.rs:2 comment with the mark of generated text (robust)
commit    commit:c1eb0cc author and committer e-mail d***@corp.example.com is not a noreply address
commit    commit:c1eb0cc author name, committer name or message holds the login name of this machine
a reviewed false positive is passed to `change push` by id: accept=["<id>"] and reason
```

  `scan` does not replace the push gate: `change push` still runs the external `publish-check` and still refuses a public remote when it is missing. Teaching the gate to fall back to this scan is not done.
- `change action=run cmd=... [timeout=60] [net=true] [confirm=true]` runs a command through `sh -c` inside bubblewrap. Without `confirm=true` it prints the exact `bwrap` argument list and runs nothing. Rules of the sandbox: the whole disk is bound read-only, `/tmp` and the home folder (and `/root`) are empty, only the repository's top folder is writable and its `.git` is read-only again (the command cannot plant a hook or change the config), the environment is cleared (only `PATH`, `HOME=/tmp`, `TMPDIR`, `LANG`, `TERM` are set, so a token in this server's environment is not visible), all namespaces are unshared so there is no network unless `net=true`, a new session, and the sandbox dies with this server. `timeout` is 1 to 600 seconds (default 60); a command over the limit is killed and the answer starts with `STOPPED`. Output is at most 30 lines (the first 10 and the last 20, with a marker for the cut) and goes through the redaction step. If `bwrap` is not found on `PATH` (or `MXP_BWRAP` does not point at an executable), the call is an error, also for a dry run, and nothing runs unsandboxed. If bubblewrap cannot start (an outer sandbox that forbids a nested one), the answer says the command did not run. The command, the dry-run flag, `net` and `timeout` are audited. Real output on a throwaway repository, run with the sandbox on and the command writing inside the repository and outside it:

```
run in sandbox (no network): sh -c "echo hi > out.txt; cat out.txt; touch /etc/x; echo rc=$?"
exit 0 in 0.0 s
hi
touch: cannot touch '/etc/x': Read-only file system
rc=1
```

  and the dry run of `cargo test` (`PATH` and `HOME` were set short for this output):

```
DRY RUN, nothing was run.
sandbox: no network; the disk is read-only, home and /tmp are empty, only /tmp/demo is writable (its .git is read-only), the environment is cleared, 60 s limit
argv: /usr/bin/bwrap --die-with-parent --new-session --unshare-all --clearenv --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp --tmpfs /root --bind /tmp/demo /tmp/demo --ro-bind /tmp/demo/.git /tmp/demo/.git --chdir /tmp/demo --setenv PATH /usr/bin:/bin --setenv HOME /tmp --setenv TMPDIR /tmp --setenv LANG C.UTF-8 --setenv TERM dumb -- sh -c 'cargo test'
THIS EXECUTES CODE, inside the sandbox. To do it, call again with confirm=true.
```

  The command may still do harm inside the repository (it can delete or rewrite files in the work tree, and `net=true` lets it send them out); the sandbox limits where, it does not make the command safe to run.

## What it needs

| Dependency | Why |
|---|---|
| `git` (system) | All local reads and the commit, branch and push. 2.56.1 was used. |
| GNU `tar` (system) | `grab dir`: listing and extraction. 1.35 was used. |
| `gh`, `glab` (optional) | Only to read an existing login with `auth token`. Not required. |
| crate `serde_json` | JSON-RPC messages and forge responses. |
| crate `ureq` 3 (`rustls` feature only) | Blocking HTTPS client. Brings `ureq-proto`, `http`, `httparse`, `rustls`, `rustls-webpki`, `webpki-roots`, `ring`, `base64`, `percent-encoding`, `log`. `reqwest` was not needed. |

Cargo lists 29 crates besides `gitforge`. No dependency was added by the rename, the gate or the remote reads. No async runtime, no `anyhow`, no schema crate, no git library.

Environment: `FORGE_HOSTS=host=gitlab|github,...` names self-hosted forges (and lets them receive a token);
`FORGE_GITHUB_API` / `FORGE_GITLAB_API` override the API base (GitHub Enterprise, tests); `FORGE_NO_CLI=1`;
`MXP_FORGE_DIR` for the saved long outputs and default `grab` folder (default `$HOME/.local/share/mxp/forge`, mode 0700).

Config for the gateway:

```toml
[[server]]
name = "gitforge"
command = "/path/to/mxp/target/release/gitforge"
manifest = "/path/to/mxp/crates/adapters/gitlab/tools.json"
```

Renamed from forge: the crate folder is still `crates/adapters/gitlab` and the environment names are unchanged
(`FORGE_HOSTS`, `FORGE_GITHUB_API`, `FORGE_GITLAB_API`, `FORGE_NO_CLI`, `MXP_FORGE_DIR`). The build also writes a second binary
`forge`, the same program, for one release. To keep an old entry beside the new one, leave
`name = "forge"` with `command = ".../target/release/forge"` in the gateway config and add the `gitforge` entry above;
both answer the same tools, and agents then see `forge.*` and `gitforge.*`. Remove the old entry when nothing calls it.
Cargo prints one warning for it (`main.rs` is present in multiple build targets); the alias has `test = false`, so tests run once.

Files: `src/gate.rs` is the publish gate (parsing `publish-check` output, the accept rules, the audit line);
`src/remote.rs` is `forge tree`, `log` and `contributors`; `src/hunks.rs` parses `git diff` into hunks with ids (file plus a 32-bit FNV-1a hash of the hunk lines, so ids survive staging a neighbour; `~2` marks a duplicate) and applies one; `src/views.rs` is the graph, branches, compare, conflicts, stash and hunk list; `src/backup.rs` is the backup refs, their log and `undo`; `src/state.rs` reads which operation is in progress and builds the conflict report; `src/rebase.rs` is the rebase plan and the continue, abort and skip steps shared with cherry-pick and revert; `src/resolve.rs` settles conflict hunks; `src/bisect.rs` is the bisect steps and the one-call run; `src/audit.rs` is the audit view and the JSON size fit; `src/scan.rs` is the native scan; `src/sandbox.rs` is `change run` (the bubblewrap argument list, the time limit, the output cut); `src/p3_tests.rs` tests those three on throwaway repositories, with a real bubblewrap when the machine allows one; `src/pick.rs` is reset, stash writes, cherry-pick and revert; `src/p2_tests.rs` tests all of those on throwaway repositories; `src/local_tests.rs` tests them and the hunk, amend and fixup writes against throwaway repositories; `src/net.rs` also counts requests and reads the rate limit headers.

## Measured

On this repository (72 tracked files, 6 commits), release build, one process per call including start-up, mean of 20 runs:

| Call | Time |
|---|---|
| `repo status` | 5 ms (plain `git status --porcelain=v2`: 2 ms) |
| `blame lines` on `Cargo.toml` | 5 ms |
| `blame summary` on `external/src/main.rs` | 8 ms |
| `tools/list` size | 5,059 bytes compact |
| binary | 3,064,392 bytes (release profile: LTO, strip, `panic = abort`) |
| memory | 12.5 MB peak (largest child of the measuring process, includes the git it starts) |

Real calls, anonymous (no token, `FORGE_NO_CLI=1`), one `info` per host: GitHub `octocat/Hello-World` (2 requests, rate limit 9 of 10 left on the search
bucket, core 60 an hour) and GitLab `gitlab.com/gitlab-org/gitlab-runner` (3 requests, 497 of 500 left). Both answered with stars, forks,
language and dates. Nothing else was sent to a real forge.
One more real anonymous read for P2: `forge ci repo=octocat/Hello-World ref=master` returned `checks on master: 7 success` and two workflow runs (2 requests, rate limit 58 of 60 left); GitLab pipelines were not read for real.
Test run: 106 tests (93 before force push, 85 before P3, 66 before P2, 43 before the gate, the remote reads and the local views), about 8 s. They use throwaway repositories in the temp folder, a local bare repository as the push
target, and a fake HTTP server on 127.0.0.1 that plays GitHub and GitLab: every `forge` action on both providers, every
`change` write, `grab` file, dir and asset, token headers, token never in output, token dropped on redirect, a symlink
in an archive, no overwrite.

## Coverage

Honest comparison. "yes" means the same job in one call; "part" means the common case only.

| Job | git | gh | glab | GitLens | gitforge |
|---|---|---|---|---|---|
| status, log, diff, show, branches, tags, stash list | yes | - | - | part | yes (read only) |
| blame by line with age, range history, owners of a range | yes | - | - | yes | yes (text or JSON; no inline view, no heatmap) |
| commit graph, branches ahead/behind, compare, conflicts, stash show | yes | - | - | part | yes (read only) |
| stage one hunk, amend, fixup | yes | - | - | - | yes (hunk by id, amend only if unpushed) |
| rebase as a plan, reset, cherry-pick, revert, stash push/pop/drop, undo | yes | - | - | part | yes (backup ref first, `undo`; no merge commits, no editor) |
| settle a conflict per file or hunk | yes (by hand) | - | - | part | yes (`resolve`, markers never rewritten) |
| bisect with a test command | yes | - | - | - | yes (`run` executes code, needs confirm, time limit) |
| search code, `-S`, `-G`, message, author | yes | search | - | part | yes |
| commit, new branch, push | yes | - | - | part | yes, guarded; force only with a lease, a reason and a backup |
| merge, checkout of files, tags, delete | yes | merge | merge | part | no, on purpose |
| issues and PRs/MRs: list (state, paging), read, comment, create | - | yes | yes | part | yes (no edit, close, label, merge, review submit) |
| CI runs, jobs, failing log, checks of a ref | - | yes | yes | - | yes (text or JSON; no rerun, no artifacts) |
| releases, contributors, stars/forks/licence | - | yes | yes | - | list and read (paged); asset download |
| list a folder or the log of a repo you have not cloned | - | api | api | - | yes |
| fetch one file or folder without cloning | - | api | api | - | yes |
| check for secrets before a push | hooks | - | - | - | yes (publish-check, named override, audit line) |
| scan the tree and unpushed commits for secrets, personal paths, author e-mails | hooks | - | - | - | yes (`repo scan`, no external script; values masked) |
| run a command with no network and a read-only disk | bwrap by hand | - | - | - | yes (`change run`, needs bubblewrap, confirm, time limit) |
| read the log of what this server changed | - | - | - | - | yes (`repo audit`) |
| Gitea, Bitbucket, Gerrit, other forges | - | - | - | - | no |
| search issues across a whole org, projects, gists, workflows, secrets, auth login | - | yes | part | - | no |

## Not covered, not verified

- Force push (13 tests in `src/force_tests.rs`, plus one real run of the built binary over stdio on a throwaway repository with a local bare remote, `GIT_CONFIG_GLOBAL` and `GIT_CONFIG_SYSTEM` at `/dev/null`): the plan text, the 20 line cut, refusals (detached HEAD, no remote branch, fast-forward, nothing to replace, `ref` `mirror` `delete` `tags` `all`), the reason rule, the default branch and unrelated history blocks, a colleague's push after the dry run (refused, their commit kept), the lease alone against a stale sha (git's own rejection, remote untouched), the backup ref and log line, the audit line, `undo` plan and restore, `undo` refused after a later push. Not tried: a real GitHub or GitLab remote (branch protection, a hook that rejects the push, a server that does not allow fetching the branch), a history of thousands of commits (the `git cherry` pass is the likely slow part, not timed), submodules, a shallow clone, `push.default` or `remote.<name>.pushurl` set differently from the fetch URL (the lease is checked against the fetched `refs/remotes/<remote>/<branch>`). A history rewrite across the whole branch (what `git filter-branch` does) is not built; see ROADMAP.
- Phase P3 (`repo audit`, `repo scan`, `change run`, the audit view of the widget) was tested on throwaway repositories in a temp folder, with `GIT_CONFIG_GLOBAL` and `GIT_CONFIG_SYSTEM` at `/dev/null`, a fake login name, a local bare remote for the unpushed range, and secret-shaped strings built at run time. `change run` was exercised for real with bubblewrap: the write inside the repository, the refused writes to `/etc` and `.git`, no network (only `lo` in `/proc/net/dev`), the cleared environment, the 30 line cut and the kill at the time limit. Those tests skip with a message when bubblewrap cannot start, so on a machine that forbids a nested sandbox only the argument list and the refusals run. `net=true` was shown in the dry run only; a real call with the network on was not made. A command that starts many processes or writes gigabytes was not tried. `scan` was run on small repositories only (the limit is 20,000 files and 500 findings); on a large history the `git log -p` pass is the likely slow part (not timed). The real `publish-check` was not compared with `scan` on the same repository, so a shape one finds and the other misses is possible. The scan does not look at the author e-mails of pushed commits.

- Phase P2 (rebase, resolve, bisect, stash, cherry-pick, revert, reset, undo, the text gate, `ci` of a ref, the JSON views) was tested on throwaway repositories in a temp folder, with `GIT_CONFIG_GLOBAL` and `GIT_CONFIG_SYSTEM` pointing at `/dev/null`, a local bare repository for the published-commit check, and the fake HTTP servers for the forge writes and reads. The release binary was also run once over stdio on a throwaway repository (bisect dry run and run, hard reset, undo list). Nothing was written to a real forge. `bisect run` was tried with `sh`, `grep` and `sleep` commands only; a test suite that runs for minutes, a command that spawns background processes, or a repository with submodules or hooks that matter was not tried. Rebase was tried on linear history only; the tests apply `reword`, `fixup` and `drop` and refuse a leading `squash`; `squash` and `edit` applied for real are not tested (they go through the same generated todo file).
- `undo` of a rebase or reset moves the branch with `reset --keep`; if the same files changed since, git refuses and the answer says so. Backups are never pruned: `git for-each-ref refs/gitforge/backup` shows them and `git update-ref -d` removes one by hand.
- The personal-path and login-name check of the text gate is a substring and path-shape test; a name that is also an ordinary word is blocked until named in `accept`, and a path in another shape (a Windows drive other than `C:\Users\`, a network share) is not found.

- GitLab calls were tested only against the fake server, shaped from the GitLab REST documentation. GitHub was tested
  against the fake server and once anonymously against the real API (`repo info`). No write was sent to a real forge.
- The `glab config get token` credential lookup is not tested: `glab` is not installed here. `gh auth token` is the same
  code path and was not exercised by the tests either (`FORGE_NO_CLI=1` there).
- The publish gate was tested with a fake `publish-check` script and a local bare remote; the real `publish-check` was not run
  through it. A remote on a forge is treated as public or unknown without asking the forge whether it is private.
- The local views and hunk writes were tested on small throwaway repositories (nine-line files, two branches), not on a large or binary-heavy one; binary files and mode-only changes have no hunk and are skipped. `repo graph` uses `git log --graph --all`, so it shows every branch, capped at `n` commits. `blame` age is computed from author time at the moment of the call. Merge is not offered.
- The commit check for a wrong author e-mail is not in `commit` itself; `repo scan` (and `publish-check -H` at push time) covers the unpushed commits.
- `push` and `push force=true` over ssh or https rely on your own git credential setup; only a local bare remote was tested.
- GitHub `tree` pages locally (the contents API answers a whole folder at once); `recursive=true` uses the git trees API and GitHub may truncate huge trees. Very large repositories may make `blame summary` slow
  (it blames the whole file).
- `grab dir` holds the archive in memory (64 MB limit) and needs GNU tar; it was not tried with BSD tar.
- Windows is not supported (`/dev/null` hook path, Unix modes for `~/.secrets`).

Author: Gucixdev. License: as the workspace.
