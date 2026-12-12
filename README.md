# Humanitl

<p align="center">
  <img src="images/readme/icon.png" width="96" height="96" alt="Humanitl app icon">
</p>

<p align="center"><strong>Humanitl lets a sandboxed AI coding agent use the internet, one approved request at a time.</strong></p>

<p align="center">
  <a href="https://github.com/nurkert/Humanitl/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/nurkert/Humanitl/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/nurkert/Humanitl/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/nurkert/Humanitl?include_prereleases&sort=semver"></a>
  <a href="LICENSE"><img alt="License: GPL-3.0-only" src="https://img.shields.io/badge/license-GPL--3.0--only-blue.svg"></a>
  <img alt="Platform: Linux and macOS" src="https://img.shields.io/badge/platform-Linux%20%7C%20macOS-lightgrey.svg">
</p>

<p align="center">
  <a href="https://humanitl.de/en/">Website</a> ·
  <a href="https://humanitl.de/en/download/">Download</a> ·
  <a href="docs/README.md">Documentation</a> ·
  <a href="docs/SECURITY.md">Security model</a> ·
  <a href="README.de.md">Deutsch</a>
</p>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="images/readme/intercept-light.png">
  <img src="images/readme/intercept-dark.png" width="100%" alt="Humanitl's Decisions screen during an npm install: 15 requests to registry.npmjs.org wait for a decision in the queue. The open request, GET https://registry.npmjs.org/lodash, shows its six headers, the notice 'Held because no rule matches (default: ask)', and the buttons Allow, Edit + Allow and Block; the Domain panel on the right says the host is not in the catalog, names npmjs.org as the registrable domain and shows it as unranked."> <!-- terms: keep: quotes the notice as the screenshot shows it -->
</picture>

<p align="center"><sub>The macOS app replaying a recorded <code>npm install</code> in the background service's demo mode: 15 requests waiting for a decision, none sent.</sub></p>

The agent runs in a sandbox that has no network interface (on macOS: interfaces exist, but every
way out except the door is refused, see [macOS](docs/SECURITY.md#12-macos-seatbelt-instead-of-bubblewrap)).
Its only way out is a moderating proxy on the host. A request that no rule decides waits for your decision, shown to
you with headers, parameters and body, and the proxy forwards it upstream only after you allow it.
Two kinds of traffic go without a hold: requests an `allow` rule matches, and the declared
passthrough to your language model. You can also pause decisions on purpose, from the header or
with `humanitl intercept pause`: until you resume, start a new session or restart the background service,
requests that would wait for you go out at once, each recorded as `paused`, under a running caution
tape; block rules and the sandbox stay, and nothing inside the sandbox can set the pause. If you
choose it, a decision proxy of your own behind Humanitl decides instead of you here
(`egress.proxy` with `hold.ask_mode = "upstream"`, off by default): a request no rule decides goes
to it unheld, and it sees the decrypted traffic; block rules still stop a request before it (the
declared passthrough to your language model is allowed by rule ahead of them and leaves through it
too), and
every request stays approved by a rule, by you, or by that proxy
([details](docs/SECURITY.md#the-proxy-behind-decides-holdask_mode--upstream-hum-512)). Everything is recorded, except during a recording outage (disk
full, database locked): then traffic continues unrecorded and the app says so on every card.

### In three steps

1. **The agent runs sealed.** bubblewrap and seccomp on Linux, Seatbelt on macOS; its only way out
   is the Humanitl proxy.
2. **Every unknown request waits for your decision.** You see method, host, headers, query and body, why it
   waits, and what the domain is.
3. **You decide.** Allow, edit and allow, block, or keep the decision as a rule; every decision is
   recorded in a hash-chained audit log.

Install: [Linux](#linux) · [macOS](#macos).

## Why

Local language models are now good enough for real work, but they know less by heart and need to
look things up. An agent working on sensitive client data can put that data into a request, through
prompt injection, a malicious package or a manipulated model. Until now the only safe answer was no
internet at all.

Humanitl makes internet access possible under human control: the agent asks, the proxy holds, a
person decides, and everything is recorded. Humanitl runs locally on your machine and sends no data
to us: no account, no telemetry, no crash reports. The one connection it makes for itself is a
daily look at GitHub for a newer release, which you can turn off
([updates](#updates-from-inside-the-app)).

## The three guarantees

The security argument fits in three sentences, and each one can be checked from inside the running
sandbox (`BACKLOG.md` 4.1).

### On Linux: bubblewrap and seccomp

1. **No network interface. There is nowhere for traffic to go.** `bwrap --unshare-all`: only `lo`
   exists, no outside address, no route, no DNS, no ICMP, no QUIC, no raw sockets.

   ```sh
   ip link        # shows only lo
   ```

2. **Exactly one door: a socket that leads to Humanitl.** The background service's proxy socket is bound into
   the sandbox as a single file.

   ```sh
   find / \( -path /proc -o -path /sys -o \( -path '/dev/*' ! -path /dev/shm ! -path '/dev/shm/*' \) \) -prune -o -xtype s -print 2>/dev/null
   # exactly one line: /run/humanitl/proxy.sock
   ```

   `-xtype s`, not `-type s`: bwrap binds the proxy socket over an empty regular file, and `find` trusts the directory entry for a bare `-type`; and no `-xdev`, because `/work`, `/tmp`, `/dev/shm` and `/home/agent` are separate mounts where a planted socket must show up.

3. **The kernel opens no new door (seccomp).** The shim installs a filter before it starts the
   agent: `socket()` only for `AF_INET`/`AF_INET6` with `SOCK_STREAM`, everything else `EPERM`,
   plus `ptrace`, `io_uring_*`, `process_vm_*`, `keyctl` and every x32 syscall refused.

   ```sh
   grep Seccomp /proc/self/status   # Seccomp: 2
   ```

### On macOS: Seatbelt

macOS has no network namespace, no mount namespace and no seccomp. There the sandbox is Seatbelt:
the background service writes one profile per session, and the kernel holds the shim and every process it
starts to that profile.

| # | Linux | macOS |
|---|---|---|
| 1 | No network interface | **No way out.** The interfaces exist, but every `connect`, `bind` and `sendto` except the door ends in `EPERM`; there is no name resolution. |
| 2 | Exactly one door | **Exactly one door.** Allowed are the background service's proxy socket, the session's loopback port on which the shim relays to it, and a second random port of the session for the agent's own local server. |
| 3 | seccomp | **The kernel holds the process to the profile.** `AF_ROUTE`, `AF_SYSTEM`, `AF_NDRV` and raw sockets are refused at `socket(2)`. |

The checks carry the Linux names, so the isolation panel and `humanitl sandbox check` read the same
report on both systems. What macOS gives less than Linux is listed under
[Where macOS gives less than Linux](#where-macos-gives-less-than-linux) and in
[`docs/SECURITY.md` section 12](docs/SECURITY.md#12-macos-seatbelt-instead-of-bubblewrap).

### On Linux, by choice: Podman

On Linux you can choose rootless Podman with the runtime `crun` as a second sandbox backend
(`--backend podman` or `sandbox.backend = "podman"`; `auto` stays bubblewrap): the same shim checks
the same three guarantees, at the same isolation level as bubblewrap, `namespaces` over the shared
host kernel ([`docs/SECURITY.md` section 13](docs/SECURITY.md#13-linux-podman)).
`humanitl sandbox backends` lists each backend with its level and what it lacks.

### On Linux, by choice: a kernel of its own

On Linux on x86-64 you can choose the isolation level "Own kernel", the backend `qemu` (`--backend qemu` or
`sandbox.backend = "qemu"`; `auto` stays bubblewrap): the agent runs in a micro-VM with a guest
kernel of its own, the three guarantees are carried on the host so that they hold even with root in
the guest, and the escape suite runs against it with root in the guest in the CI job
`escape-tests-qemu` ([`docs/SECURITY.md` section 14](docs/SECURITY.md#14-linux-qemu-micro-vm-own-kernel)).
It needs `/dev/kvm`, `qemu-system-x86`, `virtiofsd`, `vhost-device-vsock` and a guest kernel with
virtiofs built in; a missing prerequisite refuses the start with `SANDBOX_045`, never a fallback to
another backend, and it is the only backend that meets `sandbox.min_isolation = "kernel"`.

### Check it yourself

`humanitl sandbox check` runs all three in a short-lived sandbox, and the app shows them on the
Sandbox screen under Isolation, each with the evidence it produced:

```sh
humanitl sandbox check                                            # Linux
/Applications/Humanitl.app/Contents/MacOS/bin/humanitl sandbox check   # macOS
```

The shim measures the same three at every session start. If one fails, the session is stopped and
its state is `failed`; there is no "start anyway". The full argument is in
[`docs/SECURITY.md`](docs/SECURITY.md).

### What CI checks on every commit

The escape tests in [`tests/escape/`](tests/escape/) run in the CI job `escape-tests` on every
issue branch and on `main` ([`docs/SECURITY.md` section 9](docs/SECURITY.md#9-what-we-verify-in-ci)):

| Test | What it proves |
|---|---|
| ESC-1 [`sockets`](tests/escape/esc-1-sockets.sh) | socket families and types, `io_uring`, x32, interfaces, routing, capabilities, `Seccomp: 2` for every process, PID 1, refusals reported |
| ESC-2 [`mounts`](tests/escape/esc-2-mounts.sh) | mount surface, exactly one socket, no host `/proc`, hostname |
| ESC-3 [`egress`](tests/escape/esc-3-egress.sh) | no egress without the proxy; every request no rule decides lands in the queue (`allow` rules and the LLM passthrough skip it); no DNS before the decision, proven at the log of a recording name server |
| ESC-4 [`rules`](tests/escape/esc-4-rules.sh) | the rule table including homograph, IP literal, WebSocket and body cap |
| ESC-5 [`filesystem`](tests/escape/esc-5-filesystem.sh) | symlink marking, masked paths, OSC 52, audit tampering |
| Seatbelt suite [`macos/run.sh`](tests/escape/macos/run.sh) | in the CI job `macos`: every way out the profile must refuse, tried from inside a real Seatbelt sandbox (TCP, TLS, DNS, UDP, IPv6, raw and routing sockets, another loopback port, the home directory, masked files, the profile itself) |

## What it does not protect against

Read [`docs/THREAT-MODEL.md`](docs/THREAT-MODEL.md) before relying on Humanitl.

### Six declared side channels

Six side channels are declared, shown in the app and not closed. Two of them are open data paths
out of the sandbox:

| Channel | Data can leave? | What it means |
|---|---|---|
| [The LLM passthrough](docs/SECURITY.md#51-the-llm-passthrough) | yes | Your language model sees every prompt the agent sends it, without a hold; that host is part of what you trust. A project can choose another of your saved model servers for its sessions, so every server you saved is. With a cloud model the host is the provider: what the agent reads goes there as part of its requests, by design and not as a leak of the sandbox; Humanitl says so in the session header, at the start and in `humanitl doctor`, and asks once per agent and provider ([cloud inference](docs/SECURITY.md#cloud-inference-hum-516)). |
| [The project folder `/work`](docs/SECURITY.md#52-the-project-folder-work) | yes | It is writable; what the agent leaves there, a human may carry out later. Where the system allows it, the agent writes to a working copy by default, and only the changes you apply reach the folder; elsewhere it writes to the folder directly. |
| [Terminal output](docs/SECURITY.md#5-declared-side-channels) | no | It comes from the agent and is filtered, not trusted. |
| [Host names in the recording](docs/SECURITY.md#5-declared-side-channels) | no | They stand in plain text in the recording and in every export. |
| [Package caches](docs/SECURITY.md#5-declared-side-channels) | no | They are per project and carry data between sessions of that project. |
| [The credential file of an agent installed in isolation](docs/SECURITY.md#57-the-credential-file-of-an-agent-installed-in-isolation) | no | With an agent installed in isolation, a renewed login goes back into its isolated installation so the next session starts logged in. Only that one file, checked against the agent's format, never older and never of another account; within its format a session can still leave a few bytes for the next one. Every write-back is in the audit log; `agents.<id>.credential_writeback = false` turns it off. `agents.encrypt_credentials = true` keeps the file encrypted at rest, the key only in the system keyring; the background service still decrypts it for every session. |

**Finally, you are the classifier:** an approved request goes out, so read what you approve
([`docs/SECURITY.md`](docs/SECURITY.md#5-declared-side-channels)). Responses and WebSocket frames
are recorded but never wait for a decision, there is no HTTP/2 to the destination, and the isolation check runs
once the agent has started, not before; the full list is in
[section 5.6](docs/SECURITY.md#56-other-known-limits).

### Where macOS gives less than Linux

Each point is a channel in the threat model
([`docs/SECURITY.md`](docs/SECURITY.md#what-is-different-and-what-follows)):

- **Loopback is shared with the host (K-19).** The door listens on a loopback port that every
  local process of every account can reach. Such a process reaches only the proxy, but with the
  session's rules: what an `allow` rule or the LLM passthrough lets through goes out without a
  hold. The agent in turn reaches no other loopback port than these two of its session.
- **There is no PID namespace (K-20).** At the end of a session the shim kills the processes of
  its session, best effort. A process that starts another session outlives the sandbox and, while
  the background service runs, can still send requests through the proxy socket under the profile. Until
  HUM-331 restricts that socket, restart the background service (`humanitl daemon restart`) after a session
  you do not trust.
- **A deny list instead of an allow list for reading (K-21).** The sandbox reads everything outside
  `/Users`, `/Volumes`, `/private/var/folders`, `/private/tmp` and `/private/var/tmp`, among them all of `/etc`,
  `/opt/homebrew` and `/usr/local/etc`. A credential in a configuration file there is readable by
  the agent, which could send it to the LLM passthrough without a hold. Keep secrets in your home
  directory.
- **Seatbelt is deprecated and documented only by example (K-22).** The macOS suite runs on the
  macOS 15 runners of GitHub and was run on macOS 27 during development; other versions are not
  tested. On every version a red isolation line stops the session.
- **Side channels inside the host (K-23):** POSIX semaphores and shared memory, the system log.
  None of them leaves the machine.

### Out of scope

Humanitl does not claim to protect against: an attacker with root on the host or a kernel
exploit; physical access; manipulated Humanitl packages; the human who approves; the LLM host;
what the agent writes into `/work` and a human later passes on; microarchitectural and timing
side channels; availability (a blocked agent is the intended outcome); other processes of the same
account; network attacks on the host itself
([`docs/SECURITY.md`](docs/SECURITY.md#out-of-scope)).

## Install

Every release is on the [releases page](https://github.com/nurkert/Humanitl/releases) and on
[humanitl.de](https://humanitl.de/en/download/), for Linux x86_64 and for macOS.

### Install script (Linux and macOS)

```sh
curl -fsSL https://humanitl.de/install | sh
```

One script for every system: it takes the APT repository on Debian and Ubuntu, the `.rpm` on
Fedora and its relatives, the AUR package on Arch once it is published, the archive under
`~/.local` elsewhere, and the disk image on macOS. It shows every step and asks first, calls `sudo`
only for the package step, checks every download against `SHA256SUMS`, and never removes the
macOS quarantine. Read it first on [humanitl.de/en/install-script](https://humanitl.de/en/install-script/)
or as [`install.sh`](install.sh); `sh -s -- --dry-run` shows what it would do without changing
anything. Details:
[`docs/guides/install.md`](docs/guides/install.md#the-install-script).

### Linux

Debian 13 or Ubuntu 24.04 and newer on x86_64 (glibc 2.39; Debian 12 and Ubuntu 22.04 are too
old), kernel 5.4 or newer, unprivileged user namespaces, `bubblewrap` 0.8 or newer and a systemd
user session. After installing, `humanitl doctor` prints
one line per precondition, with the fix for every line that is not ok.

#### APT repository (recommended)

```sh
curl -fsSL https://apt.nurkert.de/install/humanitl | sudo sh
humanitl daemon install        # runs: systemctl --user enable --now humanitld.socket
humanitl sandbox check
```

<details>
<summary>Read the script before running it</summary>

```sh
curl -fsSL https://apt.nurkert.de/install/humanitl | less
```

The script places the signing key of the repository at
`/usr/share/keyrings/nurkert-archive-keyring.gpg`, the source at
`/etc/apt/sources.list.d/nurkert.list`, and installs the package. Whoever does not trust a pipe
into a root shell takes the `.deb` from the release page instead
([`docs/INSTALL.md`](docs/INSTALL.md#apt-repository)).

</details>

| Format | File | Notes |
|---|---|---|
| APT repository | `apt.nurkert.de` | later versions arrive with `apt upgrade` |
| Debian package | `humanitl_<version>_amd64.deb` | `sudo apt install ./humanitl_<version>_amd64.deb`, then `humanitl daemon install`; the user service is socket-activated |
| Archive | `humanitl-<version>-linux-x86_64.tar.gz` | `bin/humanitl daemon install` writes its own user unit, without socket activation; for servers and scripted setups |

### macOS

`Humanitl-<version>-macos.dmg` (or the same app as `.zip`), for Apple Silicon and Intel, macOS 12
or newer. Open the disk image and drag Humanitl into Applications.

The app is signed ad hoc, not with an Apple Developer ID, so macOS refuses the first start. Allow
it once under System Settings › Privacy & Security › Open Anyway; that keeps Gatekeeper's check of
this app. Start the app from Applications; the setup screen installs the background service as a
launchd agent. The command line lies inside the app:

```sh
/Applications/Humanitl.app/Contents/MacOS/bin/humanitl daemon status
/Applications/Humanitl.app/Contents/MacOS/bin/humanitl sandbox check
```

### Verify the download

```sh
sha256sum -c SHA256SUMS --ignore-missing               # Linux
shasum -a 256 -c SHA256SUMS --ignore-missing           # macOS
```

Releases before 1.0.0 are **not signed**: `SHA256SUMS` protects against a damaged download, not
against a tampered release. Signed packages come with 1.0.0. What the check proves and what to do
when it fails: [`docs/guides/verify-download.md`](docs/guides/verify-download.md).

### Updates from inside the app

Humanitl sends no request of its own until you switch it on, and the update check is no
exception: it is off by default. "Check for updates" in the start window, `humanitl update check`
and "Check now" in the settings ask GitHub once, when you click. `update.check = true` in
`config.toml`, or the switch "Check for updates automatically" in the settings, turns on a daily
check; a `config.toml` that already says so keeps it. The question goes to `api.github.com`, then
`github.com` for the release's files; it never goes through the agent's proxy and sends nothing but
what any download sends (the address and a `User-Agent: Humanitl/<version>` header). A newer release
shows as a quiet notice in the status bar; nothing is installed without a click. Every request
Humanitl makes without being asked is listed with its switch in
[`docs/SECURITY.md`](docs/SECURITY.md#requests-humanitl-makes-on-its-own).

Before the background service believes anything about a release, it checks the release's update manifest
(`update-macos.json`, `update-linux-x86_64.json`, `update-linux-x86_64-appimage.json`) against an
Ed25519 key built into Humanitl. The manifest names version, download address (only under
`https://github.com/nurkert/Humanitl/releases/download/`), SHA-256 and size; a missing or wrong
signature, an older or equal version or a mismatching download is refused. On macOS, the
signature and the entitlements of the new app are checked like the release build does, then
`Humanitl.app` is swapped and the previous one kept until the swap succeeded. An unpacked archive
or an AppImage in a folder of your own is swapped the same way. A package from the APT or dnf
repository is upgraded by its package manager through `pkexec`, with its own signatures; the AUR
and a package installed from a file get the command to copy. A stolen release key could sign a
malicious update; a GitHub account taken over without the key cannot. Turn the daily check off
again in the settings or with `update.check = false`
([`docs/SECURITY.md`](docs/SECURITY.md#updates-from-inside-the-app)).

Prerequisites in detail, the agent, updates and removal:
[`docs/guides/install.md`](docs/guides/install.md).

## First session

1. Open the app; the setup screen checks the background service, the sandbox and the model server.
2. Enter your model server and test it ("Contact it").
3. Choose the project folder the agent may see.
4. Start the session and read the isolation check: three green lines and one amber line for the
   model.
5. Decide the first request that waits for a decision: allow, block, or remember it as a rule.

Step by step: [`docs/guides/first-session.md`](docs/guides/first-session.md).

### A tour of the app

The screenshots below come from the macOS app replaying a recorded `npm install` in the background service's
demo mode.

#### Decisions

<img src="images/readme/notice-dark.png" width="480" alt="A request that waits for a decision, with its reason. The card 'This request is waiting for you' reads 'Held because no rule matches (default: ask). Allow sends it unchanged; the response is recorded, not held. Use the arrow to remember a rule.' Below it the buttons Allow (Enter) with an arrow, Edit + Allow (E) and Block (B), and the line 'Held: no rule matches · default: ask'."> <!-- terms: keep: quotes the card as the screenshot shows it -->

Requests that wait for a decision stand in a queue. `Enter` allows, `E` opens the editor, `B` blocks, and the arrow
next to Allow decides once, or remembers the decision as a rule for the session, an hour or for
good. Every card says why it waits, and the domain panel (on the right in the screenshot at the
top) shows the catalog entry, the registrable domain and its rank.

#### Edit before it leaves

The editor shows "As sent" and "Going out" side by side, with findings marked: card numbers,
e-mail addresses, IBANs, IPv4 addresses, phone numbers, secrets and terms of your own. "Replace all
with pseudonyms" swaps each finding for a stable placeholder. The target cannot be changed, and the
history keeps both versions.

#### Rules

<img src="images/readme/rules-dark.png" width="440" alt="The bundled rules on the Rules screen: 'block * models.dev' and 'allow * ip:192.168.1.50', each marked always, with the note that they can be switched off but neither changed nor removed, and at the end 'Otherwise · ask: a request that no rule matches is held for you'."> <!-- terms: keep: quotes the rule list as the screenshot shows it -->

A rule says `allow`, `block` or `ask` for a host pattern, narrowed by method, path, scheme or port. The order of evaluation is on the
screen: temporary rules, saved rules, bundled rules, then "Otherwise · ask"; the passthrough to your
model is checked before all of them. While you type, a dry
run shows which recent requests a rule would have matched; `humanitl rules test <url>` does the
same for one URL. Bundled rules can be switched off, not deleted.

#### History and audit

<img src="images/readme/history-dark.png" width="900" alt="The History table: the chips Held, Blocked, With findings, Edited, Enquiries and LLM traffic hidden above the columns time, method, host, path, status, size, ms, findings and decided by; ten GET requests to registry.npmjs.org, each still waiting, and '15 of 15 loaded'."> <!-- terms: keep: quotes the chips as the screenshot shows them -->

Every request of this and earlier sessions, filterable with `host:`, `decision:` and `since:`;
traffic to the model server is hidden by default. Export writes hosts, full paths, all headers and
both bodies in clear text, and says so before it writes. The audit log is tamper-evident, HMAC-sealed and chained,
with anchors: "Check now" verifies it, and it exports as JSONL or CSV. What the chain does not
prove is in [`docs/SECURITY.md` section 8](docs/SECURITY.md#8-the-audit-log).

#### The sandbox, visible

The Sandbox screen holds the agent's terminal, marked as untrusted output. On Linux it lists every
path the agent sees: the project as `/work`, read-write, read-only or as a working copy, everything else read-only or
empty, and "Show the exact command" opens the complete sandbox command line. On macOS the table and
the command preview still show that Linux plan until HUM-330, not the Seatbelt profile that runs;
what the agent can read there is under
[Where macOS gives less than Linux](#where-macos-gives-less-than-linux) (K-21).
`humanitl sandbox exec` opens a further shell next to the agent, under the same limits.

#### Keyboard first

<img src="images/readme/palette-dark.png" width="600" alt="The command palette over the Decisions screen, listing Go to Intercept, History, Rules, Sandbox, Audit and Setup, Toggle theme, Switch language to Deutsch, and further commands such as Expand sidebar, Open settings, Reconnect and Queue: allow all."> <!-- terms: keep: quotes the palette as the screenshot shows it -->

`Ctrl+1` to `Ctrl+6` switch between Decisions, History, Rules, Sandbox, Audit and Setup; `Ctrl+K`
opens the command palette, `Ctrl+,` the settings.

#### Also included

- `humanitl doctor` and the setup checklist: one line per precondition, each with its fix.
- Any OpenAI-compatible model server or Ollama, found with `humanitl llm discover` and tested with
  `humanitl llm test`, with several saved servers, chosen per project or profile. The access key lives in the system keyring on
  Linux and in the login Keychain on macOS, otherwise in a `0600` file, never in the
  configuration. The passthrough is logged, never
  waits for a decision.
- The agents OpenCode, pi, Claude Code (an API key from the keyring, inference to Anthropic
  or your gateway), Codex (an API key from the keyring or a ChatGPT login inside the sandbox,
  inference to OpenAI or your gateway) and the Antigravity CLI `agy` (a Gemini API key from the
  keyring, inference to Google or your gateway; the host's keyring login never enters), the profiles `default` and `llm-only`, and your own adapter
  ([`docs/guides/agent-profiles.md`](docs/guides/agent-profiles.md)).
- A session summary with the touched files and a secret scan over the diff
  (`humanitl sessions summary`).
- English and German interface, dark and light theme, an optional tray icon on Linux, a menu bar item on macOS.

## CLI

Every capability is an RPC first ([ADR-0018](docs/adr/0018-rpc-parity.md)); the app and the command
line `humanitl` are thin clients of the same background service and see the same queue, rules and history.
Every command takes `--json` for machine-readable output.

```sh
humanitl run --profile llm-only                            # a session that may reach only the model
humanitl go                                                # a disposable session, straight to the agent's prompt
humanitl rules test https://registry.npmjs.org/left-pad    # which rule decides; exit 10 block, 11 ask
humanitl audit verify                                      # check the hash chain with key and anchors
humanitl doctor                                            # one line per precondition, with a fix
humanitl sandbox check                                     # the three guarantees, measured in a sandbox
humanitl sessions summary <id>                             # what a sandbox run changed in the project
```

| Screen | Command |
|---|---|
| Decisions | `humanitl flows list`, `humanitl flows decide` |
| Rules | `humanitl rules list`, `add`, `update`, `remove`, `test` |
| History | `humanitl flows list`, `humanitl flows show` |
| Audit | `humanitl audit verify`, `humanitl audit export` |
| Sandbox | `humanitl run`, `humanitl go`, `humanitl sandbox attach`, `humanitl sandbox exec` |

Every RPC next to its command and screen: [`docs/reference/parity.md`](docs/reference/parity.md).

### Documentation

The index of the user and reference documentation:

| Topic | Document |
|---|---|
| Installation, updates, removal | [`docs/guides/install.md`](docs/guides/install.md) |
| Your first session | [`docs/guides/first-session.md`](docs/guides/first-session.md) |
| Agents and profiles | [`docs/guides/agent-profiles.md`](docs/guides/agent-profiles.md) |
| Every command and flag | [`docs/reference/cli.md`](docs/reference/cli.md) |
| The rule language | [`docs/reference/rules.md`](docs/reference/rules.md) |
| Resource limits | [`docs/reference/limits.md`](docs/reference/limits.md) |
| Configuration keys | [`docs/CONFIG.md`](docs/CONFIG.md) |
| Diagnostic codes | [`docs/DIAGNOSTICS.md`](docs/DIAGNOSTICS.md) |
| Security argument | [`docs/SECURITY.md`](docs/SECURITY.md) |
| Threat model | [`docs/THREAT-MODEL.md`](docs/THREAT-MODEL.md) |
| Architecture | [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) |
| Decision records | [`docs/adr/README.md`](docs/adr/README.md) |
| Design system | [`docs/DESIGN.md`](docs/DESIGN.md) |
| All documentation | [`docs/README.md`](docs/README.md) |

## How it works

<picture>
  <source media="(prefers-color-scheme: light)" srcset="images/readme/architecture-light.png">
  <img src="images/readme/architecture-dark.png" width="100%" alt="Architecture: the Flutter app (GTK on Linux, AppKit on macOS) talks gRPC over a Unix socket to the humanitld background service (Rust; systemd user service on Linux, launchd agent on macOS) with the crates proxy, rules, findings, recorder, audit, sandbox and ipc. A single door leads into the sandbox (bwrap --unshare-all and seccomp on Linux, a Seatbelt profile with a loopback door on macOS), where the shim and the agent (OpenCode, pi) run with /work and HTTP_PROXY pointing at 127.0.0.1:3128 on Linux and at the session's own loopback port on macOS. Out of the background service go only the LLM passthrough, logged and never waiting for a decision, and internet requests after you allow them.">
</picture>

<details>
<summary>Text diagram</summary>

```
+--------------------------------+      gRPC over UDS       +------------------------------------+
| Humanitl (Flutter)             | <----------------------> | humanitld (Rust)                   |
|  GTK on Linux, AppKit on macOS |  Stream: FlowEvent       |  systemd --user / launchd          |
|  Intercept · History · Rules   |  Cmds: Decide, Rules,    |  proxy     hold queue, MITM        |
|  Sandbox · Audit · Setup       |        Sandbox, Query    |  rules     pure matching logic     |
|  Terminal (xterm via stream)   |                          |  findings  regex detectors         |
+--------------------------------+                          |  recorder  SQLite + blobs          |
                                                            |  audit     hash chain              |
                                                            |  sandbox   backend trait           |
                                                            |  ipc       tonic server            |
                                                            +-----------------+------------------+
                                                                              | exactly one door
                                                            +-----------------v------------------+
                                                            | sandbox                            |
                                                            |  Linux: bwrap --unshare-all        |
                                                            |         + seccomp, socket bind     |
                                                            |  macOS: sandbox-exec, Seatbelt     |
                                                            |         profile, loopback door     |
                                                            |  shim: bridge, then exec agent     |
                                                            |  agent (OpenCode, pi) HTTP_PROXY=  |
                                                            |        127.0.0.1:3128 on Linux,    |
                                                            |        session port on macOS       |
                                                            |  /work  (project, ro|rw)           |
                                                            |  CA only as .crt, env kit set      |
                                                            +------------------------------------+
                                                                              |
                                                     LAN LLM (passthrough rule, logged)  ·  Internet (only after approval)
```

</details>

The background service resolves a host name only after a request was allowed
([ADR-0006](docs/adr/0006-dns-after-allow.md)), so not even a DNS lookup leaves before you decide.
The proxy is an own accept loop on hyper 1 with tokio-rustls and rcgen
(`daemon/crates/proxy/src/core.rs`); layers, crates and the dependency rules CI enforces are in
[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), the decisions in
[`docs/adr/`](docs/adr/README.md). The isolation model follows the Linux sandboxes of Claude Code
and the OpenAI Codex CLI, with [bubblewrap](https://github.com/containers/bubblewrap) as the
sandbox; on macOS it is Seatbelt ([ADR-0019](docs/adr/0019-seatbelt-on-macos.md)).

## Status

| Milestone | Delivers | Status |
|---|---|---|
| M0 Foundation | monorepo, CI, protobuf contract, core types, fake background service, escape-test harness | delivered |
| M1 Sealed box | sandbox provably closed, proxy holds a request | delivered |
| M2 First decision | rules, findings, recorder, Decisions and History screens | delivered |
| M3 Agent inside | OpenCode against a LAN model, terminal, isolation check, `humanitl run` | delivered |
| M4 Trusted editor | pseudonymisation, tamper-evident log, settings, German and English, packages | delivered |
| M5 Release 0.1 | fuzzing, limits, error paths, documentation, release | in progress |
| M12 macOS | Seatbelt sandbox, launchd agent and a disk image in every release | in progress |

A milestone counts as delivered when its demo script runs green in CI against a real background service and a
real sandbox (`tests/e2e/`), not when its code exists.

Version 0.1.0 is the first release (milestone M5). In it: the sealed sandbox with the three
guarantees and five escape tests in CI; the decision queue with allow, block, edit and rules; the
OpenCode and pi agents against a model in your network, with terminal and isolation check; history,
export and a hash-chained audit log; pseudonymisation in the editor; settings, German and English;
a `.deb` and a tarball. Since then: macOS with a Seatbelt sandbox, a launchd agent and a disk image
in every release (M12), and on Linux rootless Podman with `crun` and the isolation level "Own kernel" in a micro-VM
(backend `qemu`) as backends to choose. Not in it: holding responses or WebSocket frames, HTTP/2 to
the destination, a Docker backend, a browser for the agent. What comes after the MVP is
listed in [`BACKLOG.md` section 9](BACKLOG.md#9-nach-dem-mvp-priorisiert).

### Project health

- CI on every commit to `main`, every issue branch and every pull request
  ([`ci.yml`](.github/workflows/ci.yml)): Rust, Flutter, golden
  tests, the escape tests on Linux and macOS, and end-to-end runs against a real background service.
- Nightly fuzzing of the parsers and decoders ([`fuzz-nightly.yml`](.github/workflows/fuzz-nightly.yml)).
- Every release carries `SHA256SUMS`; see the [releases page](https://github.com/nurkert/Humanitl/releases).
  From 0.1.0 on, its notes start with its section of [`CHANGELOG.md`](CHANGELOG.md).
- Generated reference pages (CLI, configuration, diagnostics, parity) are checked for staleness in
  CI.

## Contributing

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) for toolchain, workflow and the definition of done. The
plan lives in [`BACKLOG.md`](BACKLOG.md) and the issue specifications in [`backlog/`](backlog/);
names and types every part agrees on are in [`backlog/CONVENTIONS.md`](backlog/CONVENTIONS.md).
Code and the user documentation are in English; the backlog, code comments and some reference
pages are in German. The most useful contribution is still to read
[`docs/SECURITY.md`](docs/SECURITY.md) and tell us where the reasoning is wrong. Security problems
go through [`SECURITY.md`](SECURITY.md), not public issues.

## License

GPL-3.0-only. See [`LICENSE`](LICENSE). Domain data from the
[Public Suffix List](https://publicsuffix.org/) and the
[Majestic Million](https://majestic.com/reports/majestic-million) under CC BY 3.0
(`catalog/RANKS-LICENSE`). The app icon is based on Font Awesome Free (CC BY 4.0); see
[`THIRD_PARTY.md`](THIRD_PARTY.md).
