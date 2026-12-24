# Isolation: every server in a box, on Linux first, then Windows and maybe macOS

Design only, 2026-12-24. Nothing here is built unless it says so; no code was changed to write it. Row it serves in
[ROADMAP.md](ROADMAP.md): "AI isolation inside MXP". Related: [SECRETS.md](SECRETS.md) (the vault needs the same runner).

User wish (2026-12-24, paraphrased): bring the earlier AI-isolation work (Firecracker microVM images kept in a VM folder,
btrfs snapshots and reflink copies, a ready image, sometimes a separate environment per server) into MXP now; every server
isolated by default, not only the untrusted tier; support Windows, maybe macOS, Linux first.

Reading rule: a fact carries its source (a file and line in this repo, or an upstream page I read). A fact I could not read
or run is marked NOT CHECKED with the page I tried. Nothing was run to write this: no daemon, no VM, no container; the VM
folder was listed, not opened. Line numbers are of the tree on 2026-12-24.

## 1. Decisions in short

1. One module decides isolation: a **profile** goes in, a **plan** (argv prefix, env, cleanup steps) comes out. Today three
   places build a bubblewrap argv on their own (section 2); they become one.
2. Four named profiles, a ladder: `open` (nothing, today's trusted tier), `masked` (the user's own files stay readable, the
   credential paths and other processes do not), `jail` (today's untrusted tier plus seccomp, limits), `vm` (Firecracker).
3. Default flips from `open` to `masked` for the trusted tier. It is a live-config change, so it ships report-only first
   (section 6, step 4) and the user says yes per server.
4. Backends: bubblewrap by default, `mxp-fc` for `vm`, any `wrap` argv as before (firejail, podman and so on stay possible
   without code). Not adopted: systemd-nspawn, OpenSandbox, MXC as a hard dependency (section 3).
5. MXC is the model for field names, not a dependency. It may be an optional Windows and macOS backend. Its prebuilt Windows
   binaries send Microsoft telemetry that cannot be switched off (section 3.3); a source build without it is the free path.
6. Windows: gateway, dashboard and stdio servers first, unisolated. Isolation on Windows comes second and needs a backend
   choice from the user (open question 2). macOS last.
7. A setting a backend cannot enforce is an error, never a silent downgrade (MXC does the same on macOS: it rejects a host
   filter it cannot enforce).

## 2. What exists today, and the gaps

### 2.1 Inventory

| Layer | Where | Filesystem | Network | Env | Other |
|---|---|---|---|---|---|
| Trusted tier (default tier) | `crates/mxp-core/src/child.rs:205-250` | none: runs with the user's rights | none | passed plus `MXP_REST`, `MXP_TOKEN` | status says "no isolation: runs with your rights" (`hub.rs` `isolation_text`) |
| Untrusted tier, no `wrap` | `child.rs:205-250` | `--ro-bind / /`, `--tmpfs $HOME`, `--tmpfs /tmp`, `ro` and `rw` paths bound | `--unshare-net` unless `net = true` | `--clearenv`, then PATH, HOME, LANG and the server's `env` | `--unshare-pid --unshare-ipc --unshare-uts --die-with-parent`; no `--new-session`, no seccomp, no limits |
| `wrap` (server or tier) | `child.rs`, `config.rs:52-68` | whatever the launcher does | same | argv prefix, then command, then args | the one hook for anything else |
| codemode run | `crates/adapters/MAIN/codemode/src/exec.rs:102-154` | `--ro-bind / /`, cwd rw, tmpfs over runtime dirs, 14 home paths masked (line 40) plus `MXP_MASK`, keys dir masked, `rules.json` read-only | off unless `net`; TS adds `--allow-net=hosts` in Deno | `--clearenv`, PATH, HOME, LANG, TERM, ARGS | `--new-session`, bridge socket `MX_SOCK`, output cap 16 KiB, timeout; no seccomp, no cgroup or rlimit |
| gitforge `change action=run` | `crates/adapters/gitlab/src/sandbox.rs` | `--ro-bind / /`, tmpfs `$HOME` and `/root`, repo top rw, `.git` read-only | `--unshare-all`, `--share-net` on request | `--clearenv`, PATH, HOME, LANG, TERM | needs `confirm=true`; timeout 1..600 s; output cap 4 MiB; never runs without bwrap |
| `tools/mxp-fc` + `tools/mxp-guest` | 106 + 30 lines of Python | reflink copy of the image per run, original untouched | no network device | argv only; env and cwd are not passed into the VM | stdio over vsock; VM killed on stdin close or SIGTERM |

Measured start times that exist in the repo (README.md:353-361): gateway cold start about 7 ms, warm call about 20 ms; an
untrusted server in a Firecracker microVM (old Ubuntu test image, fake server) boots on the first call in about 2.8 s, later
calls about 1 ms. A bubblewrap start time is not measured anywhere in the repo: NOT MEASURED, step 1 of section 6 adds the
number. Firecracker's own specification claims at most 125 ms from the start call to the guest init, with a minimal kernel
and rootfs, serial console off, on bare-metal cloud instances, and about 5 MiB memory overhead for 1 vCPU and 128 MiB
(SPECIFICATION.md in firecracker-microvm/firecracker, read through the git forge). That is a vendor figure, not our run; the
gap to 2.8 s has not been split into kernel boot, image copy and guest start.

### 2.2 Gaps

1. **The trusted tier has no isolation.** Every default server reads `$HOME`, the key files and the whole disk.
2. **Three argv builders, three profiles.** `child.rs`, `exec.rs` and `sandbox.rs` differ: only two use `--new-session`, only
   one masks credential paths, only one binds `.git` read-only. A fix lands in one place and not the others.
3. **The untrusted profile leaves the whole disk readable.** `--ro-bind / /` hides only `$HOME`; `/etc`, `/var`, `/mnt` and
   other users' data stay visible. No seccomp filter, no `--new-session`, no cpu, memory or process limits anywhere.
4. **`mxp-fc` is not part of the defaults.** It is a launcher the user wires by hand with a `wrap` line. Env, cwd and
   secrets never reach the guest, so a server that needs config cannot run in it. The AlmaLinux image has no `mxp-guest`
   yet (README.md:369).
5. **Images and snapshots are manual.** The reflink copy exists inside `mxp-fc` only; there is no copy-on-write step for a
   work dir, no persistent named environment, no sweep policy except `shutil.rmtree` over dead run dirs inside `mxp-fc`.
6. **No platform code at all.** The repository has zero `cfg(unix)`, `cfg(windows)` or `cfg(target_os)` (searched in all
   `*.rs` under `crates`, 0 hits), so a Windows build has never been tried (section 5).
7. **The bubblewrap README warns about itself.** "bubblewrap is not a complete, ready-made sandbox with a specific security
   policy": the protection is only what the arguments say. It also says bubblewrap may increase denial-of-service ability.
   Same-uid limits for secrets are in SECRETS.md section 4 (only a different uid helps).
8. **A trusted server cannot be isolated blindly.** The `external` adapter scans `/proc` of the host (19 `libc`/`std::os::unix`
   hits, 19 `/proc`, `/dev`, `/sys` hits), so a private pid namespace breaks it. Trusted servers also reach the gateway
   over `MXP_REST` on host loopback, which a private network namespace would cut.

## 3. One isolation interface

### 3.1 Profile in, plan out

A profile is data (TOML in `servers.toml`, or built in). Field names follow MXC where MXC has the same idea (section 3.3), so
a profile can be exported to an MXC config later.

| Field | Values | Notes |
|---|---|---|
| `fs.ro`, `fs.rw`, `fs.deny` | path lists | `deny` hides a path (tmpfs over it); order: deny wins, then rw, then ro |
| `fs.root` | `ro` (today), `minimal` (only listed paths plus `/usr`, `/lib*`, `/bin` read-only) | `minimal` closes gap 3; costs compatibility, so it is opt-in per server |
| `fs.home` | `hidden` (tmpfs, today's untrusted), `masked` (visible, `deny` list applied), `open` | `masked` uses the codemode MASK list (14 paths) as the base |
| `net` | `off`, `on`, `{ allow = ["host", ...] }` | bubblewrap can only do on or off; a host list is enforced by Deno for TS code, by a loopback proxy later, else rejected |
| `env.pass`, `env.set` | names, pairs | `--clearenv` always; `pass` carries `MXP_REST`, `MXP_TOKEN` for trusted servers |
| `secrets` | handle ids | resolved by the vault (SECRETS.md 6.2) and given by `--args FD`, never in argv |
| `limits` | `cpu` (percent), `mem_mb`, `pids`, `time_s`, `out_bytes` | bubblewrap has no such flags; mechanism is step 5 of section 6 (NOT CHECKED which one) |
| `proc.pid` | `own`, `host` | `host` only for system tools such as `external` |
| `proc.seccomp` | `none`, `default`, a file | filter delivered with `--seccomp FD`; contents are step 3 |
| `snapshot` | `none`, `cow-per-run`, `persistent` | section 3.4 |
| `backend` | `auto`, `bwrap`, `firecracker`, `process`, `mxc`, `none` | `auto` picks per platform (Linux: bwrap; `vm` profile: firecracker) |

The plan is a plain value: `argv` (prefix), `env`, `fds` to pass, `prepare` and `cleanup` steps (snapshot create and drop),
`stdio` mode. Building it runs nothing, so it can be compared with a golden string in a unit test. `hub.rs` prints the same
plan in `status` ("jail: home hidden, network off, 2 ro, 1 rw, seccomp default"), so what is shown is what runs.

Config selection, most specific first: `wrap` on the server (kept, overrides everything) > `isolation = "NAME"` or an inline
`[servers.isolation]` table on the server > `[isolation.trusted]` / `[isolation.untrusted]` tier default (today these only
hold a `wrap`; they gain `profile = "masked"`) > built-in default of the server class (table 3.5). `tier` stays as it is, so
existing `servers.toml` files keep working. `isolation = "open"` is the explicit opt-out and shows as a warning in `status`
and `doctor`.

### 3.2 Backends compared

| Backend | Enforces | Root or image | Start | Platforms | Licence, price | Fit |
|---|---|---|---|---|---|---|
| bubblewrap | mount, pid, ipc, uts, net, user namespaces, `no_new_privs`, optional seccomp; policy is only the argv | no root (user namespaces; the setuid mode "has been removed"); no image | NOT MEASURED here | Linux | LGPL-2.0+ is from memory, NOT CHECKED (licence line cut in the README read); free | default for `masked` and `jail` |
| Firecracker via `mxp-fc` | separate kernel, memory, no network device | needs KVM, a kernel and a rootfs image; the host needs btrfs for the reflink copy | 2.8 s first call (measured, old test image); vendor spec 125 ms | Linux with KVM only; no Windows or macOS | Apache-2.0, free | `vm` profile |
| systemd-nspawn | namespaces, dropped capabilities, seccomp allow list, `--private-network`, `--read-only`, `--ephemeral` (temporary snapshot, cheap on btrfs) | "The full functionality is currently only available when invoked with privileges"; unprivileged only with disk images and only private or veth networking | NOT CHECKED | Linux | part of systemd, licence NOT CHECKED | no: needs root or images, and the page warns the sandbox "can easily be circumvented" without user namespaces |
| podman rootless | container namespaces plus image layers | image required; needs a writable home not mounted noexec or nodev; storage drivers overlay or VFS | NOT CHECKED | Linux (Windows and macOS through a VM, NOT CHECKED) | Podman licence NOT CHECKED; Podman Desktop is Apache-2.0 (its README); free | optional through `wrap`; not built in |
| Docker Desktop | containers in a VM | image required | NOT CHECKED | Windows, macOS | free for personal use, education, non-commercial open source, and companies under 250 employees and 10 million USD revenue; paid plans above that, prices not on the page read (docs.docker.com/subscription/desktop-license) | avoid as a requirement; free alternative Podman Desktop |
| firejail | namespaces, seccomp-bpf, capabilities, cgroup integration, profiles in `/etc/firejail/` | an SUID program (README: "an SUID sandbox program") | NOT CHECKED | Linux only | GPL-2.0, free | keep out of the tree: GPL and setuid. Works today as `wrap = ["firejail", ...]` with no code from us |
| OpenSandbox (alibaba) | per-sandbox egress policy, credential injection into outbound TLS, pause and wake, Docker or Kubernetes or Firecracker runtimes | needs a FastAPI server and Docker | NOT CHECKED | Windows and macOS not stated in the README | Apache-2.0, free | no: a daemon plus Docker for a per-server wrapper; borrow ideas (egress policy, credential injection = SECRETS.md class A) |
| MXC (Microsoft) | per backend, section 3.3 | none for the SDK; Linux backend needs bubblewrap and user namespaces | NOT CHECKED | Windows 11, Linux, macOS | MIT, free; Windows telemetry, section 3.3 | model for the profile; optional backend on Windows and macOS |

Choice for Linux: bubblewrap for the default tiers (no root, no image, nothing to start), Firecracker for the `vm` profile.
Containers (podman, nspawn) add an image to manage and, for nspawn, root, without adding a boundary bubblewrap lacks; the
exception is Windows and macOS, where a container runtime is the only way to run Linux code (section 4).

### 3.3 MXC: compare, then adopt, wrap or borrow

Source: github.com/microsoft/mxc, read through `forge.grab`: README.md, LICENSE.md, `schemas/stable/mxc-config.schema.1.0.0.json`,
`docs/telemetry.md`, `docs/backends/` (bubblewrap, seatbelt, process-container pages), crates.io record of `mxc-sdk`.

What it is: a sandboxed code execution system for Windows, Linux and macOS. It ships as an SDK built into the app
(Rust `mxc-sdk`, .NET `Microsoft.Mxc.Sdk`, Node `@microsoft/mxc-sdk`) or as a command (`wxc-exec.exe` on Windows,
`mxc-exec-mac` on macOS) that takes a JSON config. Licence MIT, "Copyright (c) Microsoft Corporation". Price: free.
Rust crate `mxc-sdk` 1.3.0: MIT, created 2026-10-06, 7,799,343 bytes (about 7.8 MB) as a crate, 105,941 downloads; it builds
"the MXC SDK, engine, and selected backends into the consuming application". Building MXC needs Rust 1.93 and Node 24 or
newer. Whether a given backend is generally available or preview is not stated in the README; the Windows Sandbox, microVM
and hyperlight backends are marked experimental, and schema versions before 1.0.0 carry "alpha" labels.

Backends by platform (README): Windows 11 x64 and ARM64 default `processcontainer` (also `windows_sandbox`, `wslc`, `microvm`,
`hyperlight`, `isolation_session`); Linux x64 and ARM64 default `bubblewrap` (also `lxc`, `hyperlight`); macOS `seatbelt`.
The process-container page lists Windows 11 builds 24H2 (26100.9278), 25H2, 26H2 and 26H1 only. The mechanism behind
`processcontainer` (AppContainer, job object) is not named on the pages read: NOT CHECKED. Admin requirement: NOT CHECKED.

Policy schema 1.0.0 against our profile:

| Our field | MXC field | Comparison |
|---|---|---|
| `fs.ro`, `fs.rw`, `fs.deny` | `filesystem.readonlyPaths`, `readwritePaths`, `deniedPaths` | same idea; MXC says deniedPaths take precedence, we use the same order |
| `net` on, off, host list | `network.egress.default` and `allow`/`deny` rules with `to.cidr`, `except`, `ports`, `protocol`; `network.ingress.default`, `hostLoopback` | MXC is finer (CIDR, ports, protocol), ours is by host name; adopt MXC's shape for rules, keep a host-name sugar |
| `env.pass`, `env.set` | `process.env` ("KEY=VALUE" list, omitted = backend default, empty list preserved), `inheritDefaultEnv` | adopt the "omitted differs from empty" rule |
| `limits.time_s` | `process.timeout` (ms) | same |
| `limits.cpu`, `mem_mb`, `pids` | none generic; only `wslc.cpuCount`, `wslc.memoryMb` | ours is wider |
| `secrets` | none | ours only |
| `snapshot` | `lifecycle.destroyOnExit`, `preservePolicy` | partly: MXC keeps or drops a whole sandbox, no copy-on-write step |
| stdio | not in the JSON; an SDK option (`run` captures, `spawn` gives live pipes, `spawn_with_pty`) | ours: always pipes, MCP on stdin and stdout |
| `proc.seccomp` | bubblewrap backend builds its own filter (`--seccomp FD`); the page notes limits on `io_uring`, `unshare` and `clone3` flags | borrow the list when writing ours (step 3) |
| ui, clipboard | `ui.clipboard`, `disable`, `injection` | not needed |

Telemetry (a cost): "MXC collects Required diagnostic data on supported Windows builds". Four events: `MXC.ExecutionStart`,
`MXC.ExecutionEnd`, `MXC.Error`, `MXC.ProcessExited`, with random invocation and lifecycle ids. "Required collection does not
require user consent or per-request opt-in. It is not controlled by an MXC setting or registry key"; omitting `telemetry` or
setting `telemetry.enabled=false` does not switch the events off for contracts 0.9.0-alpha, 1.0.0 and 1.1.0-alpha. Release
builds from source on Windows bundle a signed telemetry component and route events; a build with `MXC_TELEMETRY_COMPONENT_PATH`
set to an empty value does not route. Debug builds do not route. "MXC telemetry remains unavailable on macOS and Linux." The
page says products that embed MXC should disclose it. Free alternative: our own profile and our own backend (step W3, option
a, in section 6), or MXC built from source with the empty path.

Can MXP embed the Rust SDK? Yes in principle: MIT is compatible with our MIT licence, it runs in-process, it has streaming
stdio. Against it: 7.8 MB of crate source and backends compiled into the gateway (the binary growth is NOT MEASURED), the
Windows telemetry path would live in our gateway binary, the crate is two and a half months old, and on Linux the same work
is about 50 lines of bubblewrap argv (`child.rs:205-250`) that we already have in three copies.

Verdict:

- **Borrow** the schema now: field names and semantics in the table above; this costs nothing and keeps an export to MXC open.
- **Wrap**, not link, as the optional backend `mxc` on Windows 11 and macOS: our gateway writes the JSON config and runs
  `wxc-exec` or `mxc-exec-mac` as the `wrap` prefix; no SDK in our binary. Telemetry on Windows applies when the binary is a
  prebuilt release; the doctor check prints it, and the setup text offers the source build with an empty
  `MXC_TELEMETRY_COMPONENT_PATH`. Where to get a prebuilt `wxc-exec` (release assets): NOT CHECKED.
- **Not adopt** on Linux: bubblewrap argv from our module plus a seccomp filter built from MXC's documented list.

### 3.4 Snapshot step (btrfs, reflink)

Runs before the backend and after it (`prepare`, `cleanup`):

- `none`: nothing; rw paths are used in place.
- `cow-per-run`: each run gets a reflink copy (`cp --reflink=always`, as `mxp-fc` does for the image) of the declared rw
  directory or of the image, bound or booted in place of the original, dropped at the end. The original never changes; what
  the run produced is exported only through an explicit `export` path list.
- `persistent`: a named copy kept under the state dir and reused by the next run of the same server ("a separate environment
  per server"). Named, listed in `status`, removed only by an explicit command.

Without a reflink filesystem the step fails with a clear error instead of a slow full copy; a plain copy is a separate,
explicit value (`copy`). Firecracker also has VM snapshots (full and diff, restore only on the same CPU micro-architecture,
cloned snapshots must have their network and entropy state reset; the diff-snapshot part is "developer preview"): they could
cut the start from seconds to a restore, but they are a later optimization, not part of the first build. On Windows, ReFS
has block cloning (same ReFS volume, cluster aligned; native in copy operations from Windows 11 24H2); whether NTFS has any
equivalent is NOT CHECKED.

### 3.5 Defaults per server class

| Class | Profile | Filesystem | Network | Limits | Snapshot | Backend |
|---|---|---|---|---|---|---|
| stdio MCP server, trusted (graphify, mem0, bstruct, llmwiki, gitlab, dcc) | `masked` | home visible except the deny list; rw only for its state dir and declared `rw`; `.ssh` and the 13 other masked paths hidden | on, gateway loopback kept (`MXP_REST`, `MXP_TOKEN` passed) | pids, memory (values from step 5) | none | bwrap |
| stdio MCP server, untrusted or third party | `jail` | read-only root, empty home, declared `ro` and `rw` only | off unless `net = true` | pids, memory, time | `cow-per-run` for its rw dir if it has one | bwrap; `vm` when marked `vm` |
| codemode run (bash or TypeScript) | `jail` | cwd rw, runtime dirs hidden, MASK list, bridge socket | off unless `net`; TS keeps `--allow-net=hosts` | time, output 16 KiB (today), memory, pids | none | bwrap; `vm` later for `lang=bash` with untrusted input |
| gitforge `change run` | `jail` | repo top rw, `.git` read-only, home hidden | off, `--share-net` on request | time 1..600 s, output 4 MiB (today) | `cow-per-run` of the repo top is optional | bwrap, `confirm=true` stays |
| mediactx tools (ffmpeg, Blender, OpenSCAD, ImageMagick) | `masked` first, `jail` after measuring | input paths ro, one output dir rw | on for the Blender-through-uv bootstrap, off after | memory (Blender), time | none | bwrap |
| vault runner (SECRETS.md 9.2) | `jail` plus own uid | exactly the files of the step | off or the one host of the step | time, pids | none | bwrap under the `mxp-vault` uid; bubblewrap alone cannot change uid |
| `external` (system tools) | `open`, with a stated reason | host `/proc`, `/sys`, logs | on | none | none | none; shown as a warning in `status` |

Today's codemode, gitforge and untrusted servers already sit in the `jail` row; what changes for them is one shared argv
builder, `--new-session` everywhere, seccomp and limits.

## 4. Windows and macOS

Only facts from pages I read are stated. Platform checks of this repo are in section 5.

### 4.1 Windows candidates

| Candidate | What it enforces | Edition, licence, price | Start | Stdio for MCP | Source |
|---|---|---|---|---|---|
| Job objects | limits: working set, priority, CPU rate, memory (extended limits), end-of-job time; `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` kills all processes when the last handle closes; children inherit the job; nested jobs from Windows 8; no filesystem or network isolation | part of Windows, free | no VM, so none to boot | normal process pipes | learn.microsoft.com win32/procthread/job-objects |
| Restricted token | deny-only SIDs, removed privileges, restricting SIDs (two access checks; access needs both); WRITE_RESTRICTED; Windows XP and later; Microsoft warns to run the restricted app on another desktop | part of Windows, free | none | `CreateProcessAsUser` with the token; pipes NOT CHECKED | learn.microsoft.com CreateRestrictedToken |
| AppContainer | credential, device, file and registry, network, process, window isolation; capability based; Internet, intranet and server access are granted separately | part of Windows, free; Windows versions NOT CHECKED (the page does not name them) | none | NOT CHECKED (page has no handle or pipe section); loopback exemption NOT CHECKED | learn.microsoft.com secauthz/appcontainer-isolation |
| Windows Sandbox | disposable lightweight VM, hypervisor based, fresh at each launch; `.wsb` file sets folders (read-only flag), network, memory (minimum raised to 2048 MB), `ProtectedClient` | Pro, Enterprise, Pro Education/SE, Education; "currently not supported on Windows Home"; part of the licence, so a Home user pays for the upgrade; free alternative: WSL2 | "takes a few seconds to launch" (no ms figure); no multiple instances at once | no: `wsb exec` has "no support for process I/O" and needs an active user session | learn.microsoft.com windows-sandbox overview, .wsb file, wsb CLI |
| WSL2 | real Linux kernel in a lightweight utility VM; distros are isolated containers inside it with their own pid, mount, user and cgroup namespaces but shared kernel, memory and network; `.wslconfig` sets memory (default 50 percent of RAM), processors, networking mode (default NAT); `wsl.conf` can turn off Windows interop and the C: automount | Windows 10 build 19041 or later, Windows 11; `wsl --install`; no cost on the page; Home edition not stated on the page read: NOT CHECKED | "All future launches should take less than a second" (install page) | `wsl.exe command` piping NOT CHECKED | learn.microsoft.com wsl about, install, wsl-config |
| `wslc` WSL containers | Linux containers on WSL (WSL 2.9.3 or newer); per-user settings: CPU count, memory (default 50 percent), storage, loopback address, idle timeout 30 s; an API (`Microsoft.WSL.Containers`, C# and C++/WinRT) with stdin and stdout, file mounts, port mappings, GPU; the C++ projection is in preview | free; edition and preview status of the feature NOT CHECKED | NOT CHECKED | yes through the API (`Process` object: stdout and stderr events, stdin write) | learn.microsoft.com wsl-container, wsl-container-settings |
| Hyper-V VM | full VM | Windows 10 or 11 Pro or Enterprise; "can't be installed on Windows 10 Home or Windows 11 Home"; needs 4 GB, SLAT; other hypervisors may not work while it is on | NOT CHECKED | NOT CHECKED | learn.microsoft.com install-hyper-v |
| Docker Desktop, Podman Desktop | Linux containers in a VM | Docker Desktop terms in section 3.2; Podman Desktop Apache-2.0, free | NOT CHECKED | NOT CHECKED | docs.docker.com, podman-desktop README |
| MXC `processcontainer` | filesystem allow and deny lists through ACL entries, AppContainer-style baseline (details NOT CHECKED); Windows 11 24H2 and newer builds only | MIT, free; telemetry section 3.3 | NOT CHECKED | pipes by default through the SDK | microsoft/mxc docs |

Reading: for the first Windows isolation there are three roads and none is free of cost.
(a) Our own backend: job object for limits and kill-on-close plus AppContainer or a restricted token for the boundary, written
against `windows-sys`; no telemetry, no edition limit, but the largest build and the least documented parts (NOT CHECKED
above). (b) MXC wrapped: least work, Windows 11 24H2 and newer only, telemetry unless built from source. (c) Linux jail inside
WSL2: reuses our bubblewrap profile unchanged, works on every edition if WSL2 does; costs a WSL install, and the stdio
piping, user-namespace support in the WSL kernel and the file access to Windows paths through `/mnt/c` are all NOT CHECKED.
Windows Sandbox is out for per-server isolation: no stdio, one instance, no Home.

### 4.2 macOS candidates

| Candidate | What it enforces | Licence, price | Start | Stdio | Source |
|---|---|---|---|---|---|
| Seatbelt (`sandbox_init`) through MXC's `seatbelt` backend | kernel-enforced filesystem read-only, read-write and denied paths; cleared env; no root and no daemon; network cannot be filtered by host, IP or port (MXC rejects such a setting); `hostLoopback` widens egress; SIP overrides; macOS 15 or newer for MXC | MIT, free; no telemetry on macOS | in-process between fork and exec, so none | pipes | MXC `docs/backends` seatbelt page. "deprecated in headers (since 10.8) but still ships and used by Apple's own apps and Chromium" is from that page; the `sandbox-exec` man page itself is NOT CHECKED |
| `apple/containerization` | each Linux container in its own lightweight VM; Swift package; Apple silicon, macOS 26 and Xcode 26, older macOS not supported; "sub-second start times" claimed, not measured; `vminitd` over vsock | Apache-2.0, free | claim only | gRPC API (not read) | github.com/apple/containerization README |
| Virtualization.framework | VMs on macOS | NOT CHECKED: Apple's documentation pages returned only titles (developer.apple.com/documentation/virtualization); entitlement, Intel guest support and price are unread | NOT CHECKED | NOT CHECKED | none |
| Docker Desktop, Podman Desktop on macOS | containers in a VM | section 3.2 | NOT CHECKED | NOT CHECKED | none |

macOS has no usable mount namespace, so the filesystem model is Seatbelt's allow and deny paths, and host-based network
filters are not possible there; the profile validator rejects `net = { allow = [...] }` for that backend. The first macOS
step is a compile check, not isolation (section 6).

### 4.3 Replacing the unix socket bridge

Today (`crates/adapters/MAIN/codemode/src/bridge.rs`): a `tokio::net::UnixListener` on `dir/s`, the base dir `0700`, at most
200 calls per run, calls forwarded to gateway REST with `x-mxp-token`. Inside the sandbox bash uses `socat - UNIX-CONNECT:$MX_SOCK`
plus `jq`, TypeScript uses `Deno.connect({transport:"unix"})` (exec.rs lines 73 and 84). `tokio::net::UnixListener` is "Available
on Unix", so `bridge.rs` and the prelude do not compile on Windows as written.

| Option | Facts read | Verdict |
|---|---|---|
| Named pipe (`tokio::net::windows::named_pipe`, "Windows and crate feature `net` only") | the default security descriptor grants read to Everyone and the anonymous account; set a DACL at `CreateNamedPipe`; "use the logon SID on the DACL" to keep other sessions and remote users out | possible, needs an explicit DACL |
| `interprocess` `local_socket` (0BSD OR Apache-2.0) | one API: named pipes on Windows, unix sockets elsewhere; a `tokio` submodule; filesystem-path or namespaced names | best fit for the server side; one code path for both systems |
| AF_UNIX on Windows | arrived in Insider build 17063; stream sockets only; path sockets; no datagrams, no file descriptor passing, no credential passing; the socket file must be deleted before rebinding; WSL does not interoperate with it (2018 blog post; later changes NOT CHECKED) | usable for the Windows to Windows case, but no peer credentials, so the token stays the only check |
| Loopback TCP with a per-run token | not read on Windows; blocked inside AppContainer unless exempted (NOT CHECKED) and unreachable from a private network namespace on Linux | fallback only |

Plan: put the transport behind one small trait in the bridge, `interprocess` local sockets on both systems, and replace
`socat` plus `jq` with one small Rust binary `mx` that both languages call (it removes the `socat` dependency on Linux too;
the TypeScript prelude would then call it or speak the socket itself: Deno's support for named pipes is NOT CHECKED). The
bash language in codemode needs a bash on the machine; on Windows that is not given, so `lang=ts` works first and `lang=bash`
waits for a decision (which bash: NOT CHECKED).

## 5. Porting audit

Method: ripgrep line hits per crate over `*.rs`, test and corpus files excluded; a hit is a line, so the counts are a proxy for
work, not a count of compile errors. The first count was wrong (it counted graphify's test corpus and matched `nix::` inside
`unix::`) and was redone. No Windows compile has been run. Zero platform `cfg` attributes exist in the tree (section 2.2).

Columns: sock = unix sockets; os = `std::os::unix` and `libc::`; proc = `/proc`, `/dev`, `/run/user`, `/sys`; xdg = `XDG_*` and
`$HOME` assumptions; perm = permission bits (`0o600`, `PermissionsExt`); bw = `bwrap`; socat; sh = `sh -c` and `bash`;
sig = signals, `pre_exec`, `setsid`, `prctl`; pid = pid files; abs = absolute paths like `/usr`, `/tmp`.

| Crate | sock | os | proc | xdg | perm | bw | socat | sh | sig | pid | abs | Hard sum | Soft sum |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| mxp-core (16 files) | 0 | 8 | 11 | 3 | 14 | 7 | 0 | 12 | 1 | 1 | 4 | 28 | 33 |
| codemode (12) | 7 | 6 | 5 | 17 | 24 | 14 | 1 | 79 | 0 | 0 | 10 | 33 | 130 |
| external (16) | 0 | 19 | 19 | 26 | 23 | 0 | 0 | 0 | 1 | 0 | 9 | 39 | 58 |
| gitlab (30) | 0 | 12 | 1 | 8 | 23 | 15 | 0 | 6 | 0 | 0 | 6 | 28 | 43 |
| graphify (79) | 0 | 1 | 1 | 9 | 1 | 0 | 0 | 30 | 0 | 0 | 3 | 2 | 43 |
| dcc (6) | 0 | 2 | 2 | 3 | 3 | 0 | 0 | 0 | 0 | 0 | 0 | 4 | 6 |
| bstruct (3) | 0 | 1 | 0 | 1 | 2 | 0 | 0 | 1 | 0 | 0 | 0 | 1 | 4 |
| mem0 (2) | 0 | 0 | 1 | 2 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 1 | 2 |
| llmwiki (1) | 0 | 0 | 0 | 2 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 2 |
| Total | 7 | 49 | 40 | 71 | 90 | 36 | 1 | 128 | 2 | 1 | 32 | 136 | 321 |

Hard sum = sock + os + proc + bw + socat + sig + pid (cannot compile or cannot work without a Windows replacement). Soft sum =
xdg + perm + sh + abs (compiles, may be wrong: permission bits do nothing, paths differ, a shell is assumed). The graphify
shell hits are mostly fixtures and tests; the codemode shell hits are the `bash` language and its snippets.

Where the hard hits are (files):

- mxp-core: `rules.rs`, `audit.rs`, `agents.rs` (2 each), `rest.rs:509`, `daemon.rs:100` use `std::os::unix` (`CommandExt`);
  `daemon.rs:56` checks a pid through `/proc`, `daemon.rs:130-131` reads `/proc/self/stat` and `/proc/{ppid}/comm` to name the
  client; `child.rs` and `config.rs` hold the bubblewrap argv (7 hits); `keys.rs` (11 permission-bit hits), `rules.rs`
  (6), `agents.rs` (5), `audit.rs` (4), `rest.rs` (2) rely on `0600` and `0700`. The only platform-aware dependency is `dirs`
  (`config.rs`, 2 uses). The `mxp` wrapper script (`bash`, `setsid`, `flock`, `/proc/$p/exe`, `xdg-open`) is Linux only.
- codemode: `bridge.rs` and `exec.rs` (sockets), `omni.rs` and `history.rs` (`std::os::unix`), `exec.rs` `own_uid` reads
  `/proc/self/status`, the whole `sandbox()` is bubblewrap.
- external: a Linux system-inspection tool by nature (`sys/scan.rs`, `sys/audit.rs`, `sys/mem.rs`, `sys/logs.rs`, a `libc`
  dependency); it is out of the Windows slice.
- gitlab: `net.rs`, `gate.rs`, `backup.rs`, `text.rs`, `sandbox.rs` use `PermissionsExt` and `std::os::unix`; `sandbox.rs`
  is bubblewrap.
- graphify, dcc, bstruct, mem0, llmwiki: close to portable; bstruct, graphify and dcc have one or two `std::os::unix` lines.
- Python and shell outside Rust: `crates/adapters/mediactx` is Python; `hooks/*.sh`, `crates/adapters/MAIN/mem0/hooks/*.sh`
  and the snippets are bash; `tools/mxp-fc` calls `libc.so.6` through ctypes and is Linux plus KVM only by design.

Smallest Windows slice (W1): `mxp-core` (gateway, REST, dashboard as the README describes it, rules, audit, key store) plus
the near-portable servers `graphify`, `mem0`, `bstruct`, `llmwiki`, `dcc`, all started with `isolation = "open"` and a
`status` line that says so. Left out in W1: `external` (Linux tool), `gitlab` `change run` (needs bubblewrap; read actions
could work), `codemode` (needs a backend and a bridge), `mediactx` and bash hooks. Needed in W1: a `plat` module for state and
config dirs, key-file protection (a per-user directory with an explicit ACL; how default ACLs inherit under the user profile
is NOT CHECKED), pid-alive and parent-name checks, detached start (`std::os::windows::process::CommandExt` creation flags,
NOT CHECKED), `cfg` gates on the bubblewrap code and the unix socket code.

Crate options:

| Need | Option | Licence | Note |
|---|---|---|---|
| config, state, data dirs | `dirs` 7.0.0 (already used) | MIT OR Apache-2.0 | Windows supported; `state_dir()` returns a value on Linux only, so `config.rs` keeps its `data_local_dir` fallback; the per-platform paths of `config_dir` and `data_local_dir` are NOT CHECKED |
| same | `directories` 6.0.0 | MIT OR Apache-2.0 | same family, project-named dirs; no reason to switch |
| local socket both systems | `interprocess` 2.4.11 | 0BSD OR Apache-2.0 | section 4.3 |
| named pipe only | `tokio::net::windows::named_pipe` | MIT (tokio) | no new dependency |
| Win32 calls (job object, token, ACL, process) | `windows-sys` 0.101.0 | MIT OR Apache-2.0 | raw bindings from microsoft/windows-rs; the `windows` crate size and compile time NOT CHECKED |
| pid-alive, parent name | `windows-sys` ToolHelp or `OpenProcess`; a process-info crate NOT CHECKED | | docs of those calls NOT CHECKED |

Build and CI plan:

- Targets: `x86_64-pc-windows-gnu` is Tier 1 with host tools in the Rust platform-support page (also `x86_64-pc-windows-msvc`
  and `aarch64-pc-windows-msvc` Tier 1; `aarch64-apple-darwin` Tier 1; `x86_64-apple-darwin` Tier 2 with host tools). The
  windows-gnu page says Rust ships a precompiled std for it, "one can easily compile and cross-compile for those targets from
  other hosts if C proper toolchain is installed", and that it is free of MSVC licensing implications; it also says these
  targets "do not have any maintainers" and may be demoted. mingw-w64 package names and the linker setting are not on that
  page (the usual Debian and Arch names are from memory, NOT CHECKED). A cross-compile of this workspace was never run.
- First check from Linux: `cargo check --target x86_64-pc-windows-gnu` per crate, to turn the hit counts above into real
  errors. It needs a mingw-w64 install on this machine, so it waits for the user's yes (section 6).
- CI: the repo has no workflow file today (no `.github/workflows`, no `.gitlab-ci.yml`). GitHub's billing page says standard
  GitHub-hosted runners are free in public repositories; the private-repository rates read there are per minute: Linux 2-core
  0.006 USD, Windows 2-core 0.010 USD, macOS 0.062 USD. The runner labels and specs are NOT CHECKED (the page tried listed
  none), and the page calls nested virtualization on hosted runners "not officially supported", so Firecracker tests cannot
  run in CI; bubblewrap tests need unprivileged user namespaces on the runner (NOT CHECKED).

## 6. Build plan

Sizes: S under 100 lines, M 100 to 400, L over 400, counting code and tests. Every step is red then green: the test is written
first and seen failing. Steps that start a VM or container, change the live `servers.toml` or install a package, or send
something outward, stop at "needs yes".

| # | Step | Size | Test (red, then green) | Needs yes |
|---|---|---|---|---|
| 1 | Module `isolation` in mxp-core: `Profile`, `Plan`, a pure `plan()` that reproduces today's untrusted argv byte for byte; bench the real start of `bwrap true` (the missing number) | M | red: a golden-string test of the current argv built from a `ServerCfg` fails because the module is absent; green: the same string, plus one test per profile field | no |
| 2 | Move `exec.rs` (codemode) and `sandbox.rs` (gitlab) onto the module; copies of the two old files go to `target-dev` first | M | their existing tests stay (codemode 53, gitlab bubblewrap tests skip when bwrap is missing) and stay green; red: golden strings of their current argv | no |
| 3 | Seccomp filter and `--new-session` in `jail`; filter list from MXC's bubblewrap doc; crate or hand-written BPF choice NOT CHECKED | M | red: a probe command inside the box calls a blocked call and succeeds; green: it fails with EPERM, normal tools still run | no |
| 4 | Profiles `open`, `masked`, `jail`, `vm`, config keys, resolution order, `status` text, and `mxp doctor --isolation`, a report that prints for each server the profile it would get; default stays `open` | M | red: config parse and resolution cases (wrap beats isolation beats tier beats class); green: `status` text equals the plan | the flip of the live default, per server, after the report |
| 5 | Limits: pids, memory, cpu, time; mechanism NOT CHECKED (rlimits in `pre_exec`, a cgroup scope, or `prlimit`; man pages unread) | S to M | red: a fork bomb and a memory hog inside the box are stopped; green: caps hold, the host stays responsive | no |
| 6 | Snapshot step: `cow-per-run` and `persistent` for rw dirs, clear error without reflink | M | red: a run writes into the copy and the original is byte-identical afterwards; green; second test: no reflink filesystem gives the error | no (needs a btrfs path; a temp dir on this machine's btrfs) |
| 7 | `vm` profile: plan produces the `mxp-fc` argv; extend `mxp-guest` and `mxp-fc` to carry env and cwd into the guest; sweep policy for dead run dirs | M | red: a fake guest that echoes env and cwd; green; the real boot test is separate | yes: boots a VM, and the Alma image needs `mxp-guest` added (the VM folder is touched) |
| 8 | Bridge transport trait with `interprocess`, `mx` as a Rust binary, no `socat`; Linux behaviour unchanged | M | red: bridge tests run over a named transport on both kinds; green on Linux | no |
| W0 | `cargo check --target x86_64-pc-windows-gnu` per crate to get the real error list | S | the list is the result; red is the list, green is zero errors per crate in W1 | yes: installs mingw-w64 |
| W1 | `plat` module and `cfg` gates; gateway, dashboard and the five portable servers start on Windows unisolated | L | red: the windows-gnu check fails; green: it passes; runtime checks on a real Windows host | yes: needs a Windows machine or VM (open question 3) |
| W2 | GitHub Actions workflow: Linux test job, windows-latest build job, macOS compile job | S | red: the first run fails on W0 errors; green after W1 | yes: new files that push to a public repo and start free-minute jobs |
| W3 | Windows backend for `jail`: one of (a) own job object plus AppContainer, (b) `mxc` wrap, (c) WSL2 route; codemode and gitforge run on it | L | red: the probe from step 3 on Windows; green: same | yes: choice (open question 2) and a Windows host |
| W4 | macOS: compile check on the runner, then Seatbelt through MXC or `sandbox_init` | M to L | red and green as W1 | yes: needs a macOS host or runner; later |

Order: 1, 2, 3, 4 (report only), then 5, 6, 8 in any order; 7 and the default flip wait for the user. W0 to W2 can run next
to them; W3 and W4 last.

Limits of this isolation, stated so nobody counts on more: bubblewrap shares the host kernel, so a kernel bug is a way out
(the `vm` profile is for that); the same uid can still ptrace or read `/proc` of its siblings unless the pid namespace is
private (SECRETS.md 9.3 measured Yama scope 1 on this machine); user-namespace creation must be allowed by the kernel; and a
`masked` server is not a secret keeper, only a smaller one.

## 7. Open questions (5, with the default I take if no answer comes)

1. **Default flip.** Move trusted servers from `open` to `masked`? Default: ship report-only (step 4), flip one server at a
   time after the user reads the report; `external` stays `open` with a reason shown in `status`.
2. **Windows backend for isolation (W3).** Own job object plus AppContainer (no telemetry, largest work), MXC wrapped (least
   work, Windows 11 24H2 and newer, Microsoft telemetry on the prebuilt binary, none when built from source), or the Linux
   jail inside WSL2? Default: W1 unisolated first; for W3 the MXC wrap built from source with an empty
   `MXC_TELEMETRY_COMPONENT_PATH`, and the own backend only if MXC does not fit. Windows 10 stays unisolated with a warning.
3. **A Windows host to test on.** A machine or VM, or CI only? Default: CI on a free public-repo Windows runner plus the
   user's own run later; nothing is claimed as working on Windows before a real run.
4. **The ready image.** Reuse the AlmaLinux image from the VM folder (add `mxp-guest`, the Alma image build scripts were not
   read) or build a minimal new one? Default: reuse, change nothing there until the user says yes.
5. **macOS scope.** Compile check only for now, isolation later? Default: yes, later; the Apple Virtualization.framework page
   was unreadable, so any VM route on macOS waits for that reading.

## 8. NOT CHECKED, with the page tried

- Windows Sandbox start time in milliseconds; AppContainer versions, loopback exemption and handle inheritance
  (learn.microsoft.com win32/secauthz/appcontainer-isolation); `wsl.exe` stdio piping; WSL on Home; `wslc` edition and
  preview status (learn.microsoft.com wsl-container); Hyper-V start time.
- Apple Virtualization.framework (developer.apple.com/documentation/virtualization, titles only); the `sandbox-exec` man page.
- Docker Desktop prices (docs.docker.com/subscription/desktop-license, no prices on the page); Podman licence; systemd-nspawn
  start time; podman start time.
- bubblewrap licence line (containers/bubblewrap README, line cut); firecracker host requirements (README section cut);
  seccomp crate options; rlimit and cgroup mechanism.
- GitHub runner labels and specs (docs.github.com about-runners page); a windows-gnu cross-compile of this workspace;
  mingw-w64 package names.
- Windows ACL inheritance under the user profile; `std::os::windows::process::CommandExt` flags; Deno named pipes; which bash
  on Windows; a prebuilt `wxc-exec` release asset; compiled size added by `mxc-sdk`; `dirs` paths per platform.
- Our own bubblewrap start time and the split of the 2.8 s Firecracker first call.
