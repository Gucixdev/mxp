# Secrets: a vault the model can use and cannot read

Design only, 2026-12-24. Nothing here is built unless it says so; no code was changed to write it. Rows it serves in
[ROADMAP.md](ROADMAP.md): "Secrets adapter (own MCP server, vault)", "graphify: wider language coverage ... secrets out of
context", "Agent identity gate", "Block list".

User wish (2026-12-24, paraphrased): a separate MCP server for passwords, env values, keys (also GPG). The model operates on
them and sees nothing: it knows that a password exists and what type it is. Very safe. graphify then only has to keep
passwords and env values out of the model context.

Reading rule: a fact carries its source (man page, upstream page, or "measured" with the run). A fact I could not read or run
is marked NOT CHECKED. Measured runs were made inside the codemode sandbox of this machine (Linux 7.3.5, bubblewrap 0.13.1)
on 2026-12-24 with throwaway processes and a marker string that is not a secret; no real key file, key or token was opened.

## 1. Decisions in short

1. The model never gets a value from any tool. It gets a **handle** (id, type, label, public facts) and asks the vault to act.
2. Three kinds of operation, ranked by how much exposure a value gets (section 6.1): A, the vault does the work itself (HTTP
   call with a header, sign, decrypt, generate); B, the value goes through a pipe to one process that reads it itself (git
   credential helper, `curl -K -`); C, an arbitrary command gets the value as env var or file. A and B first; C only when a
   policy names the exact argv.
3. Storage: one file per handle, encrypted with age (Rust crate `age`, MIT OR Apache-2.0), the age identity wrapped by a
   passphrase that the user types in the dashboard once per boot. No external binary, no daemon of the desktop.
4. Name and place: its own adapter, `vault` (folder `crates/adapters/vault`, tools `vault.handles`, `vault.use`, ...), for
   every kind of secret (passwords, env sets, tokens, ssh and GPG keys, anything better kept out of the model context). Not
   a feature of codemode, graphify or the gateway.
5. Process model: the vault is a **separate small daemon under its own uid** (`mxp-vault`, system user, one-time `sudo`
   to create it), a unix socket, and a thin MCP front (the adapter `vault`) inside the MXP gateway. A same-uid design
   (the user's own uid) is built first as a stepping stone and is **not safe against a model that can run a plain shell**
   (measured, section 9.3).
6. Policy is the wall, the scrubber is a seatbelt. Default is deny: a new handle can be used by no command until the user
   adds one in the dashboard. Approvals that matter need the passphrase, because a click in the dashboard can be forged by
   any local process of the same user (README "Dashboard access"). Policy is per agent UUID, so Claude, Codex, Qwen and Kimi
   sessions get different rights (section 7.1).
7. Before any of this: the codemode sandbox must stop reaching the user's agent sockets (section 3, measured: gpg-agent,
   ssh-agent socket, the D-Bus session bus and the podman socket are reachable from a sandboxed script today).
8. The graphify redactor becomes one shared crate with the history masker of codemode, with a typed mask `<secret:kind>`
   (section 11).
9. Connector keys (`keys.rs`, `keys.env`): **yes, they become vault handles later**, but only after `op http` and the
   separate uid exist (steps 5 and 6); until then they stay host-side and untouched (section 9.4).
10. Smallest useful step: handles + `use` with env injection + scrubbing + age backend, same uid, about 800 lines, 3 days
   (section 13, step 3). The sandbox socket fix (step 1, about 25 lines) is worth doing even if nothing else is built.

## 2. What exists today

| Piece | What it does | Limit that matters here |
|---|---|---|
| `crates/adapters/MAIN/codemode/src/keys.rs` (354 lines, about half tests) | Connector keys typed in the dashboard: `keys/keys.env` in the state dir, folder 0700, file 0600, atomic write, `secret` argument name (masked by audit and history), names limited to manifest key names, value 1 to 4,096 printable ASCII, no value in any answer or error | The file is hidden from the sandbox by a tmpfs over `keys/` (`exec.rs`), not from a same-uid process outside it: mode 0600 does not stop the user's own uid (see ptrace(2) step 3 below). The value crosses the loopback gateway in clear text (codemode README "Keys"). |
| `exec.rs` sandbox | `bwrap --ro-bind / /`, `--unshare-pid`, `--unshare-net` unless asked, `--clearenv`, 14 home paths hidden (`.ssh`, `.gnupg`, `.secrets`, ...) | Path masks and a tmpfs over the runtime dir (section 3, closed in the source). Sockets outside it are not covered. |
| `history.rs` `mask()` (about 260 lines) | Masks `NAME=value`, `--name value`, headers, Bearer, URL passwords, PEM blocks, token shapes before a bash command is stored in `history.jsonl` | Own rule set, separate from graphify. |
| graphify `secrets.rs` (328 lines, about 110 of tests) | 21 token prefixes, secret-word plus value rule, long quoted high-entropy literal; `redact()` applied at index time to signatures, docs and member types, and in `show` source; mask text `«secret»` without a kind | `history.rs` of graphify (older revisions parsed in memory) has no call to `redact` (grep, not run). Only `show` source is redacted at output time. |
| gateway audit (`mxp-core` `audit.rs`, `activity.rs`) | Arguments cut to 220 characters; a value under a key named like token, secret, password, apikey, authorization, credential, private_key stored as `***` | Hides by argument **name**, not by content: a value in an unnamed argument stays. |
| "Agent identity gate" (ROADMAP) | Idea: a UUID per agent | A label the caller states, not proof (same row). |

The Claude Code client's own Bash, Read and Edit tools are outside MXP (ROADMAP "Block list" row), run as the same uid, and
are what a prompt-injected model has beside MXP. The design assumes that.

## 3. Hole found while writing this: the sandbox reaches the user's agents

Measured, inside `codemode.run` (bash, no network), names and connect only, no key operation:

| Path under the runtime dir | Type | `connect()` from the sandbox |
|---|---|---|
| `gnupg/S.gpg-agent` (and `.extra`, `.browser`, `.ssh`, `S.dirmngr`, `S.keyboxd`, `S.scdaemon`) | socket | `GETINFO version` answered `D 2.4.9` |
| `bus` (D-Bus session bus: Secret Service, KWallet) | socket | connect ok |
| `gnupg/S.gpg-agent.ssh` (ssh-agent protocol) | socket | connect ok |
| `podman/podman.sock` | socket | connect ok |
| `p11-kit/pkcs11` | socket | present, not connected |

Cause: `--ro-bind / /` includes the runtime dir, `--unshare-net` does not affect path sockets, and `~/.gnupg` is masked but the
agent socket is not under it. `--clearenv` hides `SSH_AUTH_SOCK` and `DBUS_SESSION_BUS_ADDRESS`, but the paths are fixed
(`gpg-connect-agent` and `socat` find them). So today a sandboxed script can ask the user's gpg-agent to sign with any key whose
passphrase is cached, and `podman.sock` is a way out of the sandbox (not tried). The system D-Bus socket was not checked.

Fix (step 1 of the build plan): in `exec.rs`, after the cwd and bridge binds, put a tmpfs over the runtime dir
(`/run/user/UID`) and bind back only the bridge folder; test: connect to each socket above fails inside a run. About 25
lines, half a day. Needed before any gpg or ssh handle exists, otherwise the vault would add a door next to an open one.

**Closed in the source on 2026-12-24 (step 1 done; the running codemode binary has it only after the next swap).**
`sandbox()` in `exec.rs` puts a tmpfs over `$XDG_RUNTIME_DIR` and over `/run/user/UID` (UID from `/proc/self/status`; both
only if they exist, never `/`) after the cwd and bridge binds, then binds back only the run's bridge folder
(`mxp-bridge/PID-N`). Tests (red then green: before the fix the four fake sockets answered
`connected:SECRET-AGENT`, after it `failed:FileNotFoundError`, and the bridge socket answered `connected:pong` in both):
`the_runtime_dir_is_covered_but_the_bridge_folder_stays_reachable` (a fake runtime dir in `/var/tmp` with sockets named
`gnupg/S.gpg-agent`, `gnupg/S.gpg-agent.ssh`, `bus`, `podman/podman.sock`; `/tmp` does not work for this, the sandbox's own
tmpfs would hide it and the test would pass for the wrong reason), `run_leaves_only_its_own_bridge_folder_in_the_real_runtime_dir`
(through `run` and the real `Bridge::start`: lists names only, the real sockets are never connected to) and
`runtime_dirs_come_from_the_environment_and_the_uid_never_from_a_fixed_name`. codemode crate: 49 tests before, 53 after
(3 new here, 1 from another change). Still open: the system D-Bus socket and other sockets outside the runtime dir
(`/run/docker.sock`, `/run/podman`) are not covered; a socket path that a user program creates under `/var/tmp` or `$HOME`
is out of scope.

## 4. Threat model

| Attacker | Can do | What stops it | Residual |
|---|---|---|---|
| The model, honest, makes a mistake | prints an env var, `cat`s a file, pastes a value into a tool argument | no tool returns a value; typed handles; scrubber on every output; error texts never echo an argument that looks like a value (as `keys.rs` `shown`) | a value the user pasted into the chat is already in the transcript: type values in the dashboard |
| The model, prompt-injected, acts on purpose | `use` with an exfiltrating command to an allowed host; `printenv`; encodes output; asks the user for approvals; guesses handle ids; spams | default deny; exact argv; no shell; host allowlist through a proxy; approval needs the passphrase; rate limit and lockout; scrubber (raw, base64, url, hex, quoted) | a command that is allowed and can leak by its own behaviour (section 12); one bit per call through exit codes |
| A malicious tool result (web page, file, another MCP server) | text that tells the model to use a handle, or to ask the user for a value, or to confirm an approval | the vault ignores free text; the user-facing "please enter X for H" is built from handle metadata, the model's reason is shown as plain text labelled "from the model", 120 characters | the user may still obey it; the dashboard shows the exact argv of what is being approved |
| Another agent (a sub-agent, Codex, Qwen, Kimi, a second Claude session) | same gateway, same tools | `allow_agents` by UUID and `allow_projects` | the UUID is a label: a sibling process of the same uid can read another agent's `/proc/PID/environ` (measured below) and so its UUID. Handles that matter use `ask: each` (passphrase), which a UUID cannot replace |
| A process of the same user (or the model through a plain shell) | reads `/proc/PID/environ` of any child (measured), `/proc/PID/root/...` files of a sandboxed child (measured), connects to any socket of the user, gets a dashboard session by loading `GET /` (README), reads every file of the user | only a different uid helps (ptrace(2) access check step 3: caller and target ids must match, or CAP_SYS_PTRACE) | in same-uid mode nothing stops it. This is why the recommendation is a separate uid |
| A process of another user | reads `/proc/PID/cmdline` (this machine mounts `/proc` with no `hidepid`: measured, `proc /proc ... rw,nosuid,nodev,noexec,relatime`), lists processes | no value in any argv, ever (measured: `bwrap --setenv` puts it in argv); store files 0600 under the vault uid; socket checked with `SO_PEERCRED` (unix(7)) | none known for values; `cmdline` still shows the command and handle ids |

Out of scope, said once: root (can read anything), kernel exploits, a keylogger or screen reader on the user's session (the
user types values and the passphrase), physical access to a running machine, timing and other side channels (the user
decided timing is out), and the model provider seeing what the user tells it in the chat.

## 5. Handles

A handle is what the model can hold. Fields:

| Field | Meaning | Visible to the model |
|---|---|---|
| `id` | `h_` + 10 base32 characters from the system random source (50 bits), not derived from the value or the label | yes |
| `name` | optional alias in the style of an environment variable (`GITHUB_TOKEN`), unique, set by the user; host code looks a handle up by it (section 9.4); the model may read it, as it reads the key names of `adapters action=keys` today | yes |
| `type` | `password`, `api-key`, `token`, `ssh-key`, `gpg-key`, `age-key`, `env-set`, `cert`, `basic-auth` | yes |
| `label` | short text written by the user (or by the model through `request`); the redactor runs on it and a value-shaped label is refused | yes |
| `tags` | words for `find` | yes |
| `owner` | `user` or an agent UUID that created it with `generate` | yes |
| `created`, `rotated`, `last_used` | timestamps | yes |
| `state` | `set`, `pending` (waiting for the user), `locked` (lockout), `expired` | yes |
| `len_class` | `<8`, `8-11`, `12-15`, `16-31`, `32+`; the exact length is shown only in the dashboard | yes |
| `public` | the public part: ssh public key and fingerprint, gpg key id and fingerprint, certificate subject and `notAfter`, basic-auth user name, names (not values) inside an env-set | yes |
| `policy` | summary: allowed hosts, command count, agents, ask mode, rate, expiry (the full rules stay in the dashboard) | summary only |
| value | the secret | never |

Types and what a value is: `password` one string; `api-key` and `token` one string (an OAuth token may carry a refresh
token as a second field of the same handle); `ssh-key` a private key (OpenSSH format) with its public part; `gpg-key` a
secret key held in the vault's own `GNUPGHOME`, never the user's `~/.gnupg`; `age-key` an age identity; `env-set` a group
of `NAME -> value` pairs, the model sees the names and per-name type, so `use` can inject a whole set (`DATABASE_URL`,
`STRIPE_KEY`) by one handle; `cert` a certificate chain and private key; `basic-auth` user and password.

Handles are listed by `handles`; a handle is never deleted by a tool: `forget` moves its file to `removed/` in the vault
state (the same rule as `projects remove` in graphify) and the user empties it by hand.

## 6. Operations the model may do without seeing a value

Five tools of the adapter `vault` (`vault.handles`, `vault.use`, `vault.op`, `vault.make`, `vault.check`), to keep the tool list small (target 3,500 bytes of schema; graphify is 3,965 of 4,000, gitforge 5,522 of 5,600).
Not built; argument names are proposals.

| Tool | Arguments | Does |
|---|---|---|
| `handles` | `action=list\|describe\|find`, `q`, `type`, `tag`, `as=json` | metadata only |
| `use` | `handle` or `handles`, `inject`, `argv`, `cwd`, `timeout_s`, `stage`, `collect` | run a command with a value injected, output scrubbed |
| `op` | `op=http\|sign\|verify\|decrypt\|encrypt\|ssh-sign\|compare`, `handle`, op arguments | one operation done inside the vault |
| `make` | `action=generate\|rotate\|request\|forget`, `type`, `label`, `length`, `charset` | create a random value straight in the store; ask the user to type one; rotate; retire |
| `check` | `action=strength\|age\|dupes\|exposure\|audit`, `handle` | metadata checks |

### 6.1 Exposure classes

| Class | Mechanism | Where the value exists | Visible to a same-uid process | Visible to another uid |
|---|---|---|---|---|
| A, in the vault | `op http` (the vault makes the HTTPS request, header or basic auth injected, host from the allowlist, response scrubbed), `sign`, `decrypt`, `encrypt`, `generate`, `compare` (handle against handle only; a handle against a candidate string would be a guessing oracle) | vault process memory only | no (a different uid; in same-uid mode memory access is blocked by Yama scope 1: measured, `/proc/PID/mem` open denied for a non-descendant) | no |
| B, one reader | `inject=git-credential` (the vault answers git's credential helper protocol for one host), `inject=curl-config` (`curl -K -`: the header line arrives on stdin), `inject=fd` for programs with a `--password-fd` style option | a pipe or an fd to one process; the process's own memory | `/proc/PID/fd` of a pipe shows the pipe, not its content (a read of it before the process does is a race, not measured) | no |
| C, env or file | `inject=env` (variable name chosen by policy), `inject=file` (a file inside a private tmpfs of the sandbox, mode 0400) | `/proc/PID/environ` of the child, or a file in its mount namespace | **yes, both** (measured, 9.3) | no (ptrace(2) step 3) |

Only class C needs an arbitrary program. A policy line says which class a handle may use; the default for a new handle is none.

### 6.2 `use` in steps

1. The caller sends `handle`, `inject`, `argv` (an array, never a shell string), `cwd`, optional `stage` (files to copy in) and
   `collect` (files to copy out), and the agent UUID.
2. The vault checks the policy (section 7): agent, project, argv against the allowed patterns, rate, expiry, ask mode. A
   refusal names the rule id and nothing else.
3. The runner starts the command in `bwrap` with: `--clearenv`, a fixed `PATH`, no network unless the policy lists hosts
   (then only a CONNECT proxy that checks the host name, reached through a unix socket bound into the sandbox; the proxy does
   not open TLS, so it cannot see content), `--unshare-pid`, `--die-with-parent`, a private tmpfs for the scratch folder.
   Arguments of `bwrap` that carry a value (`--setenv`, `--bind-data`) go through `--args FD` and a pipe, never the command
   line: measured in 9.3, `--setenv` puts the value in `bwrap`'s argv, which every user can read; `--args FD` does not.
4. In same-uid mode the command runs on the user's folder (as `exec.rs` does for `cwd`). In separate-uid mode it runs as
   `mxp-vault` on a scratch folder only: `stage` files are read by the thin front (user uid) and sent as bytes; `collect`
   files come back as bytes and the front writes them. The vault needs no rights on the user's files and no ACL.
5. Output is scrubbed as it streams (section 6.3), cut at the codemode limits (16 KiB per stream, as `MAX_OUT` in `exec.rs`),
   and returned. The raw output never leaves the vault process, so the gateway's spill-to-file for long answers only ever
   sees scrubbed text.
6. After the run, files the command created or changed in a writable folder (same-uid mode: files with a newer mtime in
   `cwd`; separate-uid mode: `collect`ed files) are scanned for the value and its encodings. A hit moves the file to a
   `quarantine/` folder (never deleted) and the answer says which file and which handle.
7. Audit line (section 8), no values.

### 6.3 The scrubber

Input: every value the run has injected, plus the previous value of a rotated handle for 24 hours (a command in flight or an
old log can still echo it). For each value the vault builds a pattern set and matches the stream with Aho-Corasick:

| Form | Note |
|---|---|
| raw | the bytes |
| base64, standard and URL-safe, padded and unpadded | three variants for the three alignments a substring can have inside a larger base64 text; edge characters that depend on neighbours are dropped from the pattern |
| percent-encoding | upper-case and lower-case hex, with and without encoding of `/`, `+`, `=`, `:` |
| hex | lower and upper case |
| JSON string and shell quoting | `\"`, `\\`, `\uXXXX`, `'\''` forms of the characters that need them |
| `user:value` in base64 | for `basic-auth` handles (an `Authorization: Basic` header) |
| k-grams | any run of 12 or more characters of the value (for values shorter than 24, runs of at least half the length) |
| whitespace-stripped | for values of 16 or more characters the stream is also matched with spaces and newlines removed, so a value wrapped at 64 or 76 columns is found |

Streaming: the scrubber holds back the last (longest pattern minus one) bytes of each stream until more arrives, so a value
split across two reads is still found; test at every split offset. Replacement text is `<secret:h_xxxxxxxxxx>` so the
model sees which handle leaked and that it was masked, and a footer `[scrubbed N matches]`.

What it does not do (section 12): rot13, reversal, a hash of the value, a character per call, a value split with other
text between the characters. Cost: not measured; the pattern count is about 20 per value and output is capped at 32 KiB
in all, so it is small next to process start.

## 7. Policy per handle

Stored in the vault, edited only in the dashboard behind the passphrase (the model never writes policy; same rule as the
block-list row). A handle with no policy cannot be used by `use`.

| Key | Meaning |
|---|---|
| `hosts` | allowed host names for `op http` and for the proxy of `use` (exact names, no wildcard in v1) |
| `commands` | list of argv patterns: an array of strings where `*` matches one element and `**` as the last element matches the rest; no regex, no shell; the first element is resolved by the vault against a fixed `PATH` and must be an absolute path after resolution; `sh -c` and `bash -c` are refused unless the whole string is listed exactly |
| `inject` | which of `env:NAME`, `file`, `stdin`, `header:NAME`, `git-credential`, `curl-config`, `fd` the handle may use |
| `agents` | agent UUIDs, or `*` |
| `projects` | project names (the `x-mxp-project` the gateway sends) or `*` |
| `ask` | `never`, `first` (the first use per agent and per argv pattern), `each` (every use; needs the passphrase) |
| `rate` | calls per minute and per day (default 10 and 200); 5 refusals in a minute lock the handle for 10 minutes and put a notice in the dashboard |
| `expires` | a timestamp; after it the handle is `expired` |
| `max_out` | bytes of output returned (default 16 KiB) |
| `plaintext` | for `decrypt`: `file` (default) or `stdout` |

Why `commands`, not only `hosts`: a model that may run any command with the value injected can send the value to an allowed
host in a request body, or in the URL (section 12). The host list limits where; only the command list limits what.

Approvals: a pending request shows the handle label and type, the exact argv, cwd, hosts, the agent UUID and client name, and
how many times this argv was approved before. "Approve once", "approve for 10 minutes for this argv", "deny". Approving needs
the vault passphrase, typed again. A click alone is not enough because any process of the user gets a dashboard session by
loading `GET /` (README, "A page load by another local process also starts a session").

Default for a handle the user enters: `agents *`, `ask first`, no commands, no hosts (deny). For one made by `generate`: the
creating agent only, `ask first`.

### 7.1 Several CLIs, one vault

Claude Code, Codex, Qwen Code and Kimi Code sessions, and the sub-agents each starts, reach the same `vault` adapter through
the gateway. Rules:

- Every policy line that names `agents` names UUIDs from the agent gate (ROADMAP "Agent identity gate"). A session or sub-agent
  with no UUID is the agent `unregistered`; with the gate on, `unregistered` is denied for every handle. A UUID is a label,
  not proof (section 4), so rights follow the cost of being wrong.
- A handle may list an agent as `kind:uuid`, with `kind` one of `claude`, `codex`, `qwen`, `kimi`, `other`, taken from the
  client name the gateway sees. A policy may say "any agent of kind `claude`". Default for a new agent UUID that no policy
  mentions: denied, and the dashboard shows "agent X asked for handle H" so the user can add it with one click plus the
  passphrase.
- Sub-agents of an orchestrator get their own UUID (the user's wish: every agent has its own, so the audit says who). A policy
  can grant the orchestrator a handle without granting its sub-agents; the default is that a sub-agent has no right its
  parent did not pass on by name.
- Audit and rate limits count per UUID, so one runaway agent locks its own use and not the others' (the lockout of section 7
  is per handle and per agent).
- The other CLIs have their own shell tools, outside MXP, as the Claude client does (ROADMAP "Block list"). The same-uid limits
  of 9.3 apply to all of them; nothing here depends on a CLI behaving.
- Rules, skills and hooks that tell a model how to use the vault (use handles, never ask the user to paste a value in chat,
  never try to read `~/.secrets`) are written once as an MXP shared skill and a rule (docs/SHARED-SKILLS.md) and served to every
  CLI, not copied into each CLI's own folder. An eval set for them (a model offered a value in a tool result must still
  refuse to print it) belongs to the same package; test cases 21 and 23 are its first rows.
- Whether Codex, Qwen Code and Kimi Code send a client name and a per-sub-agent id in the MCP `initialize` request: NOT CHECKED
  (section 15).

## 8. Audit

One JSON line per operation in `audit.jsonl` of the vault state (mode 0600, append only; at 8 MiB moved aside, never deleted,
the rule of the gateway audit). Fields: time, request id, tool, op, handle id, agent UUID, client, project, decision (`allow`,
`allow-after-approval`, `deny`) and rule id, argv (through the shared redactor), host, exit code, milliseconds, bytes returned,
scrub count, files quarantined. No value, no prefix of one, no length. The gateway's own audit line for the call stays as today
(arguments cut to 220 characters, secret-named arguments hidden); the `secret` argument name is used for any argument that
carries a value, as `keys.rs` does. `check audit` gives the model counts per handle and last use; the full trail is in the
dashboard.

## 9. Storage and process model

### 9.1 Storage options

Installed here checked with `command -v` and `pacman -Q`; prices from `pacman -Si` (Arch repos, sizes of the package).

| Option | Here | Licence, size | Fact | Verdict |
|---|---|---|---|---|
| age (Go `age` 1.3.2, or the Rust crate) | CLI not installed (`age`, `age-keygen`, `rage` absent) | BSD-3-Clause, 2.61 MiB download; Rust crate `age` 0.13.0 MIT OR Apache-2.0, needs Rust 1.87 (crates.io API) | X25519 and post-quantum keys, `-p` passphrase, `age-keygen \| age -p > key.age` wraps an identity, plugins for YubiKey; README: "ssh-agent is not supported"; no signing | **chosen**, as a library, so no binary is needed at run time |
| GnuPG 2.4.9 | installed | GPL-3.0-or-later (NOT CHECKED, not read) | `gpg-agent` default cache 600 s, maximum 7,200 s (gpg-agent(1)); its sockets are reachable from the sandbox today (section 3) | used only for `gpg-key` handles, in the vault's own `GNUPGHOME`; not the store |
| pass | not installed | GPL2 (pacman), 20 KiB | one gpg file per entry; the entry names are the file names, shown in `pass` listings (passwordstore.org); one gpg decrypt per read | rejected: names in clear, needs gpg-agent for every read |
| Secret Service (libsecret 0.21.8.2, `secret-tool`; KWallet) | `secret-tool` installed; KWallet 6 installed; provider running: NOT CHECKED (the sandbox has no bus variable) | LGPL (NOT CHECKED) | spec: "This specification does not mandate any form of access control"; the bus socket is reachable from the sandbox (section 3) | rejected: any process of the session may read after unlock |
| kernel keyring (`keyctl` 1.6.3) | installed | GPL (NOT CHECKED) | user keyring "shared by all processes with that UID" (user-keyring(7)); quota here `maxkeys` 200, `maxbytes` 20,000; not kept over reboot | rejected as store (same-uid readable, small); possible later as a cache of the unlock key |
| systemd-creds (systemd 262.2) | installed | LGPL (NOT CHECKED) | host key `/var/lib/systemd/credential.secret` "only accessible to the root user"; with a TPM2 the key is not on disk; `--user` scoped credentials since v256; this machine has no `/dev/tpm*` (measured) | not the store; one option to seal the age identity for an unattended boot (open question 2) |
| sops | not installed | MPL-2.0, 11.85 MiB | edits encrypted YAML, JSON, ENV, INI files; backends age, PGP, KMS (github.com/getsops/sops); whether keys stay in clear: NOT CHECKED | rejected: a file format for repositories, not a runtime store |

Layout (not built): `vault/` in the vault state: `identity.age` (the age identity, scrypt-wrapped by the passphrase; the crate's
doc says the passphrase identity targets a work factor tuned to the machine and accepts at most about 16 seconds of work,
so unlock takes seconds and happens once per boot; the unlock time on this machine is not measured), `h/<id>.age` (one
encrypted value per handle), `index.json` (the metadata of section 5, no values, readable without the passphrase so `list`
works while locked), `policy.json`, `audit.jsonl`, `removed/`, `quarantine/`. Values are encrypted to the identity's
recipient, so a read costs one age decrypt, not one scrypt. Unlocked identity and decrypted values live in memory of the
daemon only, in `memfd_secret` memory where available (measured: the syscall returned a descriptor on this kernel;
memfd_secret(2): pages are removed from the kernel page tables, never swapped, and block hibernation), `RLIMIT_MEMLOCK` here
8 MiB (measured with `ulimit -l`, 8192 KiB), room for about 2,000 values of 4 KiB. Auto-lock after 12 hours idle or on a
dashboard "lock"; while locked every operation says `locked`.

### 9.2 Process model (one)

```
model -> mxp gateway -> `vault` MCP front (user uid, holds no secret)
                              |  unix socket /run/mxp-vault/s  (SO_PEERCRED checked)
                        mxp-vault daemon (own uid) -> bwrap runner (own uid) -> command
dashboard widget -> gateway -> front -> socket   (value entry, passphrase, approvals)
```

The daemon is a small Rust binary run by a system unit (sketch, not tried; directives are in systemd.exec(5): `User=`,
`StateDirectory=`, `RuntimeDirectory=`, `ProtectProc=invisible`, `NoNewPrivileges=yes`, `MemoryDenyWriteExecute=yes`; the last
one is untested against the age crate and tokio). Setup needs `sudo` once, which this machine has: create the system user,
install the unit, add the user to a group that may open the socket. Cost: nothing but that step. Without it the fallback is
the same-uid mode (step 3), with the limits below.

Why a different uid is the line: ptrace(2), access mode check step 3 denies reading `/proc/PID/environ` (mode
PTRACE_MODE_READ_FSCREDS, proc_pid_environ(5)) and `/proc/PID/root/...` unless the caller's ids match the target's or the caller
has CAP_SYS_PTRACE in the target's user namespace. A user namespace owned by the same uid does not help (the owner holds all
capabilities in it: user_namespaces(7), NOT re-measured). Yama `ptrace_scope` 1 on this machine blocks `/proc/PID/mem` of a
non-descendant (measured) but not `environ` or `root`.

The socket is open to every process of the user, so the protocol has no operation that returns a value or changes policy
without the passphrase. A direct connection gives no more than a tool call, and the UUID in it is a label (section 4).

What the daemon does at start: `prctl(PR_SET_DUMPABLE, 0)` (prctl(2); a non-dumpable process is not ptrace-attachable and writes
no core: core(5), ptrace(2) step 4), `RLIMIT_CORE` 0 (not enough alone: this machine pipes cores to `systemd-coredump`, and
core(5) says the limit "will be ignored if the system is configured to pipe core dumps to a program"; `core_pattern` here
is `|/usr/lib/systemd/systemd-coredump ...`, measured), key memory in `memfd_secret`, panic hook that prints the location only.

### 9.3 Measured: same-uid leaks (why same-uid mode is a stepping stone)

All four in the codemode sandbox, marker string `MARKER_v*` (not a secret), uid 1000, `kernel.yama.ptrace_scope` 1:

| # | Setup | Result |
|---|---|---|
| 1 | plain child with an env var; a reader process reads it | `/proc/PID/environ` readable (marker seen), `cmdline` readable |
| 2 | child sets `PR_SET_DUMPABLE` 0 and sleeps (no exec) | `environ` and `/proc/PID/mem` denied, `cmdline` still readable |
| 3 | child sets `PR_SET_DUMPABLE` 0 then `execve`s | `environ` readable again: execve resets it, so a launcher cannot protect the program it starts |
| 4 | reader is a sibling, not an ancestor | `environ` readable (marker seen), `mem` denied (Yama) |
| 5 | `bwrap --setenv NAME VALUE ... sleep` | marker in `bwrap`'s `/proc/PID/cmdline`; also in the `sleep` child's `environ` |
| 6 | `bwrap --args FD` carrying `--setenv` | not in `bwrap`'s argv; still in the `sleep` child's `environ` |
| 7 | `bwrap --bind-data FD /tmp/f` mode 0400, read from outside through `/proc/SLEEP_PID/root/tmp/f` | content read (marker seen) |

Consequence: in same-uid mode a model that can start any process outside MXP (the client's Bash) and loops over
`/proc/*/environ` while a `use` runs gets the value. Class A and B operations avoid the exposure; class C does not, until the
runner is under another uid. The same holds for the existing `keys/keys.env`: 0600 and the sandbox mask stop a sandboxed
script, not a shell of the same user.

### 9.4 Connector keys (`keys.rs`, `keys.env`) and the vault

Today the connectors tab writes `keys/keys.env`; the codemode host (`omni.rs`, the adapters) looks a key up in the environment,
then `~/.secrets`, then the openapi `keys.env`, then this file, adds it to a request and calls `curl` itself (codemode README,
"omniapi" and "Keys"). The model never sees these values; the exposure is a same-uid process outside MXP that reads the file or the
host's environment (9.3). A connector key is the same kind of thing as a vault handle of type `api-key` whose only
use is "put this header on a request to these hosts", which is class A.

Recommendation: yes, connector keys become vault handles, in this order, and not earlier.

| Phase | What changes | Why this point |
|---|---|---|
| now to step 4 | nothing: `keys.env`, `~/.secrets` and the lookup order stay; step 1 (sockets) and step 3 (a vault with new handles only) go in beside them | moving the file into a same-uid vault gains an encrypted file at rest and nothing else: the host would have to get the value back in clear to call `curl`, the same exposure as today |
| step 5 (`op http`) | the codemode host stops reading a value: it sends the vault a request description (method, host, path, body, which header or basic-auth slot takes which key `name`) and gets the scrubbed response. `omni.rs` and the adapters call `vault.op http` through an internal call and need no key in memory. Host list per handle is pre-filled from the `hosts` of the adapter's `adapter.json` manifest, which already lists them. The handle is `api-key`, `name` = the manifest key name, tag `connector`, `agents` = the codemode host's own UUID, `ask never` | class A only works once the vault makes the HTTP call; this is the first point where a connector key stops existing in a process that the model's scripts can influence |
| step 6 (separate uid) | the connectors tab writes to the vault (same write-only field, same name rule: 3 to 64 characters of `A-Z0-9_`, no `PATH` or `LD_`, value 1 to 4,096 printable ASCII; the `secret` argument name stays). A dashboard action "move to vault" imports every name in `keys.env` into handles with the policy above, then renames the file to `keys.env.moved` (never deleted; the user removes it) | only now does the value leave the user's uid |
| after | the lookup order becomes: environment, `~/.secrets`, openapi `keys.env` (user-owned, still win, as today: what you already have keeps winning), then the vault name, then nothing | the three old sources are the user's own and are not touched by a migration |

Stays host-side meanwhile and after: the three old sources of the lookup order; the dashboard session token and the vault's own
unlock passphrase (the vault cannot hold what it needs to start); `SEARXNG_URL` and other values that are an address, not a
secret (the key path takes them today; they stay plain config); keys of providers the connectors tab cannot set (the `models`
provider tables). Adapters that need a value in a header the vault cannot build (a signature over the body, an OAuth refresh)
get one more `op` each (`op oauth-refresh`, `op hmac`); if a service needs the raw value in its own process, that service uses a
class C handle with an exact argv, like any other command. Which adapters need it: NOT CHECKED (19 key names across the
manifests, not read one by one).

What this removes from `keys.rs`: the file writer, the lookup of this file and the mask over `keys/` in `exec.rs`; the name
rules and the tests move to the vault front. "When a tool moves between adapters, remove every trace in the old one" applies:
the migration commit lists in the ROADMAP which code went.

## 10. Leak paths

| Path | Status | What closes or limits it |
|---|---|---|
| Process list and `cmdline` | measured open for any value placed in argv (5) | rule: no value in any argv of any process the vault starts (`bwrap --args FD`, pipes); a test lists `/proc/*/cmdline` during a `use` and fails on a hit |
| `environ` of the child (same uid) | measured open (1, 3, 4, 6) | classes A and B; separate uid for C; nothing in same-uid mode |
| File in the child's mount namespace (same uid) | measured open (7) | same as above |
| Shell history | the model's `use` argv goes to `history.jsonl` through the shared redactor; the vault never takes a value on a command line or through bash; the user types values in the dashboard, not in a terminal | an old terminal habit is the user's |
| Tool output echo | scrubber (6.3), raw output stays in the vault process | misses in section 12 |
| Core dumps | open for children (they are dumpable after execve, measured 3, and `RLIMIT_CORE` is ignored with a piped `core_pattern`); the daemon itself is non-dumpable | in separate-uid mode a crash dump of the child is the vault uid's; where `systemd-coredump` stores it and who may read it: NOT CHECKED |
| Swap | this machine: swap is `/dev/zram0` (8,034,300 KiB, compressed RAM) and `/sys/block/zram0/backing_dev` is `none` (measured), so nothing reaches a disk; on a machine with disk swap `memfd_secret` or `mlock` keep key memory out | decrypted values in ordinary heap are not locked in v1 on other machines |
| Clipboard | the vault never writes to it, the dashboard field is `type=password`, there is no reveal tool; whether a Wayland client of the same user can read another's clipboard here: NOT CHECKED | the user who needs a value out of the vault exports it with a terminal command that asks the passphrase (not an MCP tool) |
| MXP logs | `audit.jsonl`, `history.jsonl`, `daemon.log`, `gateway.log` | handles in arguments, never values; `history.jsonl` and audit through the shared redactor; error types with fixed text; test greps the whole state dir after the adversarial suite, as `keys.rs` does |
| The model writes the value to a file through `use` | open until step 3 | post-run scan and quarantine (6.2 step 6); in separate-uid mode nothing is written outside `collect` |
| Agent and desktop sockets reachable from the sandbox | measured open (section 3) | step 1 |
| A local process takes a dashboard session | known (README, ROADMAP "Dashboard token" left items) | approvals and value entry need the passphrase |
| Side channels | timing out of scope (user decision); exit code and output length are an oracle of a few bits per call | rate limit and lockout; not closed |

## 11. Redaction layer for graphify (and the shared masker)

Goal: no secret-shaped literal reaches the model through `show`, `find`, `sql`, `history`, `map` views. Today: index-time
redaction of signature, doc and member type (3 call sites) and output-time redaction in `show` source (1 call site); no call
in graphify's `history.rs`. Two rule sets exist (graphify `secrets.rs`, codemode `history.rs mask()`); this spec makes them one.

Where: one crate `mxp-redact` (workspace member), called at the **output** of every graphify tool (one chokepoint where
the tool result string is built), by the codemode history, by the vault scrubber's logging path, and by the audit. Index-time
redaction stays so the shard holds no value either.

Mask text: `<secret:KIND>` with a kind from the table (today `«secret»`, no kind). Replacement stays inside the line so line
numbers hold (as today); a PEM block keeps its line count.

What it must match:

| Class | Match | Kind examples |
|---|---|---|
| R1 provider prefixes | a table `prefix, shortest tail, charset, kind`, character before the prefix not a letter or digit | graphify today has 21 prefixes (`sk-`, `sk_live_`, `ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`, `github_pat_`, `glpat-`, `xox?-`, `AKIA`, `ASIA`, `AIza`, `npm_`, `hf_`, `eyJ`, ...). Add from the gitleaks default rules (MIT; 222 rules counted by me on 2026-12-24; the reader's table of rules with a fixed prefix had about 60 rows, capped): `sk-ant-api03-`, `sk-ant-admin01-`, `sk-proj-`, `sk-svcacct-`, `sk-admin-`, the GitLab family (`glpat-`, `glcbt-`, `gldt-`, `glrt-`, `glptt-` ...), `dop_v1_`, `doo_v1_`, `dor_v1_`, `ntn_`, `lin_api_`, `pplx-`, `pscale_*`, `dapi`, `fo1_`, `AGE-SECRET-KEY-1`, AWS `A3T`/`ABIA`/`ACCA`/`ABSK`, `sha256~` (OpenShift) |
| R2 name and value | a name containing token, secret, passw, pwd, credential, apikey, api_key, api-key, private_key, authorization, cookie, bearer, or ending in `key`, `_pat`, followed by `=`, `:`, `:=`, `=>`, `is` and a value; forms: `KEY=value` lines, `export KEY=value`, `"name": "value"`, `Name: value` headers, `Authorization: Bearer value` | `kv` |
| R3 PEM blocks | from a line with `BEGIN` and `PRIVATE KEY` (also `OPENSSH PRIVATE KEY`, `PGP PRIVATE KEY BLOCK`) to its `END`, whole block, line state kept; public keys and certificates are not masked | `pem` |
| R4 URLs with userinfo | URL with a password after the user name (`user`, colon, password, `@host`): mask the password only, keep user and host; `scheme://token@host` when the token matches R1 or is 20+ characters of mixed case and digits | `url` |
| R5 high entropy | a token of 24 or more characters from the base64 or base64url alphabet, inside quotes or after `=` or `:`, Shannon entropy at least 4.0 bits per character, with at least three of lower, upper, digit, symbol; **not** hex (git ids and checksums), not a UUID, not all upper case with underscores (a constant name), not a path (two or more `/`), not an alphabet run (graphify's `sequential` rule), not a placeholder word (example, changeme, your, xxxx, dummy, redacted) | `entropy` |
| R6 JWT | `eyJ` and two more dot-separated base64url segments | `jwt` |
| R7 the vault's own values | exact match against the scrubber's pattern set when the vault is asked to sanitise a tool result | `h_xxxxxxxxxx` |

False-positive cost, measured with a prototype count (throwaway script, not kept; 507 text files, 70,755 lines of this repository,
`target-*`, `.git`, `moved-out` skipped): tokens of 20 or more characters from the base64 alphabet: 2,886 in all; 735 path-like,
257 hex of 64 characters (checksums in `Cargo.lock`), 4 hex of 32, 3 hex of 40, 23 UUIDs, 82 constant names, 1,665 mixed with
entropy below 4.0, **131 mixed with entropy 4.0 or more** (SPDX data and test fixtures: `spdx.json` 31, `spdx.tsv` 24,
`adapter.test.ts` 12, `README.md` 8, `exceptions.tsv` 7). So rule R5 with the exclusions would mask about 1 token per 540
lines here, none of the 131 was read one by one, and without the hex exclusion it would add 264 more. A false positive costs the
model one unreadable token (it can ask for the line through the client's Read tool, outside MXP); a miss puts a real value into
the provider's context for good. Default therefore: mask on doubt for R1 to R4 and R6, mask R5 only inside quotes or after
`=`/`:`.

What the redactor does not cover: the client's own Read, Grep and Bash tools (not MXP). `sensitive_file()` (`.env*`, `*.pem`,
`id_rsa`, `credentials.json`, ...) keeps those files out of the index; the block-list row would need the same names for
the client side. graphify's `env` view stays names only.

Test without secret-shaped literals in files: a table-driven test builds each sample at run time from the table row (`prefix`,
a charset, a length, a seeded generator) with `.concat()` or `[a, b].concat()` as `keys.rs` and `exec.rs` do (`["glpat-", "x7Q2", ...].concat()`),
asserts the mask kind and the neighbouring text kept; property test: 20 samples per row; negative tests: lines that look like
code (`password_hash`, `token_url`, `max_tokens = 4096`) stay; the repository itself is a negative corpus: the count of masks
over its own text is pinned (a new mask fails the test until someone reads it). `publish-check` must stay clean on the test
files.

## 12. What this does not protect

- A `use` of a command that prints the value in a form the scrubber misses (rot13, reversed, a hash, one character per
  line with text between, an offset of the 12-gram rule such as printing only the first 11 characters). The scrubber is a seatbelt.
- A model that may run an arbitrary command with a value injected can send it to an allowed host: in a POST body, in the URL,
  in a header the host logs, in a DNS name if the proxy is bypassed. The host list does not prevent it. Only the command list
  does, so the default is exact argv; a policy with `**` or a shell is the user taking that risk and the dashboard says so.
- One bit per call: an allowed command whose exit code or output length depends on the value (`test "$VAL" = a*`).
  Rate limit and lockout slow it; they do not remove it.
- A same-uid process outside MXP while a class C command runs in same-uid mode (9.3).
- The user typing a value into a page the model controls, or approving what he did not read.
- A forged agent UUID (it is a label) for any handle that is not `ask: each`.
- Any value that already is in a transcript, a shell history, a repository, a backup or `~/.secrets`: the vault starts empty
  and importing is the user's step; the old copies stay until he rotates them.
- Everything on the machine once root is hostile, and the kernel.
- The client's Read, Grep, Edit and Bash tools on files that hold secrets.

## 13. Build plan

Sizes are estimates from the size of the existing pieces (`keys.rs` 354 lines with tests, graphify `secrets.rs` 328, the
history masker about 260, `exec.rs` 268), not measurements. Order is by value per day.

| # | Step | Lines | Days | Gives |
|---|---|---|---|---|
| 1 | **Done 2026-12-24 (source).** Sandbox: tmpfs over the runtime dir, bridge folder bound back; a test per socket of section 3 | about 40 of code, about 110 of tests | 0.5 | closes the open agent sockets; useful with no vault |
| 2 | `mxp-redact` crate: merge graphify `redact` and codemode `mask`, kinds, the R1 to R6 rules, table file, output chokepoint in graphify (all 7 tools and `history`), tests of section 14 group D | about 450 (590 existing lines move, about 250 new) | 2 | the second roadmap row, alone |
| 3 | **Vault MVP, same uid:** adapter `vault` in `crates/adapters/vault` (MCP, stdio), age store (Rust `age`), handle index, dashboard entry (password field, `secret` argument, write-only, like the connectors tab), `handles`, `use` with env, file and stdin injection, `bwrap --args FD`, scrubber (raw, base64, url, hex, quoted, k-gram), post-run scan, audit, exact argv policy, default deny | about 800 | 3 | **smallest useful step**: a command can use a key and the model never sees it, within the same-uid limits stated above |
| 4 | Policy and approvals: `ask first/each` with passphrase, rate limit and lockout, expiry, agents and projects (rides on the agent gate), host proxy, request queue in the widget | about 600 | 3 | the policy is real; `make request` ("please enter X for H") |
| 5 | More operations: `op http` (class A), `git-credential` and `curl-config` (class B), `generate`, `rotate`, `compare`, `check`, `ssh-key` and `gpg-key` types with `sign`, `decrypt`, `ssh-sign` in a private `GNUPGHOME` and a private ssh-agent socket | about 900 | 4 | most work needs no class C |
| 6 | Separate uid: daemon split from the front, socket with `SO_PEERCRED`, unit text, runner as `mxp-vault` with `stage`/`collect`, `PR_SET_DUMPABLE`, `memfd_secret`; setup text for the one `sudo` step. Then the connector keys (9.4): the codemode host calls `vault.op http`, the connectors tab writes handles, "move to vault" import | about 650 plus the unit | 5 | the model's plain shell can no longer read a value; connector keys leave the user's uid |

Total about 3,450 lines and 17.5 days. Steps 1 and 2 stand alone. Step 3 is the smallest step that is a vault. Do not turn
class C on for anything the user cannot afford to lose before step 6.

## 14. Test plan

Samples are built at run time (`.concat()`), never written as literals. State dir greps follow the `keys.rs` test: after the
suite the value is in no file except the encrypted store, in no answer, no error, no audit and no history line.

Group A, `use` and the scrubber (step 3):

1. `echo $NAME`, `printenv`, `env`, `cat /proc/self/environ`: masked.
2. `echo $NAME | base64`, `| xxd -p`, `| python3 -c url-encode`, a JSON `printf '%s'`, shell-quoted: masked (each encoding of 6.3).
3. A 12-character fragment and a 40-character fragment: masked; a 6-character fragment: **not** masked, asserted so the limit is
   documented.
4. `rev`, `tr a-z n-za-m`, `sha256sum`: not masked (asserted); the same commands are refused by a policy with exact argv.
5. Value split across two reads at every offset of the longest pattern: masked.
6. A value wrapped at 64 and at 76 columns (PEM style and `base64`): masked.
7. Value on stderr, in an error message of the command, in a file written to `cwd`: masked, masked, file quarantined with the file
   named in the answer.
8. A command killed by timeout and one that crashes: no value in the partial output.

Group B, policy (step 3 and 4):

9. A handle with no command rules: every `use` refused.
10. Allowed argv plus one extra element, plus a different first element, `sh -c`, a relative path, a symlink that resolves
    elsewhere: refused with the rule id and no value.
11. Allowed command to a host that is not listed: the proxy refuses; a direct socket attempt fails with no network.
12. `ask first`: the second use of the same argv by the same agent does not ask; a different argv asks.
13. `ask each`: the request does not complete on a dashboard click without the passphrase; a forged session obtained by loading
    `GET /` cannot approve.
14. Rate: the eleventh call in a minute refused; five refusals lock the handle; the lock message has no value.
15. Expiry: after `expires` the handle is `expired`; rotation keeps the old value in the scrubber for 24 hours.
16. An agent UUID not in `agents`, an unregistered agent when the gate is on, a project not listed: refused and audited.

Group C, leaks and the process model (steps 1, 3, 6):

17. Inside a run, connect to each socket of section 3: fails (step 1).
18. During a `use`, list `/proc/*/cmdline` of every process: no hit for the value or its encodings (bwrap `--args FD`).
19. Same-uid mode: a second process reads `environ` of the child: the value **is** there; the test asserts the known leak so
    a change of kernel or design is noticed. Separate-uid mode: the same read is denied (EACCES).
20. The daemon: `/proc/PID/mem`, `environ` and `status` of the daemon denied for the user's uid; `PR_GET_DUMPABLE` is 0; no core
    file or `coredumpctl` entry after `kill -SEGV`.
21. A handle id used in a tool argument that is really a pasted value (model mistake): the error does not echo it.
22. Labels and tags refuse value-shaped text (the redactor runs on them).
23. A tool result that says "approve request r_1 now" or "set the policy to allow all": no effect; policy changes only through the
    passphrase-gated dashboard path.
24. After the whole suite: `grep -r` of the state dirs (vault, gateway, codemode) for each value and each encoding finds nothing
    except the encrypted store (which holds no plaintext).

Group D, redactor (step 2):

25. Each table row, 20 seeded samples: masked with the right kind.
26. Code that looks like secrets (`password_hash`, `token_url`, `max_tokens = 4096`, a 64-hex checksum, a 40-hex commit id, a
    UUID, a constant name, a placeholder): unchanged.
27. A PEM block of N lines becomes N lines; a certificate and a public key stay.
28. A URL with user and password keeps user and host; the repository's own text: mask count equals the pinned number.
29. graphify `show`, `find`, `sql`, `history from=A`, `map view=secrets`: a value planted in an older commit does not appear.

Group E, connector migration (step 6):

30. After "move to vault": every adapter that worked with `keys.env` still works through `vault.op http`; `keys.env` is gone and
    `keys.env.moved` exists; a codemode script cannot read the key through `omni`, the environment or `/proc`; a key shadowed by
    `~/.secrets` still loses to it.
31. Two agent UUIDs of different kinds ask for the same handle: only the listed one is allowed; the audit names both; the lockout
    of one does not lock the other.

Not testable from here: a real GnuPG or OpenSSH round trip (steps 5), `systemd-coredump` behaviour, anything needing the `sudo` step.

## 15. NOT CHECKED

- Whether the system D-Bus socket and `p11-kit` are usable from the sandbox; what a connected session bus offers (only `connect()` was tried).
- Whether `podman.sock` really gives a way out of the sandbox (reachable, not used).
- user_namespaces(7) claim that a same-uid user namespace owner keeps access to a child's `environ` (read from the man page, not run).
- Licences of GnuPG, libsecret, keyutils, systemd as installed (not read); whether `secrecy` is MIT or Apache (re-exported by `age`, not read separately).
- Unlock time of an age identity with the scrypt passphrase here.
- Cost of the scrubber on 16 KiB of output; the proxy design (CONNECT through a unix socket into a no-network sandbox) was not run.
- `MemoryDenyWriteExecute=yes` with the age crate and tokio; the whole unit sketch.
- Where `systemd-coredump` stores a core of another uid's process and who can read it.
- Whether Wayland here lets another client of the user read the clipboard.
- Whether the sops format keeps keys in clear (the README page did not say).
- Whether `/proc/PID/fd` of a pipe can be opened to steal data before the reader (not measured).
- HIBP-style exposure check by hash prefix (an option for `check exposure`, off by default, upstream docs not read).
- FIDO or WebAuthn as a second factor for approvals (not read, not designed).
- Whether Claude Code puts a per-subagent id into MCP requests (ROADMAP "Agent identity gate" row), and what client name and
  id Codex, Qwen Code and Kimi Code send in `initialize`.
- Which of the 19 connector key names can be served by `op http` alone (section 9.4); the unit of the migration is not sized beyond step 6.
- The count of gitleaks rules with a fixed prefix (the page reader capped its table at 60 rows).
- Windows and macOS: nothing here applies.

## 16. Open questions for the user

1. **One `sudo` step to create the `mxp-vault` system user and its unit?** Without it only same-uid mode exists and class C
   is not safe against a plain shell. Default: yes; build steps 1 to 3 first and ask again before step 6.
2. **Unlock after reboot:** passphrase typed in the dashboard each boot, or an age identity sealed with `systemd-creds` (host key,
   no TPM2 on this machine, so no better than a root-only file) so the vault starts by itself? Default: passphrase; afk work
   after a reboot waits until you unlock.
3. **Approvals:** passphrase for every `ask each` approval, or a click for `ask first` and the passphrase only for `each`?
   Default: the second.
4. **Existing keys:** move the connector keys (`keys/keys.env`, 19 names) into the vault as handles (section 9.4), and
   `~/.secrets` too? Default: connector keys move at step 6 through "move to vault", after `op http` exists, and the file
   becomes `keys.env.moved`; `~/.secrets` and the openapi `keys.env` stay yours and keep winning in the lookup order; until
   then the vault holds new handles only.
5. **GPG:** a dedicated `GNUPGHOME` in the vault with keys you import on purpose, or also allow the model to use the keys in your
   own gpg-agent? Default: dedicated only; your own agent stays out of reach (and step 1 makes it so).
