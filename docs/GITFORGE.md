# gitforge: what it must have

Status: plan, 2026-12-24. Today the server is `forge` (crates/adapters/gitlab, 6 tools). This file is the target. It is
written for agents first: a human gets the same data later through a dashboard widget, not a second implementation.

Reference points: magit (its manual was read for branch, rebase and diff-range; the rest of its command list is from
memory, not checked against the manual) and GitLens (blame, line history, graph; VS Code only, parts proprietary, so
ideas only, no code).

## Rules for every tool

- Text by default, `as: "json"` for the same data as JSON. Ids are stable (a hunk id is file plus a hash of the hunk).
- Every list is capped in bytes and ends with a `[cut: N of M ...]` line that says how to get the rest.
- Positions are `file:line`, so a result feeds graphify (`show`, `links`) without translation.
- Writes are a dry run unless `confirm=true`. No editor is ever opened: messages and rebase plans are arguments.
- Nothing is deleted: a discard, a hard reset or a branch delete first writes a backup ref `refs/gitforge/backup/...`
  or a patch under `.git/gitforge/`, and the result names it. `undo` restores the last backup.
- `tools/list` stays near 4,000 bytes: about eight tools, each with an `action` argument.
- Every write is audited (who, via which server, what, the dry-run flag).

## Read (no network, no write)

| Need | Detail |
|---|---|
| status | branch, upstream, ahead and behind, staged, unstaged, untracked, state of a rebase, merge, cherry-pick or bisect in progress |
| diff | worktree, staged, `a..b`, `a...b`; stat only, per file, per hunk with ids; word diff; a context size |
| log | filters: author, since, path, message, pickaxe (`-S`, `-G`), merges; one-line and graph forms; per-file with `--follow` |
| show | one commit with stat; a file at a ref |
| blame | a line range, author, age in words, commit subject, ignore-revs, move and copy detection |
| history | of a line range (`-L`), of a file, of a symbol (file and range from graphify) |
| refs | branches with ahead and behind and last commit, merged or not; tags; reflog; remotes |
| stash, worktree, submodule | list and show |
| conflicts | files in conflict, the conflicting hunks with both sides and the base |
| compare | two refs: commits only on each side, files changed, a summary line |

## Write (dry run unless confirm)

| Need | Detail |
|---|---|
| stage, unstage | file, hunk id, line range; `git apply --cached` underneath |
| discard | a hunk or file of the worktree, after a patch backup |
| commit | message from the argument; amend; fixup or squash aimed at a commit; trailers; author checked against the configured identity |
| branch | create, switch, rename; delete only when merged, or with a reason |
| merge, cherry-pick, revert | with the conflict state returned in the same form as `conflicts` |
| rebase | a non-interactive plan given as a list (pick, reword, squash, fixup, drop), autostash, then continue, skip, abort |
| reset | soft and mixed; hard only with confirm and a backup ref |
| stash | push, apply, pop; drop only with confirm and a backup |
| tag | lightweight and annotated |
| bisect | start, good, bad, skip, run with a command, reset |
| conflict resolve | take ours, theirs or a given text per file or hunk, then mark resolved |
| fetch, pull, push | pull is fast-forward only; push below |

## Before anything leaves the machine (the "no lipa" part)

- push runs `publish-check` (secrets, identity, paths, filler) on the repo and the unpushed commits and refuses on any
  finding. Override: `accept` (ids or `file:line`) and a required `reason`, both echoed and audited.
- commit scans the staged diff for secrets and for a wrong author or e-mail before the commit exists.
- no bare force-push: `push force=true` is `--force-with-lease` pinned to the sha read from the remote, with confirm, a reason of 10 characters or more, a backup ref of the old remote head and an audit line; the default branch and an unrelated history need `accept` by name.
- no rewrite of commits that are already pushed; amend and rebase refuse them.
- the repo's own test command (set once, for example in `.gitforge`) can be required green before push.

## Remote, without cloning (GitHub and GitLab)

| Need | Detail |
|---|---|
| repo | stars, forks, watchers, open issues and PRs, licence, language, topics, last push, archived, default branch |
| content | a tree or a file at a ref (the API, not a clone); `grab` stays for a folder download |
| history | commits, compare of two refs, releases, tags, contributors, activity per week |
| issues, PRs | list with filters, show with comments and review state; create and comment only with confirm |
| CI | runs for a ref, failed jobs, the tail of a job log |
| limits | the rate limit left is part of every answer; ETag cache so a repeated read costs nothing |

## Isolation

- `run`: shallow clone into a throwaway folder under the working directory, then one command in the sandbox
  (bubblewrap, no network by default, output tail and exit code). The clone folder is kept for inspection, not deleted.
- `scan`: no execution at all; licence, size, languages, dependency files, whether CI exists, from the API or a clone.

## From codemode

Decision 2026-12-24: gitforge stays its own server (own binary, own widget, git credentials in its process), and codemode gets a connector for it, not a copy.
`adapters.forge` is a codemode adapter that calls the gateway tools `gitforge.*` (or `forge.*` on an older gateway) through the run's bridge: `status`, `log`, `diff`,
`show`, `blame`, `find`, `remote`, `gate` (the push dry run), `view(tool, args)` and `change`, which is a plan until `confirm: true`. It lists as kind `dev` in
`adapters.list()` next to deepwiki and coderabbit, with the same on/off switch. The raw tools stay open too: `tools.forge.repo(...)` and `mx forge.repo '{...}'` work today
(with an absolute `path`). The split the roadmap wondered about earlier ("part of codemode as adapters, or a separate server") is neither: one server, two doors. The switch
hides the adapter, not the tools. Details and scripts: [codemode adapters README](../crates/adapters/MAIN/codemode/adapters/README.md#forge-a-connector-that-calls-a-gateway-server-2026-12-24).

## Not planned

Interactive rebase editor, merge-tool UI, git-flow helpers, LFS management, git notes. Revisit when an agent asks.

## Under the hood

Nothing here reimplements git. Local work calls the `git` program (plumbing where the output must be stable:
`rev-list`, `diff-tree`, `for-each-ref`, `apply --cached`, `blame --porcelain`); remote work uses the GitHub and GitLab
HTTP APIs; the push gate calls `publish-check`; `run` uses bubblewrap. The value is the argument shape, the caps, the
dry runs, the backups and the checks, not a new git.

## Priorities

| P | Item | State |
|---|---|---|
| P0 | name `gitforge` (`forge` stays as alias); push gate with named override; commit scan for secrets and identity | done in tree 2026-12-24 (identity scan: only via publish-check -H at push) |
| P0 | remote reads and stats (repo, tree, log, releases, contributors, issues, PRs) | done in tree 2026-12-24 |
| P1 | local reads: blame with age, line and file history, graph, refs, conflicts, compare | done in tree 2026-12-24 (refs: via branches and tags) |
| P1 | hunk staging, commit forms (amend, fixup), JSON mode for every view | done in tree 2026-12-24 (JSON on every repo and blame view since P2) |
| P2 | rebase plans, bisect, stash, undo from backup refs, conflict resolve | done in tree 2026-12-24 (also reset, cherry-pick, revert; throwaway repos only; `squash` and `edit` rebase actions not exercised by tests) |
| P2 | CI runs and logs, issue and PR writes with confirm | done in tree 2026-12-24 (fake HTTP servers; one real anonymous GitHub `ci` read; GitLab pipelines not read for real) |
| P3 | `run` in isolation and `scan`, plus the `repo audit` view | done in tree 2026-12-24: `change run` (bubblewrap, read-only disk, repository writable with `.git` read-only, empty home and `/tmp`, cleared environment, no network unless `net=true`, `confirm=true`, 60 s default and 600 s max, 30 line output), `repo scan` (tree plus unpushed commits, author e-mails, masked values, no external script) and `repo audit` (newest first, paged, masked); 93 tests; tool list 5,346 B, still 6 tools. Real bubblewrap exercised inside a nested sandbox; `net=true` shown in the dry run only. `change push` still needs the external `publish-check`; a fallback to `scan` there is not done |
| P3 | dashboard widget on the JSON views | done in tree 2026-12-24: `crates/adapters/gitlab/widget.js`, read only (see the README of the adapter); the Audit tab reads `repo audit` (newest first, 20 a page, older and newer buttons), tested against a row sample from the real binary |
