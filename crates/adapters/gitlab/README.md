# gitforge

One MCP server for git and the sites that host it: your local repository, GitHub, GitLab, who wrote which line,
and fetching a file from a repo you have not cloned.

**For everyone.** A small model can use git through six tools (it was called `forge` before; see "Renamed from forge") instead of dozens. It can look at the state of a
project, find who changed a line and why, read an issue or a failed build, and, only when you allow it, commit, push
and open a pull request. Nothing is changed without `confirm=true`, and the dangerous commands (force push, deleting,
rewriting history) do not exist in this server.

**For engineers.** A single Rust binary (2.7 MB) that calls the system `git` with fixed argument lists and no shell,
and speaks the GitHub and GitLab REST APIs over `ureq` + rustls. No async runtime, no MCP library: the stdio JSON-RPC
loop is a few dozen lines in `src/main.rs`. The whole tool list is 4,028 bytes of compact JSON (3,212 before the rename and the new actions); `tools.json` is the same
list pretty-printed, 7,188 bytes (5,871 before), generated from the binary's own `tools/list`.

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

## Tools

Every tool takes `action`. `as=json` works on `repo` (status, log, branches, compare, conflicts, hunks, stash) and `blame` (lines, who) too: one object with a `view` field. `forge` lists take `n` (page size, 1 to 100) and `page` (from 1; a full page ends with `[page 1 is full: page=2 for more]`), and `as=json` returns the same data as `{"view", "items", "next_page", "spent"}` for a program to read. Every `forge` answer ends with what it cost, for example `[2 requests, rate limit 57 of 60 left]`. Paths default to the current folder. Answers are short lines, cut to about 4000 bytes
(head 60 percent, tail 40 percent); the whole text is saved to a file whose path is printed in the cut marker.

| Tool | Actions | What it does |
|---|---|---|
| `repo` | status, log, graph, diff, show, branches, compare, conflicts, hunks, tags, remotes, stash | The local repository. `diff` gives a per-file summary, or the patch with `file`; `ref=staged` for the index. `graph` draws the ASCII lanes of every branch (`n` commits). `branches` adds ahead/behind against `origin/HEAD`, else `main`, else `master`. `compare ref=a..b` gives ahead/behind, the commits and the changed files since the fork point. `conflicts` lists the files and the marker lines. `hunks` lists the unstaged (or `ref=staged`) hunks with ids. `stash id=0` shows one entry. |
| `blame` | lines, history, who, summary | GitLens in text: who changed each line with the age of the change (`lines=10-20` or `:function`), the history of a range (`git log -L`) or file, ownership of a file or, with `lines`, of that range (lines per author and the last commit that changed it), a file summary. |
| `find` | code, added, changed, msg, author, path | `code` searches the working tree; `added` is `git log -S` (when did this text appear or vanish), `changed` is `-G`, `msg` and `author` search the log. `ref=all` searches every branch. |
| `forge` | info, tree, log, contributors, issues, issue, prs, pr, ci, job, releases | Reads GitHub or GitLab without cloning, chosen from the remote's host. `info` gives stars, forks, watchers, open issues and PRs, licence, language, archived, topics, dates. `tree` lists a folder at a ref (`file=`, `ref=`, `recursive=true`), `log` pages the commits (`ref`, `file`), `contributors` ranks by commits. `pr` bundles the PR, checks, reviews and comments; `ci id=N` bundles the jobs and the tail of the first failing log. |
| `change` | commit, stage, unstage, amend, fixup, branch, push, pr, issue, comment | The only writer. Plan first, `confirm=true` to do it. `push` runs the publish gate (below). `stage` and `unstage` move one hunk (`id` from `repo hunks`) into or out of the index with `git apply --cached`; the file on disk is not touched. `amend` rewrites the last commit only while it is on no remote branch; `fixup id=<commit>` makes a `fixup!` commit for a later `git rebase --autosquash`. |
| `grab` | file, dir, asset | Fetch one file, a folder or the whole repo, or a release asset, without cloning. |

`forge` and `grab` take `repo`: `owner/name` (GitHub), `gitlab:group/project`, `host/group/project` or a URL. Without it
they read the remotes of `path` (`origin` first). Numbers may be sent as numbers or as text.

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
- Not offered: force push, deleting a branch or tag, `reset`, `rebase`, `git clean`, `rm`, pushing tags. `amend` exists but refuses when HEAD is contained in any remote branch.
  `push` sends `refs/heads/<current>:refs/heads/<current>` only; a rejected push (the remote has newer commits) is an
  error that tells you to merge by hand. `push` uses the credentials git already has, not the API token.
- `commit` uses `user.name` and `user.email` from the repository's git config. If either is missing it refuses and says
  so; it never invents an identity. It stages only the paths you list, refuses names such as `.env`, `*.pem`, `*.key`,
  `id_rsa*`, `.netrc`, `credentials*`, and refuses files, staged changes and messages that contain something shaped like a
  token or a private key. Branches are only created, never deleted.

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
`src/remote.rs` is `forge tree`, `log` and `contributors`; `src/hunks.rs` parses `git diff` into hunks with ids (file plus a 32-bit FNV-1a hash of the hunk lines, so ids survive staging a neighbour; `~2` marks a duplicate) and applies one; `src/views.rs` is the graph, branches, compare, conflicts, stash and hunk list; `src/local_tests.rs` tests them and the hunk, amend and fixup writes against throwaway repositories; `src/net.rs` also counts requests and reads the rate limit headers.

## Measured

On this repository (72 tracked files, 6 commits), release build, one process per call including start-up, mean of 20 runs:

| Call | Time |
|---|---|
| `repo status` | 5 ms (plain `git status --porcelain=v2`: 2 ms) |
| `blame lines` on `Cargo.toml` | 5 ms |
| `blame summary` on `external/src/main.rs` | 8 ms |
| `tools/list` size | 4,028 bytes compact |
| binary | 2,770,680 bytes (release profile: LTO, strip, `panic = abort`) |
| memory | 12.5 MB peak (largest child of the measuring process, includes the git it starts) |

Real calls, anonymous (no token, `FORGE_NO_CLI=1`), one `info` per host: GitHub `octocat/Hello-World` (2 requests, rate limit 9 of 10 left on the search
bucket, core 60 an hour) and GitLab `gitlab.com/gitlab-org/gitlab-runner` (3 requests, 497 of 500 left). Both answered with stars, forks,
language and dates. Nothing else was sent to a real forge.
Test run: 66 tests (43 before the gate, the remote reads and the local views), 1.2 s. They use throwaway repositories in the temp folder, a local bare repository as the push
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
| stage one hunk, amend, fixup | yes | - | - | - | yes (hunk by id, amend only if unpushed; no rebase, no reset) |
| search code, `-S`, `-G`, message, author | yes | search | - | part | yes |
| commit, new branch, push | yes | - | - | part | yes, guarded; no force |
| merge, rebase, reset, checkout of files, tags, delete | yes | merge | merge | part | no, on purpose |
| issues and PRs/MRs: list (state, paging), read, comment, create | - | yes | yes | part | yes (no edit, close, label, merge, review submit) |
| CI runs, jobs, failing log | - | yes | yes | - | yes (no rerun, no artifacts) |
| releases, contributors, stars/forks/licence | - | yes | yes | - | list and read (paged); asset download |
| list a folder or the log of a repo you have not cloned | - | api | api | - | yes |
| fetch one file or folder without cloning | - | api | api | - | yes |
| check for secrets before a push | hooks | - | - | - | yes (publish-check, named override, audit line) |
| Gitea, Bitbucket, Gerrit, other forges | - | - | - | - | no |
| search issues across a whole org, projects, gists, workflows, secrets, auth login | - | yes | part | - | no |

## Not covered, not verified

- GitLab calls were tested only against the fake server, shaped from the GitLab REST documentation. GitHub was tested
  against the fake server and once anonymously against the real API (`repo info`). No write was sent to a real forge.
- The `glab config get token` credential lookup is not tested: `glab` is not installed here. `gh auth token` is the same
  code path and was not exercised by the tests either (`FORGE_NO_CLI=1` there).
- The publish gate was tested with a fake `publish-check` script and a local bare remote; the real `publish-check` was not run
  through it. A remote on a forge is treated as public or unknown without asking the forge whether it is private.
- The local views and hunk writes were tested on small throwaway repositories (nine-line files, two branches), not on a large or binary-heavy one; binary files and mode-only changes have no hunk and are skipped. `repo graph` uses `git log --graph --all`, so it shows every branch, capped at `n` commits. `blame` age is computed from author time at the moment of the call. Interactive rebase, merge, cherry-pick and stash push are not offered.
- The commit check for a wrong author e-mail is not in `commit`; `publish-check -H` covers unpushed commits at push time.
- `push` over ssh or https relies on your own git credential setup; only a local bare remote was tested.
- GitHub `tree` pages locally (the contents API answers a whole folder at once); `recursive=true` uses the git trees API and GitHub may truncate huge trees. Very large repositories may make `blame summary` slow
  (it blames the whole file).
- `grab dir` holds the archive in memory (64 MB limit) and needs GNU tar; it was not tried with BSD tar.
- Windows is not supported (`/dev/null` hook path, Unix modes for `~/.secrets`).

Author: Gucixdev. License: as the workspace.
