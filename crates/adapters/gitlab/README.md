# forge

One MCP server for git and the sites that host it: your local repository, GitHub, GitLab, who wrote which line,
and fetching a file from a repo you have not cloned.

**For everyone.** A small model can use git through six tools instead of dozens. It can look at the state of a
project, find who changed a line and why, read an issue or a failed build, and, only when you allow it, commit, push
and open a pull request. Nothing is changed without `confirm=true`, and the dangerous commands (force push, deleting,
rewriting history) do not exist in this server.

**For engineers.** A single Rust binary (2.4 MB) that calls the system `git` with fixed argument lists and no shell,
and speaks the GitHub and GitLab REST APIs over `ureq` + rustls. No async runtime, no MCP library: the stdio JSON-RPC
loop is a few dozen lines in `src/main.rs`. The whole tool list is 3,212 bytes of compact JSON (`tools.json` is the same
list pretty-printed, 5,871 bytes, written by `mxp manifest forge`, so the gateway's own client has read it).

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

Every tool takes `action`. Paths default to the current folder. Answers are short lines, cut to about 4000 bytes
(head 60 percent, tail 40 percent); the whole text is saved to a file whose path is printed in the cut marker.

| Tool | Actions | What it does |
|---|---|---|
| `repo` | status, log, diff, show, branches, tags, remotes, stash | The local repository. `diff` gives a per-file summary, or the patch with `file`; `ref=staged` for the index. |
| `blame` | lines, history, who, summary | GitLens in text: who changed each line (`lines=10-20` or `:function`), the history of a range or file, ownership by lines, a file summary. |
| `find` | code, added, changed, msg, author, path | `code` searches the working tree; `added` is `git log -S` (when did this text appear or vanish), `changed` is `-G`, `msg` and `author` search the log. `ref=all` searches every branch. |
| `forge` | info, issues, issue, prs, pr, ci, job, releases | Reads GitHub or GitLab, chosen from the remote's host. `pr` bundles the PR, checks, reviews and comments; `ci id=N` bundles the jobs and the tail of the first failing log. |
| `change` | commit, branch, push, pr, issue, comment | The only writer. Plan first, `confirm=true` to do it. |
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
- Not offered: force push, deleting a branch or tag, `reset`, `rebase`, `amend`, `git clean`, `rm`, pushing tags.
  `push` sends `refs/heads/<current>:refs/heads/<current>` only; a rejected push (the remote has newer commits) is an
  error that tells you to merge by hand. `push` uses the credentials git already has, not the API token.
- `commit` uses `user.name` and `user.email` from the repository's git config. If either is missing it refuses and says
  so; it never invents an identity. It stages only the paths you list, refuses names such as `.env`, `*.pem`, `*.key`,
  `id_rsa*`, `.netrc`, `credentials*`, and refuses files, staged changes and messages that contain something shaped like a
  token or a private key. Branches are only created, never deleted.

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

Cargo lists 29 crates besides `forge`. No async runtime, no `anyhow`, no schema crate, no git library.

Environment: `FORGE_HOSTS=host=gitlab|github,...` names self-hosted forges (and lets them receive a token);
`FORGE_GITHUB_API` / `FORGE_GITLAB_API` override the API base (GitHub Enterprise, tests); `FORGE_NO_CLI=1`;
`MXP_FORGE_DIR` for the saved long outputs and default `grab` folder (default `$HOME/.local/share/mxp/forge`, mode 0700).

Config for the gateway:

```toml
[[server]]
name = "forge"
command = "/path/to/mxp/target/release/forge"
```

## Measured

On this repository (72 tracked files, 6 commits), release build, one process per call including start-up, mean of 20 runs:

| Call | Time |
|---|---|
| `repo status` | 5 ms (plain `git status --porcelain=v2`: 2 ms) |
| `blame lines` on `Cargo.toml` | 5 ms |
| `blame summary` on `external/src/main.rs` | 8 ms |
| `tools/list` size | 3,212 bytes compact |
| binary | 2,532,632 bytes (release profile: LTO, strip, `panic = abort`) |
| memory | 12.5 MB peak (largest child of the measuring process, includes the git it starts) |

`forge info` against the real GitHub (anonymous, `octocat/Hello-World`, one call) worked over rustls.
Test run: 43 tests, 0.9 s. They use throwaway repositories in the temp folder, a local bare repository as the push
target, and a fake HTTP server on 127.0.0.1 that plays GitHub and GitLab: every `forge` action on both providers, every
`change` write, `grab` file, dir and asset, token headers, token never in output, token dropped on redirect, a symlink
in an archive, no overwrite.

## Coverage

Honest comparison. "yes" means the same job in one call; "part" means the common case only.

| Job | git | gh | glab | GitLens | forge |
|---|---|---|---|---|---|
| status, log, diff, show, branches, tags, stash list | yes | - | - | part | yes (read only) |
| blame by line, range history, ownership | yes | - | - | yes | yes (text; no inline view, no heatmap) |
| search code, `-S`, `-G`, message, author | yes | search | - | part | yes |
| commit, new branch, push | yes | - | - | part | yes, guarded; no amend, no force |
| merge, rebase, reset, checkout of files, tags, delete | yes | merge | merge | part | no, on purpose |
| issues and PRs/MRs: list, read, comment, create | - | yes | yes | part | yes (no edit, close, label, merge, review submit) |
| CI runs, jobs, failing log | - | yes | yes | - | yes (no rerun, no artifacts) |
| releases | - | yes | yes | - | list and read; asset download |
| fetch one file or folder without cloning | - | api | api | - | yes |
| Gitea, Bitbucket, Gerrit, other forges | - | - | - | - | no |
| search issues across a whole org, projects, gists, workflows, secrets, auth login | - | yes | part | - | no |

## Not covered, not verified

- GitLab calls were tested only against the fake server, shaped from the GitLab REST documentation. GitHub was tested
  against the fake server and once anonymously against the real API (`repo info`). No write was sent to a real forge.
- The `glab config get token` credential lookup is not tested: `glab` is not installed here. `gh auth token` is the same
  code path and was not exercised by the tests either (`FORGE_NO_CLI=1` there).
- `push` over ssh or https relies on your own git credential setup; only a local bare remote was tested.
- Paginated lists stop at the first page (at most 100 items). Very large repositories may make `blame summary` slow
  (it blames the whole file).
- `grab dir` holds the archive in memory (64 MB limit) and needs GNU tar; it was not tried with BSD tar.
- Windows is not supported (`/dev/null` hook path, Unix modes for `~/.secrets`).

Author: Gucixdev. License: as the workspace.
