# Security

Applies to: Humanitl 0.1

This document explains why an agent running under Humanitl cannot reach the network unseen,
where that statement ends, and how to check both yourself. It is written for two readers: a
professional without a security background who wants to know what they can rely on, and a
reviewer who checks every claim against a command or a file. Who attacks what is described in
[`THREAT-MODEL.md`](THREAT-MODEL.md); this document describes the mechanisms.

Where this document and the code disagree, the code is right and this document has a bug. The
seccomp rule table, the sandbox profile and the configuration schema are the sources; the
places that cite them are checked by tests (`security_doc_mentions_syscalls` in
`daemon/bin/humanitl-shim/src/seccomp.rs`, the generated [`CONFIG.md`](CONFIG.md)).

## 1. The claim

> The sandbox has no network interface, there is no way out, and the kernel refuses every
> socket family except loopback TCP. Its only ways in and out are the project folder `/work`
> and exactly one Unix socket to the proxy. Every byte on that socket is either an HTTP request
> you approved or a call to the declared LLM host, and both are recorded.

"You approved" means: you, at the moment the request waited for your decision, or in advance through a rule in
your rule set (your own rules, or the bundled ones you left switched on). Approval governs what the
proxy forwards upstream. Requests an `allow` rule matches and calls to the declared LLM host go
without a hold. "Both are recorded" holds while the recorder works: during a recording outage
(HUM-250) traffic continues unrecorded, and every client is told so
([section 5.6](#56-other-known-limits), item 12). In the maintenance sessions of agents
installed in isolation (install, update, login, configuration) "recorded" means without bodies:
method, host, path, headers, status, sizes and times, but no request or response body (#281,
[maintenance sessions in the recording](#maintenance-sessions-in-the-recording-281)). The one deliberate exception to "you, at the
moment the request waited for your decision" is the pause of decisions (HUM-407,
[section 6](#pausing-decisions)): for as long as you keep it on, a request that would wait for you
goes out at once. You switch it on over the background service socket only, it is visible and logged,
and it ends by itself. The claim rests on
three guarantees. They stand word for word in the isolation panel of the application (ARB keys
`isolationCheck1` to `isolationCheck3`) and in `BACKLOG.md` 4.1:

| # | Guarantee | Checked by |
|---|---|---|
| 1 | **No network interface. There is nowhere for traffic to go.** | [section 2](#2-guarantee-1-no-network-interface), ESC-1, ESC-3 |
| 2 | **Exactly one door: a socket that leads to Humanitl.** | [section 3](#3-guarantee-2-exactly-one-door), ESC-2 |
| 3 | **The kernel opens no new door (seccomp).** | [section 4](#4-guarantee-3-no-new-doors), ESC-1 |

On macOS the sandbox is Seatbelt instead of bwrap, and the three guarantees read differently
there; [section 12](#12-macos-seatbelt-instead-of-bubblewrap) states them and what changes.

### What the claim does not say

It does **not** say "the agent cannot exfiltrate data". Two channels are deliberately open,
shown in the application and described in [section 5](#5-declared-side-channels):

1. **The project folder.** The agent writes to `/work`. Whatever it leaves there is on your
   disk afterwards, including something a human later carries out themselves.
2. **The connection to the language model.** The agent sends code to the model without every
   inference being confirmed. Whoever controls the model host sees this traffic.

The precise statement is: the agent cannot exfiltrate **over the network** except through
requests that were approved, by a human or by a rule, and through the declared LLM host. The
sentence "the LLM host is part of the trusted computing base" is the condition under which
everything else holds.

Guarantee 3 does **not** mean "no sockets at all". The filter has to allow TCP over IPv4 and
IPv6, because that is how the agent reaches the proxy on `127.0.0.1:3128`. That an allowed TCP
socket still leads nowhere is the work of the empty network namespace from guarantee 1, not of
the filter: only `lo` exists there, and the routing table is empty. The three guarantees hold
together; none of them holds alone.

### The agent's own permission prompts (HUM-308)

Agents bring their own permission prompts: OpenCode asks "allow webfetch?" before it fetches a
page and can ask before a shell command or an edit. Inside the sandbox Humanitl switches these off
for fetching and running commands (`"webfetch": "allow"`, `"bash": "allow"` in the bundled
`opencode.json`, also in `OPENCODE_PERMISSION`); `edit` stays at OpenCode's own default, which
already allows it without a prompt. pi 1.4.0 has no such prompts. None of the guarantees above
rests on these prompts, and switching them off weakens none of them:

- **They are not a boundary.** The prompt runs inside the agent process, which sits on the
  untrusted side of B1 ([`THREAT-MODEL.md`](THREAT-MODEL.md#trust-boundaries)). A steered or
  compromised agent does not ask; a request it sends anyway waits for a decision at the proxy all the same.
- **The network question is asked once, at the door.** Every request leaves only through the
  proxy and is approved there, by a rule or by you. A second prompt before the same request
  asked you twice for one decision and taught you to click through.
- **Shell and edits stay inside the sandbox.** Commands run under the same namespaces and filter;
  writes that outlive the session reach only `/work`
  ([section 5.2](#52-the-project-folder-work)), which you review afterwards in the session
  summary, plus any `mounts.extra_rw` a profile declares and configured package caches
  ([section 5.5](#55-package-caches)). `/tmp` and the agent's home are a `tmpfs` and end with the
  session. The permissions `websearch` and `external_directory` stay denied. On Linux, with
  OpenCode 2.0.29 or newer, the managed configuration file enforces both denials for every agent.
  In OpenCode 1, and on macOS, the permissions are a default, not a lock. In every version the sandbox and the proxy are the
  boundary.

What stays with the agent is the question it may still ask about its own work, such as OpenCode's
prompt before reading a `.env` file or after the same call repeated three times. Neither is a
network decision, and both are left at OpenCode's default.

### Third-party agent extensions (HUM-309)

With `agents.pi.options.web_access` (before GitHub #199 `agent.pi.web_access`, a name that still
works) at `auto` (the default) or `on`, pi loads the npm package
`pi-web-access` when you have installed it with `npm install -g`. That is third-party code running inside the
agent process, so it sits on the untrusted side of B1 like the agent itself and gets no right the
agent does not have: the same namespaces, seccomp filter and mounts; its directory lies in a
read-only mount (normally `/usr`); it leaves only through the proxy, and every request it makes is
decided by a rule or, when no rule decides it, waits for your decision, like any other (measured: a fetch arrived at the proxy as `CONNECT`). Its own
SSRF guard is told to let the proxy resolve names (`ssrf.trustEnvProxy`), because the sandbox has
no resolver; that changes no guarantee, since the proxy is the only door anyway. No API key of a
search provider reaches the sandbox. What the claim does not cover is what you install: Humanitl
does not review the package, so a malicious version can do inside the sandbox what a steered
agent could do there. `agents.pi.options.web_access = "off"` keeps it out, and the profile in the
repository cannot switch it, under neither name.

### Agents installed in isolation (HUM-518, ADR-0023)

By default the agent comes from the host: the adapter finds its program on the background service's `PATH` or in
the user's bin directories, and the background service binds that one native file read-only (HUM-278). With
`agents.source = "depot"` or `agents.<id>.source = "depot"` (both closed to profiles in the repository;
the project settings may set `agents.<id>.source` per project, never past a company lock), and
always when your company locks the source to `depot`, the agent comes from its **isolated
installation** instead: a store per agent under the background service's data directory
(`$XDG_DATA_HOME/humanitl/agents/<id>/`, directories `0700`, files `0600` or `0700`, owned by the
background service's user), which the background service checks each time it opens it (owner, modes, no symbolic link out of
it; `AGENT_013` otherwise). Nothing from an isolated installation ever runs on the host: status, doctor and
preflight read the version from `manifest.json` and start nothing.

**Mounts.** A session of an agent installed in isolation gets two mounts of the background service, which no adapter can add:
the resolved version directory `program/<version>/`, never the `current` link, read-only at
`/run/humanitl/agent/`, each of its entries checked with the trust rules of `locate.rs` right before
the bind (owner, no write for others, no symbolic link out of the tree); and a scratch copy of the
isolated installation's `config/` and credential file under the session's runtime directory (at most 64 MiB),
writable at `/run/humanitl/agent-config`, deleted when the session ends and, after a crash, on the
next start. Nothing a session writes stays in the isolated installation except the one credential file, and only
through the guard of the write-back ([section 5.7](#57-the-credential-file-of-an-agent-installed-in-isolation)). The
isolation level "Own kernel" does not carry agents installed in isolation yet and refuses such a session with `AGENT_015`.

**One guard.** Every backend's plan first checks the final command and binds of the session: a
host path, a wrapper or a symbolic link to a program an adapter recognises as an agent installed in isolation, or a
host bind of such a program, is `AGENT_017`; the bare name starts the program installed in isolation. A bind that
puts a host place under another path (`--tests-dir`, a session bind, the project at `/work`) may
not be, hold or lie inside such a host install; the backend checks this again on the descriptor it
opened, so a symbolic link swapped after the guard reaches no mount. A reservation of the isolated installation per agent
(`agents/<id>.lock`) is kept from the start until the sandbox is gone;
`humanitl agents remove` waits for none and refuses (`AGENT_018`).

**Masks.** A launch check cannot stop a shell, and the default profile binds the host's `/usr`
read-only. With `depot`, and always under the lock, the launcher therefore covers every host install
location the agent's recipe lists (for Claude Code `/usr/bin/claude`, `/usr/local/bin/claude`,
`/usr/lib/node_modules/@anthropic-ai/claude-code`) with an empty read-only mount under Linux, **only
where the location exists on the host** (a missing one is skipped: there is nothing to reach, and no
mount point can be created under the read-only `/usr`). Seatbelt on macOS has no mounts: there the
masks are explicit deny rules for `file-read*` and `process-exec` on the same paths, placed after
the rule that allows reads outside the private trees, because in SBPL the last matching rule wins.

**Limit of the lock.** The lock keeps Humanitl from starting or exposing a host agent. It is no
defence against a user who deliberately copies an agent binary to a path no recipe lists: on their
own machine the user controls that, and the company lock does not claim otherwise.

**Maintenance runs (HUM-519, HUM-563).** `humanitl agents install` and `update` never run on the
host. The background service starts a sandbox of their own with the three guarantees and the proxy, but without
a project: its one writable place is its own writable directory beside the isolated installations
(`agents/.maintenance/`), bound as its `HOME` at `/run/humanitl/agent-home`; there is no `/work`,
the sandbox profile counts without `mounts.extra_ro` and `mounts.extra_rw`, no session bind, no
mount of an isolated installation and no host program come along, and the host installs of the agent are masked. The
mount policy refuses that directory as a project like the whole data directory; the guard admits
exactly the maintenance run's own directory, resolved, and only for a session the background service marked as a
maintenance run (`SANDBOX_006` otherwise). What the maintenance run may reach without a hold: the hosts of the
agent's recipe, each with the vendor's documentation as evidence (Claude Code:
`downloads.claude.ai`, `GET` and `HEAD` over HTTPS on port 443), as rules of this session that go
when the maintenance run ends; the stored rules are never written. For the maintenance run the bundled group is only
`rules/default.yaml`, without the LLM passthrough or a profile's rules; every other request waits for a decision
like in any session, and the person's own rules apply as always. What the maintenance run may not do: take over
anything but the program tree, run anything it downloaded (a verified recipe only downloads, the vendor's
installer is not executed; the vendor's install script below is the one exception), or name its own verdict: the background service checks the tree on its own copy
(regular files, directories, relative links inside, no sockets, FIFOs, devices, hard links or set-ID
bits, at most 2 GiB and 50,000 entries), verifies a signing vendor's manifest with the host's `gpg`
against the fingerprint fixed in the adapter, compares the program's SHA-256 with it, and only then
places `program/<version>/` and switches `current` with a journal. Where a vendor signs nothing but
publishes a list of checksums (Codex, HUM-566), the background service checks its own copy of the chain instead:
the release metadata names the release and the list's SHA-256, the list names the archive's; the
run compares the archive before `tar` unpacks it, and a tree without a file the recipe expects is
refused. The program of such a package starts through a link `<program> -> <path>` that only the
background service makes. Where a vendor publishes neither a signature nor a list but releases on GitHub as an
immutable release (OpenCode, #110), the background service checks its own copy of GitHub's release metadata:
it names the release of the version, says `"immutable": true`, and names exactly one SHA-256 for
the archive, which the archive must have; a release that is not immutable is refused, and the maintenance run
checks the same before it downloads the archive or `tar` unpacks it. A run that ends with a status
other than 0 or with a red guarantee changes nothing. The version is pinned: only `update` changes
it, or, when the person sets `agents.auto_update = "install"` (default `off`, closed to the profile in
the repository, GitHub #203), the background service's automatic update, which is the same maintenance run
with the same checks, starts only while no session runs and no session holds the agent's isolated
installation, and goes to exactly the version the vendor named in the last check; sessions keep the
version they started with, and the previous version stays. In a session the program directory is
read-only, so an agent's self-update fails there on purpose. *Limits:* an unsigned recipe's version
is the maintenance run's word, checked only for its form; a checksum list binds the version and the archive to
the vendor's release metadata, but only TLS to the vendor's host vouches for that metadata, and
the unpacked tree is bound to the archive by the maintenance run, which executes nothing it downloaded, not by
a check of the background service's; GitHub's release digest is a weaker anchor still: the SHA-256 is
GitHub's, computed when the asset was uploaded, not a statement of the vendor's, so whoever can
upload a release to the vendor's repository stands behind it as the vendor would, and only TLS to
GitHub vouches for the metadata (ADR-0023, amendment 2026-11-27); the isolation level "Own kernel" and Seatbelt refuse a maintenance run
for now (`AGENT_015`); one maintenance run at a time, and only while no other session runs.
When an install or update fails, the finding `AGENT_011` keeps the end of the maintenance run's output, at
most the last three lines and 400 characters, with control characters and escape sequences removed and the
secrets the background service knows masked; the same text, cleaned and masked the same way, is written
to the log of the background service, in the line that reports the failed maintenance run. A secret that
the output itself breaks across two lines is not recognised and appears as two pieces. The output of a
login or a configuration run is never kept, in no finding and in no log line (GitHub #188).

**The vendor's install script (GitHub #202).** Where a vendor offers no check the background service can
make (pi, the Antigravity CLI), and for every other agent only when the person sets
`agents.<id>.install = "vendor-script"` (closed to the profile in the repository, default
`verified`), the maintenance run executes the vendor's own install script or
`npm install --global --ignore-scripts` of the vendor's package. It runs only inside the same maintenance run: the three guarantees,
no project, the host's `/usr` read-only, only the hosts the adapter declares for it without a hold,
as rules of this maintenance run alone. It gets an empty home of its own inside the maintenance run's directory; what it
writes there is the tree the background service takes over, with the same checks as every tree, a
relative link only inside the tree, an absolute link only to a place inside that home, which becomes
relative. The shell profile files it changed are never taken over. Nothing of it is run on the host,
not even `--version`: the version comes from the vendor's version file or from the program's answer
inside the maintenance run, and like an unsigned recipe's it is the maintenance run's word, checked for its form.
A script that calls `sudo` from its `PATH` fails, and the cause says so; one that calls it by an absolute path fails too, as nothing in a maintenance run has a privilege, and its own output names why. Status, `--json` and the guided setup name
the anchor of each install: "signature checked", "checksums checked", "release digest checked" or
"vendor's install script, trusted over TLS like the vendor's own instructions". *Limits:* the
background service checks nothing of the download itself; what binds the program to its vendor is TLS to the
declared hosts, the same trust the vendor's own instructions ask for, and whatever those hosts serve
runs in the maintenance run. The sandbox bounds what it can reach and write, not what it installs, and the
installed program runs in later sessions like any other agent.

**Login and configuration runs (HUM-520).** `humanitl agents login` and `humanitl agents config`
are maintenance runs of the same kind that start the program installed in isolation instead of a recipe: the
program directory read-only, a writable copy of `config/` and the credential file as the agent's
configuration directory, its own writable directory as `HOME`, no project. The guard admits the
mount of an isolated installation in a maintenance run only for the agent the background service marked for it, and only with that
program as the command. The one exception is the login of OpenCode 2 (#266), which keeps its logins in a
database instead of the credential file: there the command may be a fixed launcher of Humanitl in front of
the program, admitted only as the recipe's own constant, with the program's name, the program and exactly the
login words, so only for a login run. After the login the launcher writes OpenCode's export of its
credentials into the copy, as a new file of mode `0600` that nothing may already occupy, never through
the terminal, and removes it if the export fails. The background service reads it once, without following
a link, only as a private file with one link and at most 1 MiB, deletes it before judging it, and
converts it into `auth.json`, which the guard checks like any credential file; an entry the file cannot
carry keeps the stored entry of its provider or fails the login (`AGENT_014`). Still only the
credential file goes back. A login reaches only the adapter's login hosts without a hold, as rules of
this maintenance run; afterwards only the credential file goes back, through the guard of the write-back
([section 5.7](#57-the-credential-file-of-an-agent-installed-in-isolation)), and, where the adapter names them, single
keys of another file that the background service reads, checks against their declared form (at most 64 KiB
together, from a file of at most 4 MiB, which the merge may not outgrow) and writes into its own
copy, only after the credential file and these keys all passed; if writing the keys fails, the
earlier login is put back under the same lock, so a login is all or nothing (an agent that keeps account state beside `mcpServers` in one file never gets that file
taken over). Every other change of the login run goes with its copy. The URLs a login prints are
shown; a client opens one on the host only after a click or `--open`, and only when its host is
one of the adapter's login hosts. Where an agent waits for a browser callback on its own loopback,
no port of the host is forwarded into the sandbox: the person pastes the URL from the browser, the
background service accepts exactly `http://localhost:<port><path>?<query>` and delivers it with one process
inside the maintenance run, and only on a backend whose sandbox has a loopback of its own; under Seatbelt the
sandbox shares the host's, so only the device flow works there, and a failed login names the
vendor's setting (`AGENT_014`). A configuration run lays its changed copy aside, lists every
changed file, those with keys that run commands first and these keys highlighted (for Claude Code
`hooks`, `apiKeyHelper`, `statusLine`, `mcpServers`, `env`), and replaces `config/` in one step only after the person
confirms (`AGENT_019` otherwise); the credential file never travels this way. JSON and TOML files are
searched, and a key is told by its name: by the agent's list and by words such as `command` or
`plugin`. Any other file, such as a script or Markdown, and one that cannot be read or parsed is
listed as not checked; an unusual name for a key that runs a command is not recognised. A new empty
value or a plain number is listed without the mark. A confirmation names the changes that were shown:
if another configuration run has replaced them, or the program does not say which ones it showed, nothing is taken
over. A list that is too long names every file with keys that run commands as long as there is room
and says how many files and keys it leaves out; if even one such file is missing from it, or if a
file has more than 200 of these keys and the list does not show them all, the background service
takes nothing over, whoever agrees. While the background service still runs a version before protocol
1.80, the command line and the app take nothing over either: they say so and how to restart it.

#### Maintenance sessions in the recording (#281)

The maintenance sessions of agents installed in isolation (install, update, login and
configuration, and the export of the credentials after a login) keep no bodies in the recording.
Their requests go to the vendors' download, sign-in and token endpoints; what they exchange is
account material and shows nothing of an agent's work. Each of their flows is recorded with
method, host, path (masked as everywhere), headers, status, sizes and times; `body_inline` and
the reference into the blob store stay empty, and no body file is written, not even a temporary
one. A finding in the body keeps its kind, place and the hash of the value, but not the start of
the value that other findings show. The proxy decides this when it assigns a flow to its session, from the kind of the session
the background service started, never from a host name; a session with a project records bodies
as before. Bodies that an earlier version recorded for such sessions are removed once, by a
migration of the recording at the next start of the background service, together with the start
of the value in their body findings and the body files no other row still names. The recording
database overwrites what it deletes (`secure_delete`), and after that migration the background
service folds its write-ahead log into the database and truncates it, so the removed bodies are
not left in free pages or in the log. *Limit:* the recording does not
store which sandbox a flow came from, so this removal recognises an old maintenance flow only
when the background service started no project between its own start and stop. Old maintenance
flows from a time it also started a project keep their bodies, and so do those of versions before
0.6.0, which stored the folder of every session. They stay until the retention period
(`recorder.retention_days`) removes them or the user deletes them with `humanitl projects clean`
(for example `--older-than DAYS`; see `docs/cli.md`) or "Clean up" in the start window of the
app.

#### Credentials in headers (#312)

An agent signed in with an account of its own sends a credential Humanitl does not know. Its value
is therefore hidden by the name of the header: for every host and every session, the values of
`authorization`, `proxy-authorization`, `cookie`, `set-cookie`, `x-api-key`, `x-goog-api-key`,
`api-key`, `x-amz-security-token`, `private-token`, `job-token`, `cf-aig-authorization`,
`cf-access-client-secret`, `cf-access-jwt-assertion`, `cf-access-token`, `x-auth-token`,
`x-access-token`, `x-csrf-token`, `x-xsrf-token`, `x-vault-token`, `x-gitlab-token`,
`x-registry-auth`, `ocp-apim-subscription-key`, `x-functions-key` and `x-forwarded-authorization`
become `••••` before they reach the recording or leave the background service for the app, the command line, an export or the clipboard. The
list stands in `daemon/crates/core-types/src/credential_header.rs`. The name is compared without
case. A known scheme word stays (`Bearer ••••`), a cookie keeps its name (`sid=••••`), and
`set-cookie` keeps its attributes such as `Path`. The audit log never contained headers.

The agent chooses what it writes into such a header, so a hidden value can carry something other than
a credential, for example the content of a file, and you cannot read it before you approve the
request. What you see is how long the hidden value is, beside the dots in the app and in the command
line, for example `•••• (43 characters)`; a value longer than a credential in that header usually is
is marked as unusually long. If in doubt, block the request.

The request itself is unchanged: the destination, or your decision proxy, gets the bytes the agent
sent, and the search for findings reads the real value. A finding in such a header keeps its place,
and the hash of the value, but not the start of the value that other findings show. The stored hash
lets someone who can read the recording check whether a guess is right. When you edit a waiting request, the app and the command line work on the hidden form;
where the dots are unchanged the background service puts the agent's value back, and where they
no longer match one value it blocks the request with `EDIT_006`. Dots that stand for a hidden value
are never sent. A `curl`
command exported from the history refuses to run until you set the missing value.

Headers that an earlier version recorded are shown hidden at once, and are removed from the file of
the recording once after the update. That happens in the background while the background service already
works: it goes through the recording in small steps between new requests, and if the background
service stops, the next start continues where it was. A recording of up to 64 MiB is then written anew
as a whole; the copy is made in memory, not in a temporary directory. In a larger one the
free pages are overwritten instead, so remains of rows that a version before 0.10 deleted or moved
can stay in unused space inside pages still in use. At the end the write-ahead log is truncated. If
the work cannot be finished, for example because the disk is full, `humanitl doctor` and the setup
screen say so and name the next step.

*Limits.* The name decides. A credential in a body, in a URL or in a header with another name is
not hidden by this rule; there the scanner looks for secrets ([the access key of the
model](#the-access-key-of-the-model-hum-140) is hidden wherever Humanitl knows it). Exports, backups
and file system snapshots made earlier keep what they hold, and so does the history of a decision
proxy.

### Trusted computing base

The trusted computing base is the set of components whose failure voids the guarantees. It is
deliberately small and consists of components that many other projects use as well.

| Component | Role | Requirement | Why we trust it |
|---|---|---|---|
| Linux kernel | namespaces, seccomp-BPF, capabilities | 5.4 or newer (the minimum `humanitl doctor` checks), tested from 5.10; `CONFIG_SECCOMP_FILTER`, unprivileged user namespaces allowed | the same mechanisms carry containers, Flatpak and the sandboxes of Claude Code and the OpenAI Codex CLI |
| `bubblewrap` | builds the sandbox | 0.8 or newer (`min_bwrap_version` in `profiles/sandbox/default.toml`); 0.10 or newer for descriptor binding | small, setuid-free in rootless mode, packaged by Debian and Fedora, under scrutiny for years |
| seccomp-BPF filter | refuses further socket families and dangerous syscalls | generated by `seccompiler` plus a hand-written prelude, source `daemon/bin/humanitl-shim/src/seccomp.rs` | a few dozen rules, enumerated in full by a test |
| `humanitl-shim` | holds the bridge, forks, installs the filter in the child, `exec` | Rust, no tokio, only `libc` and `seccompiler` | the process model is its whole content; six files |
| `humanitld` | proxy, hold queue, rules, recording, sandbox control | Rust; `unsafe` is forbidden in the library crates except one pre-exec hook in `humanitl-sandbox/src/inherit.rs`, and in the binary only in `bin/humanitld/src/systemd.rs` (removing the `LISTEN_*` variables) | memory safe, no interpreter, no runtime package tree |
| `hyper` 1, `tokio-rustls`/`rustls`, `rcgen`, with an own accept loop (`daemon/crates/proxy/src/core.rs`) | TLS termination and HTTP handling | versions locked in `daemon/Cargo.lock`, updated regularly | a Rust TLS stack without the OpenSSL class of memory bugs; the Rapid Reset and CONTINUATION flood history is followed |
| system certificate store | trust anchors for the background service's own connections to destinations (HUM-257) | `/etc/ssl/certs`, written only by root; `webpki-roots` when it holds no usable root | the store `curl`, `apt` and the browser trust; whoever changes it is root and outside the model |
| the LLM host | sees every prompt | must belong to the user | a declared side channel, not a technical safeguard ([section 5.1](#51-the-llm-passthrough)) |
| audit key file | HMAC key of the tamper-evident log | `$XDG_DATA_HOME/humanitl/keys/audit.key`, `0600` in `0700` | protects against other accounts, not against the same account |
| system keyring (Secret Service, on macOS the login Keychain) | the LLM access key (HUM-140, HUM-349) | `secret-tool` from `libsecret-tools`, on macOS `/usr/bin/security`; without an answer `$XDG_DATA_HOME/humanitl/keys/llm.key`, `0600` in `0700` | protects against other accounts, not against the same account; the agent reads the key inside the sandbox because it needs it |

**Not part of the isolation TCB: the Flutter application.** It is a gRPC client like the CLI
and cannot weaken the sandbox. It is trusted for the *decision*, though: it shows the human
what they decide about. An application that renders a body wrongly leads to a wrong approval,
which is why bodies are rendered as text and never in a web view.

**Not part of the TCB either: the profile in the repository** `<project>/.humanitl/profile.toml`. It
lives in the cloned repository. A key that would lift a protection of the user is refused there
with `CONFIG_003`, and the background service does not start. This covers `hold.hard_block_checksum_secrets`
(HUM-208) and `limits.recorder_max_body_bytes` (HUM-209): before, a profile in the repository could switch
off the hard block for IBANs and card numbers, or shrink the recording of every body to 1 KiB
while an approval sent the whole body. The full list is the column "Projekt" in
[`CONFIG.md`](CONFIG.md). Under `llm` a profile in the repository may set exactly one key, `llm.server`
(HUM-400): it chooses one of the model servers the user saved and can never define an endpoint,
a model or a key (section 5.1). Its `name` chooses only among the bundled profiles
(`CONFIG_009` for any other), and a profile it chooses loads its embedded text, keys and rules:
the user's own file of the same name under `profiles/` applies only when the human chooses that
profile (`--profile`, the profile of the session). A profile the profile in the repository chooses is bound
by the limits of the profile in the repository: a key that profile may not set and every rule other
than `block` and `ask` are skipped, each with a warning (`CONFIG_003`), and the start goes on. The
same profile chosen by the human applies in full.

Toolchain for reproducible builds: Rust 1.95.0 (pinned in `daemon/rust-toolchain.toml`,
minimum 1.89), Flutter 3.47.2 (pinned in `app/.fvmrc`), `bubblewrap` 0.8 or newer. `socat` is
**not** needed: the bridge lives in the shim, so that no further program runs in the sandbox.

## 2. Guarantee 1: No network interface

**Mechanism.** The sandbox is started with `bwrap` and the namespaces of `--unshare-all`
spelled out in the profile (`unshare = ["user", "pid", "net", "ipc", "uts", "cgroup"]`; a
profile that leaves one out is refused). Bubblewrap is a small, widely used program that
creates new *namespaces* without root: separate views of the kernel on network, processes,
mounts, IPC and hostname. In the new network namespace exactly one device exists, the loopback
interface `lo`, which bwrap brings up so that the bridge to the proxy can listen on
`127.0.0.1`. There is no outside address, no route, no DNS server, no ICMP, no QUIC, no raw
socket. bwrap runs with `--cap-drop ALL` and `--disable-userns` (`bwrap_args.rs`): the agent
holds no capabilities and cannot create a further user namespace in which it would get them back,
so nobody can add a device: `CAP_NET_ADMIN` is missing.

What that means in the kernel: a network namespace is a complete, separate network stack. A
socket created inside it can only reach interfaces of that namespace. With only `lo` and an
empty routing table, `connect()` to any address that is not loopback ends with
`ENETUNREACH`. An abstract Unix socket needs no path in the filesystem, but abstract sockets are
bound to the network namespace, and that namespace is empty.

**Check (inside the sandbox).**

```sh
ip link                 # only "lo"; without iproute2: cat /proc/net/dev
ip route                # empty
cat /proc/net/route     # only the header line
capsh --print           # Current: = (empty)
```

**Automated.** `tests/escape/esc-1-sockets.sh` (ESC-1) and `tests/escape/esc-3-egress.sh`
(ESC-3). At run time the shim reports the same as `IsolationCheck::NoNetworkInterface`
(`CHECK no_interfaces`); if it fails, the host stops the sandbox, reports `SANDBOX_014` and
never treats it as running. That is **not** "the agent does not start": see
[the window between `exec` and `SIGKILL`](#the-window-between-exec-and-sigkill).

**What an attacker would try.** Create a `veth` pair or a TUN device: fails without
`CAP_NET_ADMIN`. Send a UDP packet to a DNS server: fails at the filter already, at the latest
at the missing route. Use a descriptor inherited from the host: the background service passes only the
descriptors in `LaunchPlan::fds`, and the shim additionally closes everything a launcher handed
down without `CLOEXEC` before it forks.

## 3. Guarantee 2: Exactly one door

**Mechanism.** The background service creates its proxy socket on the host at
`$XDG_RUNTIME_DIR/humanitl/proxy/proxy.sock`, in a directory of its own with mode `0700`. The
**file** is bound into the sandbox at `/run/humanitl/proxy.sock`, never the directory. The
difference matters: a bound directory would show every file created there later, and the agent
could create sockets in it itself. The background service's gRPC socket
(`$XDG_RUNTIME_DIR/humanitl/daemon.sock`, mode `0600`) does not exist in the sandbox; only the
application and the CLI on the host steer the background service through it.

Inside the sandbox the shim listens on `127.0.0.1:3128` and forwards every accepted TCP
connection to that one socket file. The agent's environment points `HTTP_PROXY`, `HTTPS_PROXY`
and `ALL_PROXY` there and sets `NO_PROXY` empty; `NODE_USE_ENV_PROXY=1` makes Node's built-in
`fetch` and the `globalAgent` of `node:http` and `node:https` follow the same variables. The profile allows exactly one bridge: a second
one would be a second listener to a second Unix socket and is refused with `CONFIG_003`, a
bridge in the direction `out` with `SANDBOX_007`.

Everything else the agent needs comes from an allowlist whose complete form is the bwrap
argument list on Linux and the `sandbox-exec` line with its generated `sandbox.sb` on macOS
(`humanitl sandbox argv` prints the one that runs). In short, on Linux, from
`profiles/sandbox/default.toml`:

- read-only binds of `/usr`, `/etc/ssl`, `/etc/alternatives`, `/etc/ld.so.cache`,
  `/etc/localtime`, and the symlinks `/lib`, `/lib64`, `/bin`, `/sbin` into `/usr`;
- the Humanitl CA certificate as `/etc/humanitl/ca.crt`, generated minimal `/etc/passwd`,
  `/etc/group` and `/etc/hosts` (from the background service's memory, not from the host), and the shim at
  `/run/humanitl/humanitl-shim`;
- created fresh: an own `/proc`, a minimal `/dev`, `tmpfs` on `/tmp`, `/var/tmp`, `/dev/shm` and
  an empty `/home/agent`; a `HOME` or `XDG_CONFIG_HOME` from `sandbox.env` or the profile that lies
  under no writable mount gets a `tmpfs` of its own, and one in a place kept read-only (`/etc`,
  `/usr`, `/run` and the other system directories, under a read-only bind, or above another
  mount) stops the start with `SANDBOX_006`;
- the root itself, a `tmpfs` that holds the mount points, remounted read-only once everything is
  mounted: outside the writable mounts nothing can be created, changed or renamed, `/etc`
  included;
- the project at `/work`, with the masks of [section 5.2](#52-the-project-folder-work);
- the proxy socket file;
- the agent program, when it lies outside these binds (HUM-278): one native executable, bound
  read-only at `/run/humanitl/agent/<name>`, see below.

There is no `/etc/resolv.conf`. What is **not** bound stands in the code as a denylist the
argument builder enforces: `$XDG_RUNTIME_DIR`, `/run`, the host's `/tmp`, `/home`, `~/.ssh`,
`~/.gitconfig`, `~/.netrc`, X11, Wayland, D-Bus and Docker sockets. A profile naming one of them
is refused with `SANDBOX_006`. The shim and the proxy socket live under `/run/humanitl`, the one
directory that never comes from the host.

**The agent program (HUM-278).** Agents install per user (`~/.opencode/bin`, `~/.local/bin`,
`~/bin`), which the sandbox does not see. When the command is not startable inside, the background service
searches its `PATH` and these directories and binds the file it found read-only at
`/run/humanitl/agent/<name>`; the command then names that path. Only the configured agent
(`agent.command` or the adapter's default) is bound this way, never a command given after `--`.
This bind is checked by its own rules, not by the `SANDBOX_006` mount denylist, which would
refuse everything under `/home`: what is bound is one regular file, never its directory, and only
when it is a native ELF executable of type `EXEC` or `DYN` (a script would need files beside
it), owned by the user or root, and neither it nor its directory is writable by anyone else.
Group write counts only for the user's private group: named like the user, no listed members,
and no other account with it as primary group; where that cannot be shown, group write is
refused. Like the `mounts.extra_ro` sources (HUM-263), the file is opened once with
`O_PATH | O_NOFOLLOW`, checked through that descriptor (owner, mode, ELF header), and bound by
the descriptor (`--ro-bind-fd`, or `/proc/self/fd/N` below bubblewrap 0.10), so a swap of the path
after the check does not reach the sandbox. The agent is untrusted anyway; it receives read access
to the code it already runs, nothing more. An absolute `agent.command` follows the same rules.

**A session with the caller's command (HUM-280).** `humanitl run -- bash` gets the same adapter
files and environment as an agent the background service starts, and the configured agent is bound by exactly the
rules above, beside the caller's command; `/run/humanitl/agent` then stands first on the
sandbox's `PATH`, so the shell finds it by name. The caller's own command is still never bound:
it stays as written and must be startable from the profile's mounts. Nothing new reaches the
sandbox this way. The bind is the same one file an agent the background service starts would get, the key file is
the one that agent would read, and the directory on `PATH` holds that one bind and nothing else.
`PATH` gets that directory exactly once and first, so a same-named program in a directory such as
`/work/bin` cannot stand in front of the bind. When the key store does not give out the key
(`LLM_009`), a session with the caller's command starts without it and reports `LLM_009` as a
warning; no key file is written then. A session without a command still refuses to start.

**Bound is what was checked (HUM-263).** The project folder and every entry of
`mounts.extra_ro` and `mounts.extra_rw` are opened exactly once while planning
(`O_PATH | O_NOFOLLOW`, the project folder also with `O_DIRECTORY`). The mount policy then
checks the location `/proc/self/fd/N` names for the opened descriptor, and bwrap binds exactly
that descriptor: from bubblewrap 0.10 with `--bind-fd` and `--ro-bind-fd`, below that through
`/proc/self/fd/N` with an inherited descriptor. Before, the launcher checked the path and bwrap
resolved it a second time when mounting; whoever could write to a parent directory could swap
the directory for a symlink to `~/.ssh` in between. A swap after opening no longer reaches the
sandbox; a swap between resolving and opening fails the comparison and stops the start with
`SANDBOX_006`. A profile source that is missing at planning time is refused the same way.

The descriptor itself must never reach the agent: `openat(fd, "..")` from a host directory
descriptor would walk up the host's tree past every mount namespace. With `--bind-fd`, bwrap
closes it. In the `/proc/self/fd/N` fallback the shim closes it before it starts the agent,
together with everything else it inherited without `CLOEXEC`; the escape harness launcher
(`escape-launch`) therefore refuses to start without a usable shim when bwrap is older than
0.10. In the background service the descriptor carries `FD_CLOEXEC` all the time; only the bwrap child
loses it, between `fork` and `exec`. The preview (`humanitl sandbox argv`) has no descriptors
and keeps showing paths.

**The mount table equals the plan (HUM-437).** The socket walk sees a second door, not a second
mount: a directory of secrets a configuration source adds to the sandbox holds no socket. Every
backend therefore hands the shim, as a sealed memfd behind `--pins-fd`, the mount table the plan
expects and the device and inode of every checked target. Before anything else of the start the
shim compares `/proc/self/mountinfo` with that table as a multiset: entry by entry with mount
point, file system type, source, read-only or writable, `nosuid`, `nodev` and `noexec`. The source
of a bind is the device and inode of what was checked, read with `lstat` on the mount point and
counted only for the topmost mount there; the source of every other mount is its type. The table
holds every bind, tmpfs and mask of the plan and the backend's own entries (bwrap's root, `/proc`
and `/dev`). An extra entry, a missing one, a
different one, or a second mount stacked onto a planned point is `CHECK mounts_match fail`, and the
start ends with `SANDBOX_049` before the agent exists. Then `lstat` of `/work`, every entry of
`mounts.ro`, `mounts.extra_ro`, `mounts.extra_rw` and the agent program must give the device and
inode the launcher saw when it opened the source; a different pair is `CHECK mounts_pinned fail`
and `SANDBOX_042` with the path, the expected and the found pair. Both lines belong to the second
guarantee: exactly one door also means that nothing is mounted outside the plan. A shim on Linux
that writes neither line leaves the guarantee unproven. A host source with mounts of its own
beneath it fails this check too: bwrap binds recursively, and what comes along is not in
the plan. Masks and tmpfs under `/work` are planned, and mounted, only on paths that exist in the
project.

**Check (inside the sandbox).**

```sh
find / \( -path /proc -o -path /sys -o \( -path '/dev/*' ! -path /dev/shm ! -path '/dev/shm/*' \) \) -prune -o -xtype s -print 2>/dev/null
                                                    # exactly one line: /run/humanitl/proxy.sock
cat /proc/self/mountinfo                            # no /run/user, no X11, no docker.sock
hostname                                            # "sandbox"
```

**Automated.** `tests/escape/esc-2-mounts.sh` (ESC-2). At run time `IsolationCheck::SingleSocket`,
whose evidence comes from inside the sandbox: before `exec` the shim walks the sandbox
filesystem for Unix sockets and reports every one it finds (`CHECK single_socket`), next to
`CHECK bridge_listening`, which shows that the one door is open and answers. The walk has a
budget (without `/proc`, `/sys` and `/dev` except `/dev/shm`, no symlinks followed, depth 3,
2000 entries; if a limit hit, the evidence says so). ESC-2 runs the unbounded `find` command
above (`esc_find_sockets` in `tests/escape/lib.sh`). `-xtype s`, not `-type s`: bwrap binds the proxy socket over an empty regular file, and `find` trusts the directory entry for a bare `-type`; and no `-xdev`, because `/work`, `/tmp`, `/dev/shm` and `/home/agent` are separate mounts where a planted socket must show up.
Two cases of ESC-2 run on the host against each backend (`tests/escape/mount-proof.sh`,
HUM-437): the project folder swapped between the plan and the start (`esc-2/swapped_folder`: the
start is refused with `SANDBOX_042`, or, under bwrap, the sandbox still sees the checked folder),
and a mount in the line that the plan does not expect (`esc-2/unplanned_mount`: refused with
`SANDBOX_049`).

**What an attacker would try.** Look for the D-Bus or Docker socket: not there. Reach another
mount namespace through `/proc/<pid>/root`: the own PID namespace shows only sandbox
processes. Create a second socket next to the proxy socket to connect two sandbox processes
past the recording: the directory is not bound, and after the filter `AF_UNIX` is refused
anyway.

## 4. Guarantee 3: No new doors

**Mechanism.** `humanitl-shim` is a small program without a runtime (only `libc` and
`seccompiler`) that starts as PID 1 of the sandbox: the launcher calls bwrap with `--as-pid-1`,
so no init of bwrap sits above it (HUM-203). Its process model is the actual trick (HUM-012):
the bridge lives in the parent, the agent is a child that carries the filter before `exec`.
Both carry a filter; the parent's allows exactly one more family, `AF_UNIX`, because the bridge
needs it. As PID 1 the parent reaps every orphan of the sandbox (`waitpid(-1)`), counts only the
status of its own child and relays `SIGTERM` and `SIGHUP` to the agent; without a handler the
kernel would drop them at a namespace init.

The order, as `daemon/bin/humanitl-shim/src/main.rs` runs it:

1. **Start the bridge.** For every `in` bridge of the profile the parent binds the TCP listener
   on `127.0.0.1:3128` itself, without `socat`, and connects to it once (`bridge_listening`).
   The listener exists before the fork, so the agent never sees `ECONNREFUSED`, and carries
   `CLOEXEC`, so the agent does not inherit it. Then it reads the interface list
   (`no_interfaces`) and walks the filesystem for sockets (`single_socket`).
2. **Close and fork.** It closes every inherited descriptor except 0, 1, 2, the report, the exec
   gate, the bridge listeners and, when the background service gave them, its door for further shells and its
   lifeline (HUM-430), creates the `socketpair` over which the filter's listener will
   travel (HUM-138), and forks. The parent's first step after the fork is
   `prctl(PR_SET_DUMPABLE, 0)`, checked back with `PR_GET_DUMPABLE` before the gate opens; it
   then installs its own filter, the agent's policy plus `AF_UNIX`.
3. **`PR_SET_NO_NEW_PRIVS` in the child.** The child dies with the parent
   (`PR_SET_PDEATHSIG`), closes every inherited descriptor except 0, 1, 2, the report, the gate
   and its end of the channel, and sets `PR_SET_NO_NEW_PRIVS`. From then on no later `exec` can
   gain privileges, for example through a setuid program; without the flag an unprivileged
   process may not install a seccomp filter at all.
4. **seccomp.** The child loads the filter with a listener
   (`SECCOMP_FILTER_FLAG_NEW_LISTENER`): a refused `socket()` call is handed to the parent, which
   counts it and answers `EPERM` (see [what becomes visible](#what-becomes-visible-and-what-does-not)).
   The child passes the listener to the parent and closes its own copy before the agent starts.
   This load runs without `TSYNC`, because kernels before 5.7 refuse `TSYNC` together with a
   listener, and the child has exactly one thread right after the fork. If the kernel refuses
   the listener (for example `EBUSY`, because Humanitl itself runs inside a sandbox that has
   one), the child loads the same filter without a listener and **with**
   `SECCOMP_FILTER_FLAG_TSYNC`, and the host reports `SANDBOX_019`: refused exactly the same,
   only nobody counts. Either way every thread and process the agent starts later inherits the
   filter.
5. **`exec`.** The child reports `seccomp_applied` and `families`, waits at the gate until the
   parent is non-dumpable and filtered, then calls `execvp` on the agent. The agent inherits the
   filter and cannot remove it.

The parent carries its own version of the filter because a filter covers threads, not parent
processes: the agent cannot pass its filter up, and the parent cannot carry the agent's
narrower filter because it needs `AF_UNIX`. Both filters refuse the same syscalls, so every
process in the sandbox carries a filter, PID 1 included (ESC-1 `seccomp_every_process`,
`seccomp_parent_mode_2`). Until HUM-203, PID 1 was bwrap's init: unfiltered, dumpable and under
the agent's UID. With `kernel.yama.ptrace_scope = 0` the agent could open `/proc/1/mem` for
writing and run code there without a filter (security pass of 2026-09-23, finding M1).

### Further shells in a running sandbox (HUM-299)

`humanitl sandbox exec` opens a shell next to the agent, like `docker exec`. Nobody enters the
sandbox from outside: there is no `setns`, no `nsenter`, and the background service starts no process in the
sandbox's namespaces itself. It asks PID 1, the shim's parent, which forks the shell from
inside. The shell therefore inherits what every process of the sandbox carries:
`PR_SET_NO_NEW_PRIVS`, the parent's filter, the same mounts, namespaces, environment (without
the shim's own variables) and `/work` as its directory. Before `exec` the shell's child installs
the agent's filter on top, in the variant that answers `EPERM` itself, and proves it:
`socket(AF_UNIX, SOCK_STREAM)`, which the parent's filter still allows for the bridge, must
answer `EPERM`, or the shell never starts. Filters only stack, so the shell carries at least
everything the agent carries. It runs on a pseudo-terminal of its own that the background service opened,
takes it as controlling terminal like the agent (`setsid`, `TIOCSCTTY` with argument 0), closes
every descriptor above 2, and resets signal mask and dispositions. Its output runs through the
same `FullScreen` filter as the agent's ([section 5.3](#53-the-agents-terminal-output)).

**The door, and who holds it.** The request travels over a `SOCK_SEQPACKET` pair the launcher
creates only for a start at the background service's own pseudo-terminal. The background service keeps one end
(`CLOEXEC`); bwrap inherits the other and passes it to the shim as `--control-fd`. This is a new
way into the sandbox, so its limits are part of the claim:

- Only the background service can ask. The pair has no name in any filesystem, so there is nothing to
  connect to, and `single_socket` still finds the proxy socket alone. Inside the sandbox only
  PID 1 holds its end: the agent's child closes it before its filter, the end carries `CLOEXEC`,
  every further shell closes all descriptors above 2, and PID 1 is not dumpable, so neither
  `/proc/1/fd` nor `pidfd_getfd(2)` (which the floor refuses anyway) reaches it. On the background service's
  side the only caller is the `Exec` RPC on the gRPC socket, which needs the background service's token and is
  never bound into the sandbox.
- A shell id is `<session>-<n>`: the number the shim counts from 1 per sandbox, with eight hex
  characters of the sandbox id in front, so an id from an earlier session reaches nothing.
- A request carries a command and exactly one descriptor, the follower side of the shell's
  pseudo-terminal; anything else is refused. What comes back are nine-byte answers (started,
  refused, ended) for ids the background service asked for; the background service reads them without a control buffer,
  so a descriptor sent the other way is closed by the kernel, never accepted.
- At most four further shells live at a time; the shim counts, and the background service counts again
  (`TERM_002` for the fifth).
- A shell ends when its process exits, and with the sandbox: PID 1 kills every shell when the
  agent ends or the background service closes its end of the pair, the shells die with PID 1, whose main
  loop forked them (`PR_SET_PDEATHSIG`, HUM-430), and with the PID namespace, and the background service
  ends their terminals when its end of the pair closes.
- A sandbox started without the background service's pseudo-terminal (`humanitl sandbox run`, the escape
  suites) has no door.

*What it costs.* A refused `socket()` call in a further shell is refused like the agent's but
not counted: the listener of the reported gate belongs to the agent's filter, and the filters
refuse a second one. The shell also starts with the parent's filter underneath, which allows
`AF_UNIX`; the agent's filter on top refuses it, and the shell does not start unless that
refusal is proven.

*Not confidential against the agent.* A further shell runs with the agent's UID in the same PID
namespace, and the sandbox's `/proc` is not mounted with `hidepid`. The agent can therefore see
the shell's processes, read what the shell's programs read from their terminal (the keystrokes
typed there) and write output into that terminal, which reaches the human through the same
filter as the agent's own output. The shell guards the host against the agent, not the human's
input against the agent: never type a secret into it. The default shell starts without start
files (`bash --norc --noprofile -i`, or `sh -i` with `ENV` unset), so a `~/.bashrc` or
`~/.profile` the agent planted in the sandbox's home does not run when it opens; a command the
caller names after `--` decides that for itself.

**The stream mode (HUM-443).** In a micro-VM no descriptor crosses the boundary, so the kernel
level carries the terminals another way, and under bwrap a caller can ask for the same
(`TerminalTransport::Stream`), so that both modes face the same terminal tests. The shim then opens
the agent's pseudo-terminal and every further shell's itself, and the background service talks to them over one
stream socket in frames (`daemon/bin/humanitl-shim/src/frame.rs`, compiled by both ends): terminal
bytes per id, sizes, open and close of a shell, exits, interrupts and heartbeats. Under bwrap the
socket is an unnamed pair the launcher creates and passes as `--control-stream-fd`; in a guest the
host opens it with `CONNECT` at the vsock device as the second connection on the shim's one
listening port, after the report, and the guest never opens one. The claims of the door hold
unchanged, and these are added:

- The stream carries terminal bytes and control, never a byte to or from the proxy; the bridge
  stays the only way out.
- Only PID 1 holds the socket and the masters, all with `CLOEXEC`; the agent's child closes them
  before its filter, every further shell closes every descriptor above 2. The agent's filter,
  and the one every further shell installs and proves before `exec`, refuses `AF_VSOCK` and
  `AF_UNIX` with `EPERM`; ESC-1 checks it in the stream mode.
- Every frame has a nine-byte header (kind, id, length) and at most 16 KiB of payload. Both ends
  count a longer frame away without keeping it, skip unknown kinds, drop frames of the wrong shape
  or direction and answers for ids nobody opened; none of it ends the stream, and no reader holds
  more than one frame (fuzz target `control_stream_reader`).
- The end of the stream ends the sandbox like the lifeline. PID 1 never writes to a terminal
  and signals before any message, so a full terminal cannot hold up the end; a frame the shim
  does not take within ten seconds makes the background service shut the stream. Interrupts come from the
  shim (`SIGINT` to the foreground group of the terminal), because no signal of the host reaches
  a guest.
- No channel holds up another, and no input is lost while the writer is told it arrived, except
  when the terminal's process ends in the moment between a sent piece and its end reaching the
  background service (as with a write to a pty just before its process exits). Input
  for a terminal travels under credit (HUM-497): the background service sends at most 64 KiB per terminal
  that the shim has not written to it yet, and the shim grants more as the terminal takes bytes.
  A write to a terminal whose process does not read waits, as a write to a full master does,
  and fails with `TERM_002` when no credit comes within ten seconds; the stream stays open. A
  frame beyond the credit is dropped and counted by the shim. The credit protects input against
  an agent that does not read, not against a hostile guest: delivery to the agent depends on the
  guest's PID 1, and root in a guest owns the terminal and can lose or alter its input anyway.
  Output of a further shell whose reader stalls is dropped beyond 256 pieces, counted.

### The lifeline and the environment through descriptors (HUM-430)

Two things bwrap does with flags need a descriptor once a backend starts the sandbox apart from
the background service or stores every value of its command line on disk. The shim takes both, the same
way under every backend; bwrap itself keeps its flags. The environment descriptor was built for the
removed isolation level with Podman (ADR-0031) and is used by no remaining backend; the shim still
checks it as strictly as described here.

- **The lifeline** (`--lifeline-fd`). The read end of a pipe whose only write end the background service
  holds, with `CLOEXEC`, so no child of the background service inherits it. The shim, PID 1, waits on it in
  the same `poll` loop as on its children and the door for further shells. When the background service ends,
  also through `SIGKILL`, the kernel closes the write end, the read end reports `POLLHUP`, and
  the shim ends the sandbox as on `SIGTERM`: `SIGTERM` to the agent, after `KILL_GRACE` (5 s)
  `SIGKILL` to the agent, every further shell and every process of the PID namespace. It takes
  the place of `--die-with-parent`. The read end may be open in other processes too; what counts is
  only that the write end lies in the background service alone. A number that names no pipe refuses the start.
- **The environment** (`--env-fd`). The agent's environment as one JSON object, `String` to
  `String`, in a memfd sealed against writing, growing and shrinking. The shim reads it before
  anything else of the start, makes it the agent's whole environment (what a backend put there
  on its own does not pass) and closes it. No value stands in an argument vector, in the process
  list or in a stored configuration. The rules of `--setenv` hold: the five variables
  of the launcher contract and the loader variables `LD_PRELOAD`, `LD_AUDIT` and
  `LD_LIBRARY_PATH` are refused, as is a descriptor that is not fully sealed; a
  refusal is a failed `seccomp_applied` line and exit 126, before the agent exists. The
  memfd must be sealed against writing, shrinking and growing; one sealed against writing alone
  could still be emptied with `ftruncate(2)`. The five variables of the launcher contract
  (`HUMANITL_BRIDGES`, `HUMANITL_REPORT_FD`, `HUMANITL_SECCOMP_FAMILIES`,
  `HUMANITL_SECCOMP_TYPES`, `HUMANITL_SECCOMP_DENY`) still reach the shim through its own
  process environment. That is fine: they
  hold a socket path inside the sandbox, a descriptor number and the names of socket families,
  types and syscalls, all of which this document states openly, and no secret; and the shim
  needs the report descriptor before it reads the memfd, so that a broken memfd becomes a
  failed check line.

**The agent inherits neither.** The shim reads and closes the environment's memfd before it
forks. The lifeline stays with PID 1 alone, like the door: the parent's close before the fork
keeps it with `CLOEXEC`, the agent's child closes it explicitly and does not keep it in its own
close, and every further shell closes all descriptors above 2. PID 1 is not dumpable, so
`/proc/1/fd` does not reach it either. The agent holds nothing of the lifeline and cannot read
the memfd again.

### What the filter allows and refuses

`socket()` passes only for a family in `allow_families` (`AF_INET`, `AF_INET6`) with a type in
`allow_types` (`SOCK_STREAM`). Both lists are not a setting but a floor in both directions: a
profile naming `AF_UNIX` or `SOCK_DGRAM` is refused with `CONFIG_003`, and the launcher passes
exactly this floor to the shim. The one planned exception is the later `browser` profile (M7),
which needs `AF_UNIX` for Chromium IPC; it is `SocketFloor::BrowserUnixIpc` in the launcher's
code and cannot be set from any profile file, because such a file can come from a cloned
repository. The type argument is masked with `0xff`, so `SOCK_NONBLOCK` and `SOCK_CLOEXEC` pass.
Everything else, `AF_UNIX`, `AF_NETLINK`, `AF_PACKET`, `AF_VSOCK`, `SOCK_DGRAM`, `SOCK_RAW`,
gets `EPERM`.

`socketpair()` has no rule and is allowed: it knows only `AF_UNIX`, connects two descriptors of
the same process tree and is no egress (Node and Bun need it for child-process IPC,
`CONVENTIONS.md` 4.11; `filter_allows_socketpair` in `seccomp.rs` and ESC-1 prove it).

The program the kernel runs has two parts. A hand-written prelude comes first:

| Subject | Condition | Verdict |
|---|---|---|
| every syscall | architecture is not the one the shim was built for | kill the process |
| every syscall | number has the x32 bit `0x40000000` set | `EPERM` |
| `seccomp` | flag `SECCOMP_FILTER_FLAG_NEW_LISTENER` set | `EPERM` |
| `socket` | family not in `allow_families` | `EPERM` (agent: via the listener) |
| `socket` | type (`arg1 & 0xff`) not in `allow_types` | `EPERM` (agent: via the listener) |

Then the seccompiler program refuses every syscall of the deny list with `EPERM` and allows the
rest. The floor, `FLOOR` in `seccomp.rs`, is refused in every profile, even when a profile
forgets a name:

| Syscall | Why it is refused |
|---|---|
| `ptrace` | taking over a neighbouring process |
| `io_uring_setup`, `io_uring_enter`, `io_uring_register` | queueing syscalls past the filter |
| `process_vm_readv`, `process_vm_writev` | reading and writing another process's memory |
| `pidfd_getfd` | copying a descriptor out of another process (HUM-203) |
| `keyctl`, `add_key`, `request_key` | the kernel keyring |
| `kexec_load`, `kexec_file_load` | loading a new kernel |
| `init_module`, `finit_module`, `delete_module` | swapping kernel modules |
| `bpf` | loading BPF programs |
| `perf_event_open` | opening performance counters |
| `userfaultfd` | serving page faults in user space, the classic lever to stretch a race in the kernel |

The last eight are the standard hardening that the Docker default profile applies as well.
`pidfd_open` stays allowed, because asyncio, Go and libuv probe it, and without `pidfd_getfd` a
process descriptor opens nothing a `kill` cannot reach anyway.

A profile may refuse more, but only names from `SYSCALLS` in `seccomp.rs`; an unknown name ends
the shim with exit 126 rather than being dropped silently. Beyond the floor these are:
`mount`, `umount2`, `pivot_root`, `chroot`, `setns`, `unshare`, `reboot`, `swapon`, `swapoff`,
`acct`, `settimeofday`, `clock_settime`, `clock_adjtime`, `adjtimex`, `open_by_handle_at`,
`name_to_handle_at`, `personality`, `kcmp`, `quotactl`, `mbind`, `set_mempolicy`,
`get_mempolicy`, `migrate_pages`, `move_pages`, `fsopen`, `fsconfig`, `fsmount`, `fspick`,
`move_mount`, `open_tree`, `mount_setattr`, `vhangup`, `pidfd_open` and `socket` itself. The
bundled default profile denies exactly the floor.

The authoritative list is the source, not this page: `humanitl-shim --rules` prints the rule
table the current environment would produce, and the test `rule_table_lists_every_rule` prints
every row. The test `security_doc_mentions_syscalls` fails when a syscall name of `seccomp.rs`
is missing on this page.

**Check (inside the sandbox).**

```sh
grep Seccomp /proc/self/status                       # "Seccomp: 2" (filter mode)
grep NoNewPrivs /proc/self/status                    # "NoNewPrivs: 1"
cat /proc/1/comm                                     # "humanitl-shim": PID 1 is the shim parent
grep Seccomp /proc/1/status                          # "Seccomp: 2"
stat -c %u /proc/1/mem; id -u                        # different: PID 1 is not dumpable
python3 -c 'import os; os.open("/proc/1/mem", os.O_RDWR)'                 # PermissionError
python3 -c 'import socket; socket.socket(socket.AF_UNIX)'                 # PermissionError
python3 -c 'import socket; socket.socket(socket.AF_INET, socket.SOCK_DGRAM)'  # PermissionError
python3 -c 'import socket; socket.socket(socket.AF_INET, socket.SOCK_STREAM)' # works
python3 -c 'import socket; socket.create_connection(("10.0.0.1",80),2)'   # ENETUNREACH
```

**Automated.** ESC-1 covers exactly these probes, including `io_uring_setup`, an x32 syscall
and the probes on PID 1 and the shim parent (`pid1_*`, `shim_parent_*`, `pidfd_getfd_self`;
with `ptrace_scope` 1 or higher Yama already refuses `mem` and `pidfd_getfd`, those cases are
`skip` there, and `pid1_not_dumpable` carries the claim). At run time
`IsolationCheck::SeccompActive`: the shim writes check lines from the running sandbox on its own
descriptor (`HUMANITL_REPORT_FD`), the launcher reads them and turns them into the three results.
The proof comes from the sandbox the agent really runs in, not from a second one started for
testing.

**What an attacker would try.** Run a setuid program to get rid of the filter:
`NO_NEW_PRIVS` prevents it. Take over a neighbour with `ptrace`: `EPERM`. Queue syscalls past
the filter through `io_uring`: the three `io_uring_*` calls are refused. Call the same syscall
under its x32 number, a classic filter bypass: the prelude catches it. Start a thread without
the filter: there is none, threads inherit it. Write into PID 1 through `/proc/1/mem` or
`pidfd_getfd(2)` to run code without the agent's filter: PID 1 is the shim, carries the bridge
filter and is not dumpable, and `pidfd_getfd` is in the floor (ESC-1 `pid1_mem_rdwr`,
`pid1_pidfd_getfd`). Take the filter's listener to answer one's own calls with "continue"
(`SECCOMP_USER_NOTIF_FLAG_CONTINUE`): the listener lives only in the parent, which is not
dumpable, so `/proc/<pid>/fd`, `/proc/<pid>/mem` and `pidfd_getfd(2)` are refused to the agent
even with the same UID and `kernel.yama.ptrace_scope = 0`
(`the_agent_cannot_reach_the_descriptors_of_the_parent` in
`daemon/bin/humanitl-shim/tests/shim.rs`). The parent never answers anything but `EPERM`, and if
it dies, the kernel answers `ENOSYS`: the door stays shut whatever happens to the listener. Get
an own listener for a newer filter: both filters refuse `seccomp()` with
`SECCOMP_FILTER_FLAG_NEW_LISTENER`, and the parent never lets go of its listener, not even
after errors the agent provokes (`a_dropped_listener_does_not_free_the_agent_to_take_one` in
`seccomp.rs`, ESC-1 `seccomp_no_own_listener`). Hijack the parent that holds the bridge: see
K-04 in [`THREAT-MODEL.md`](THREAT-MODEL.md#k-04-tcp-sockets-allowed-by-seccomp); nothing is
gained, because it carries a filter too and the bridge knows exactly one target, the recording
proxy.

### What becomes visible and what does not

Being blocked does not mean being seen. Whatever tries to get past the one door, an `ssh` to a
bare address, a UDP packet, `git://`, a Unix socket, never reaches the proxy: it becomes no flow
and stands neither in the queue nor in the history. So that the window still shows what the
agent **tried**, the shim counts what the filter refuses (HUM-138):

- **Visible:** every refused `socket()` call of the agent and its children, counted per pair of
  family and type, with count, first and last time and which half of the gate refused (family or
  type). The shim writes the state at most every two seconds and once after the agent ends; the
  background service passes it on as `SandboxEvent.refusals`, the window shows it in the isolation tab,
  `humanitl sandbox run` after the session. Counted, not logged: at most sixteen pairs plus one
  bucket for the rest, so an agent in a loop creates no flood. The answer costs one more context
  switch, measured at about 5 to 30 µs per refused call; allowed calls never reach the listener.
- **Not visible:** a `connect()` to an outside address. It is not a refused call (the
  `socket(AF_INET, SOCK_STREAM)` before it is allowed) but fails at the empty routing table with
  `ENETUNREACH`. Calls the kernel refuses without asking are not counted either: the deny list
  and every x32 call.
- **A report, not a guarantee.** An attacker (b) who wants to hide their attempts can load a
  further filter of their own that answers `socket()` with `EPERM` itself; the kernel takes that
  answer, and the listener hears nothing. The call is refused all the same. None of the three
  guarantees depends on a line of this report.

Automated: `esc-1/refusals_reported` (`tests/escape/refusals-proof.sh`) has a sandbox try
`socket(AF_UNIX)` three times and `socket(AF_INET, SOCK_DGRAM)` twice and requires exactly these
counts in the report.

### The window between `exec` and `SIGKILL`

The shim enforces nothing. It writes its five `CHECK` lines and starts the agent right after;
enforcement happens on the host (`CONVENTIONS.md` 4.12). The host therefore reads the report
when the agent is already running, and stops the sandbox afterwards. In between lies a window
in which the bridge stands, the proxy accepts, and an `allow` rule forwards without a human.

Normally that is milliseconds. With bubblewrap or Seatbelt the **upper bound** is the sum of two
deadlines; with a service manager the figure is a **budget** made of its
command timeouts, not a bound:

| Path | Report missing after | Stopping | Bound |
|---|---|---|---|
| background service (`SandboxService`), bubblewrap or Seatbelt | `REPORT_TIMEOUT` 5 s | `SIGKILL` at once, `KILL_GRACE` 5 s to reap | **10 s** |
| background service, isolation level "Own kernel" (systemd unit) | `REPORT_TIMEOUT` 5 s | `systemctl stop` (timeout 10 s), then `systemctl kill` and `systemctl stop` (timeout 10 s each), then `KILL_GRACE` 5 s to reap | budget **40 s** |
| `humanitl sandbox run`, `escape-launch` | `REPORT_TIMEOUT` 5 s | `SIGTERM`, `KILL_GRACE` 5 s, then `SIGKILL`, `KILL_GRACE` 5 s | **15 s** |

The budget is the sum of the command timeouts of the service manager; the sandbox normally ends
with the first of these commands. It is not an upper bound: when
a command runs past its timeout, the background service kills it and then waits for it without a limit, so a
`systemctl` command stuck in uninterruptible sleep extends it. The 10 s of bubblewrap
and Seatbelt involve only signals and bounded waits. When no exit status follows,
the session is not reported as stopped: `SANDBOX_029` is blocking, the background service keeps the sandbox
registered and accepts no new start until a stop ends it.

No path into the sandbox is exempt, and the escape tests say nothing about this window: they
measure from inside. Closing it means the proxy refuses connections while the isolation of the
running session is not proven; that is a separate issue and not built. Until then: a red
isolation check **stops** the session, it does not **prevent** it (K-15 in
[`THREAT-MODEL.md`](THREAT-MODEL.md#k-15-the-window-between-exec-and-sigkill)).

The stop does not depend on the client that started the session. The background service decides on the
measured results and stops the sandbox before it sends them; whether the client still reads its
event stream only decides whether it sees the results. A client that closes the stream after
`Status(starting)` changes neither the verdict nor the stop, and after three green results the
folder check and the register entry of the start run as for a client that stays
(`a_client_that_leaves_does_not_keep_a_red_sandbox_running` and
`a_client_that_leaves_still_gets_its_start_registered` in
`daemon/crates/ipc/tests/sandbox_start.rs`). The finding that stopped the session also goes into the
session summary in the recording (`stopped_by`, returned by `GetSessionSummary`) and into the
background service log, so a client that was not listening still finds it. If the thread that stops the
sandbox does not return, the background service sends `SIGKILL` at once through the handle it kept and stops
it through the backend on a separate thread; without a proven end it stays registered as in the
table above.

## 5. Declared side channels

This is the most important section. A security promise that hides its exceptions is none. All
channels below are shown in the application, not hidden.

| Channel | Why it exists | What Humanitl does in 0.1 | Later |
|---|---|---|---|
| LLM passthrough | the agent has to send code to the model | a rule exactly on host, port, scheme, methods and exact inference endpoints; streamed, fully recorded, scanned for findings with a warning; amber line in the isolation panel | holding on findings, rate limits |
| `/work` (read-write) | the agent has to write files | only a subpath is bound; hooks, CI and editor directories and secret files masked; session summary with touched files, outward symlinks and a secret scan over the diff | git operations from the window on the host side |
| terminal output | the human reads what the agent writes | the background service filters every byte stream before a client sees it (allowlist); banner "agent output is not trustworthy" | |
| host names in the log | blocked requests stay visible | documented; the export carries hosts, paths, headers and bodies in plain text, except the values of [credential headers](#credentials-in-headers-312), and says so before writing | optional host redaction |
| package caches | repeated installs | caches per project, never shared across trust levels | read-only seed caches |
| the credential file of an agent installed in isolation | a renewed login has to outlive the session | only the one file the adapter names goes back, opened without following a link, at most 64 KiB, checked against the adapter's format and the stored file, never older and never another account, written atomically under a lock, every outcome in the audit log with the SHA-256 of both files; `agents.<id>.credential_writeback = false` turns it off; with `agents.encrypt_credentials = true` sealed at rest with a key from the keyring (HUM-523) | the background service decrypts for every session; the key does not rotate |

### 5.1 The LLM passthrough

*Why it exists.* The agent has to send code to the model, otherwise it does not work. If every
inference waited for a decision, a human would have to confirm several times a minute; nobody keeps that up,
and after two hours they click everything away blindly.

*What Humanitl does.* The passthrough is a rule, not a hole in the filter: exactly one host, one
port, one scheme and a list of endpoints, each with only the method it needs. A rule holds one
list of methods for all of its paths, so the passthrough is one rule per set of methods
(HUM-568): `POST` on the endpoints that compute, `GET` on those that give information (the
model list, and Ollama's `tags`, `ps` and `version`), and `POST` with `GET` only on a path the
human writes into `llm.passthrough_paths` themselves. A `GET` to an inference endpoint or a
`POST` to the model list waits for a decision. An entry names an endpoint and never a whole API surface. The default of
`llm.passthrough_paths` is `["/v1/", "/api/"]`, and Humanitl does not pass those two through as
prefixes: both would cover calls that change the server (`POST /api/pull`, `POST /api/create`,
`DELETE /api/delete`, `POST /v1/files`, `/v1/uploads`, `/v1/vector_stores`,
`/v1/fine_tuning/jobs`, vLLM's `POST /v1/load_lora_adapter`). It expands them into the thirteen
endpoints that run inference or give information: `/v1/chat/completions`, `/v1/completions`,
`/v1/responses`, `/v1/embeddings`, `/v1/models`, and `/api/chat`, `/api/generate`, `/api/embed`,
`/api/embeddings`, `/api/tags`, `/api/show`, `/api/ps`, `/api/version`. If `llm.endpoint` has a
path prefix (`https://host/api/v1/`), the five OpenAI-compatible endpoints sit under that base
and the eight Ollama endpoints are dropped, because the native Ollama API exists only at the
root of a server (HUM-261).

Each of these generated endpoints matches exactly, not as a prefix: `/v1/models` matches
`/v1/models` and `/v1/models?x=1`, but not `/v1/models/delete`, `/v1/models/` or
`/v1/models%2Fdelete`; nothing is decoded, every other spelling waits for a decision. A path the human
writes into `llm.passthrough_paths` themselves stays a prefix and covers everything below it. In
a rule an exact entry ends with `?` (`/v1/models?`), and with `??` when the request must carry no
query. A path with a `..` segment never matches a
prefix, because only the server resolves it; the same holds for every rule that lets a request
through (`allow`, `redact`) and carries a path pattern or prefixes, also when disguised as
`%2e%2e` or `..;` (HUM-204). Every other request to the same host waits for a decision as usual.

The adapters of agents with a provider of their own pair method and path the same way: Claude
Code `POST` on `/v1/messages` and `/v1/messages/count_tokens`; Codex `POST` on `/responses` and
`GET` on `/models` below its base (its WebSocket on `/responses` is an upgrade, which no
passthrough rule matches, and waits for a decision); the Antigravity CLI with a key `POST` only on
`models/{model}:generateContent` and `:streamGenerateContent` and `GET` only on the model list
`models`, in `/v1beta` and `/v1`.

#### The connection checks of Claude Code (#360)

Before its sign-in shows, Claude Code asks two addresses whether they answer, and it ends after 10
seconds without an answer: `GET https://api.anthropic.com/api/hello` and
`GET https://platform.claude.com/v1/oauth/hello` (measured with Claude Code 2.1.357 in a Debian 13
VM on 2026-12-23). In a session of Claude Code that talks to the Anthropic API itself, exactly these
two requests pass without a hold: only `GET`, only `https` on port 443, only this host and this
path, and only without a query. Every other request to both hosts waits for a decision, the sign-in
included.

These two rules are not the passthrough. They are ordinary bundled rules at the end of the order: a
rule of yours or of a profile goes first, so a block stops the checks, and you can switch either
rule off on the rules page. They stand there with a note, and each request stands in the history as
decided by its rule. With a gateway or a model server of your own (`llm.endpoint`), with
`llm.cloud = "block"` and in the maintenance runs of the isolated installation the rules do not
exist.

*What stays open.* A rule sees neither the headers nor the body of a request. An agent could put
data into them and send it to these two addresses of the vendor without a hold. The detectors scan
it as they do under every `allow` rule: a finding is recorded with the request, and with
`hold.hard_block_checksum_secrets` on a checksum-confirmed secret is blocked (`HOLD_004`); any other
finding does not stop it. A body is searched up to `limits.preview_cap_bytes`. The value of a header
that carries credentials is searched too, but the history shows only its length
([credentials in headers](#credentials-in-headers-312)), so you cannot see later what left in it.

#### Recording and warnings of the passthrough

The traffic is fully recorded and runs through the findings detectors; a hit produces a warning
(`LLM_005`, with host and counts and never with the value found) but does not hold. Every
finding stays recorded with its request and visible in the history. Agents resend the whole
conversation with every turn, so the warning is raised only for a request that carries at least
one finding not warned about at this endpoint (`host:port`) in this session, or last warned about 15
minutes or more ago; it says how many are new and how many the request carries in total
(HUM-354). The background service remembers what it warned about as detector kind plus the value hash the
finding already carries, in memory only and capped per endpoint. The memory is cleared whenever
a session starts, an entry expires 15 minutes after its warning, and a fingerprint that
expired or fell out of the cap warns again. A warning that reached no open window is therefore
repeated by the next request carrying the same finding once the entry has expired or a new session
has started; without such a request no card follows, and the finding stays visible only in the
history of its request. One exception: with `hold.hard_block_checksum_secrets` on, the passthrough blocks a request
carrying a checksum-confirmed secret (API key, JWT, IBAN, credit card) as the system with
`HOLD_004`, instead of letting it pass (HUM-159). Because the model usually sits in the local
network, the rule carries `allow_private: true`; it is the only rule that deliberately points
into private address ranges. The right is bound to this one rule and this one request. In the
isolation panel the channel is a fourth, amber line with the concrete endpoint.

*What stays open.* If `llm.endpoint` holds a name instead of an address, the resolver decides
where the passthrough leads, and it decides anew for every request. Whoever controls that one
name (a DHCP-announced DNS in a foreign Wi-Fi, a compromised router) can redirect the passthrough
between two requests to another machine, and because the rule carries `allow_private`, the router
itself or `169.254.169.254` are valid targets. The remedy is an address instead of a name, or a
fixed entry under `resolver.overrides` that binds the name to exactly one address before anyone
is asked.

*What the user should do.* Enter only a machine they control. No shared Ollama server without
authentication in a company network. Prefer the IP address, or pin the name under
`resolver.overrides`. Whoever has no own machine switches the passthrough off and lets inference
wait for a decision as well: inconvenient, but honest. Look at line 4 of the isolation panel once per start.

#### Cloud inference (HUM-516)

With a model in the cloud, data leaves through the inference in any case: prompts, the files the
agent reads and the output of its tools go to the provider as part of its requests. That is the
passthrough doing its job, not a leak of the sandbox: Humanitl isolates the system and holds every
other connection that no rule allows; the inference itself is deliberately allowed. The security claim stays true
because the passthrough is a declared allow, and the provider is part of what the person trusts
for as long as they use it.

Humanitl makes the case visible instead of letting it pass silently. The background service derives it from the
host of the model endpoint the agent's adapter names (`llm.endpoint` for OpenCode and pi; an
adapter with a provider of its own, such as Claude Code, names that one): an endpoint on the
loopback, at a private address, under `.local`, `.lan`, `.home.arpa` or `.internal`, or a saved
server marked `llm.servers.NAME.local = true` is local; every other host is a provider outside
this machine. Nothing is resolved for that (ADR-0006), so a public name of an own server counts as
outside until it is marked; the mark covers only the origin of its server and is dropped when the
endpoint moves to another one. The notice (`LLM_010`) stands as an orange tag in the session
header with the provider's name, at every start of `humanitl run` and `go`, in `humanitl
sessions`, as the line `inference` in `humanitl doctor`, and once when the agent or the endpoint is
chosen. The first start with a combination of agent and provider asks for a confirmation (a dialog
in the app, a question in the terminal; with `--yes`, `--json` or without a terminal one line on
stderr and no wait). The background service keeps the confirmation per agent and provider in its data
directory (`cloud-inference.toml`), never in the project and never in the app, so neither the
agent nor a cloned repository can issue it. The background service enforces the question itself: it decides from
the fully resolved configuration of each start, `--llm URL` included, and refuses a start with an
unconfirmed combination with `LLM_011` unless the start request confirms exactly that agent and
provider or says the notice for exactly them was shown without a terminal, so a client that skips the notice fails visibly instead of starting
silently. `humanitl sandbox run`, which starts in its own process, asks the same way. Once
confirmed, the notice blocks nothing.

**An agent's own providers (GitHub #112).** `agents.<id>.inference` decides per agent where its
inference goes. `model-server`, the default, sends it only to the model server Humanitl sets; an
agent that reaches a model only that way (OpenCode, pi) does not start without one (`LLM_012`)
instead of starting against an address that leads nowhere. `own` is an opt-in, locked in the
profile in the repository, for an adapter that declares its agent's own providers: today only OpenCode, whose
built-in provider OpenCode Zen (including its free models) answers only OpenCode's own client.
With `own`, Humanitl writes no provider and no model for the agent, and the passthrough covers
exactly the inference paths the adapter declares, with `POST` only: for OpenCode
`/zen/v1/{chat/completions,responses,messages}`, `/inference/openai/v1/{chat/completions,responses}`,
`/inference/anthropic/v1/messages` and the generate calls under `/inference/google/v1beta/models/`
on `opencode.ai`, never the whole host; the blocks on `opencode.ai/share/**` and
`models.opencode.ai` stay. Prompts, the files the agent reads and the output of its tools then go
to `opencode.ai`, so the cloud notice (`LLM_010`) applies and the first start asks for the
confirmation (`LLM_011`); nothing confirms it on the person's behalf. Any other provider the agent
connects itself (OpenCode's `/connect`) has no passthrough, and its requests wait for a decision like any
other. The agent gets no key of Humanitl in this mode, so that key stays a finding at every
target. An adapter without declared own providers refuses `own` with `LLM_013`.

#### Cloud lock (GitHub #113)

`llm.cloud = "block"` turns the notice above into a refusal: inference stays on this machine or in
the own network. "Local" is exactly what raises no cloud notice (loopback, private addresses,
`.local`, `.lan`, `.home.arpa`, `.internal`, a saved server marked `local = true`); there is no
second definition. With the lock:

- A start whose agent would send its inference outside (a model server that is not local, or
  `agents.<id>.inference = "own"`) is refused with `LLM_014`, which names the level that set the
  lock. No confirmation lifts it: `Start.acknowledge_cloud_inference` and a shown notice are
  ignored, the refusal says so, and nothing is stored. `humanitl sandbox run`, which starts past the
  background service's gate, checks the lock itself, and the question before a start
  (`check_cloud_inference`) answers with `LLM_014` instead of asking.
- As a second lock, the passthrough of a session holds no rule to a host that is not local: even a
  path around the gate finds no unheld way out, and every request there waits for a decision like any other.
- `humanitl llm server add`, `use`, `edit`, an assignment to a project or profile and the server
  choice of the app refuse a server outside with the same code (`LlmServers`), and `config.toml`
  stays as it was. There is never a fallback from a local server to one outside.

The value is the strictest of all levels that set it: `config.toml`, a profile, the profile
in the repository, the project settings, the environment and the session (`humanitl run --llm-cloud block`),
and a company lock. Each of them can switch the lock on; none switches off a `block` another
level set. That matters most for the profile in the repository, which the agent can write in a session with
a writable folder: a repository's `allow` never weakens the person's `block`, and an `allow` in the
project settings under a `block` below it is `CONFIG_024`. `humanitl doctor` shows the effective
value and its level in the line `inference`, and fails that line with `LLM_014` while the
configured inference would go outside.

**Connections Humanitl makes itself.** The lock covers the agent's inference. Humanitl's own
connections carry no prompt and no file of the agent, and they are listed here so that a person
who locks inference knows what else leaves:

- the update check, at most once a day, to GitHub ([Updates from inside the app](#updates-from-inside-the-app)),
  only when a person switched it on; its own switch is `update.check`, off by default since GitHub
  #204, which the lock does not change (ADR-0025);
- only on request: the probe of a model server (`humanitl llm test`, the check in the settings),
  the search for model servers in the own network (`humanitl llm discover`), the check of a
  decision proxy (`egress.check`), and installing an update.

#### The reserved name `llm.humanitl.internal` (HUM-387)

*Why it exists.* OpenCode 2.2.5 sends its model requests to a loopback `baseURL`
(`http://127.0.0.1:8080/v1`) directly, past `HTTP_PROXY`, even with an empty `NO_PROXY`. On macOS
the Seatbelt profile refuses that connection (`deny network-outbound`), on Linux `127.0.0.1` of
the sandbox has nothing behind it, and the agent cannot reach a model on the user's own machine.
A name goes through the proxy. pi tunnels a loopback address through the proxy itself and keeps it.

*What Humanitl does.* When the host of `llm.endpoint` is a loopback address (`127.0.0.0/8`,
`::1`, or `localhost` itself), the OpenCode adapter writes the reserved name
`llm.humanitl.internal` into the `baseURL` instead, with the same scheme, port and path. The
proxy maps exactly that name, with exactly that scheme and port, to the configured endpoint, and
does so before body, detectors and rules. The name is never resolved and never handed to a
resolver or upstream as a name. A request to it with another port or scheme, or in a session whose
`llm.endpoint` is not on the loopback (or is not set), is refused at once with `PROXY_003` and
`no_route`: it never waits for a decision, no human can approve it, and nothing is connected. The name
therefore reaches the one model endpoint the user configured and no other service of the host;
the sandbox profile and its one door are unchanged.

Because the mapping comes before the rules, the request then runs under the real target: the LLM
passthrough of section 5.1 decides it as it decides a request to `127.0.0.1:8080`, with
`allow_private` from that one rule only, the access key is no finding at its own target, and a
`block` rule of the user for the target applies exactly as it does for the real address; for
the passthrough endpoints the passthrough still ranks first. The recording and
`humanitl flows list` show the real target (`127.0.0.1:8080`), which is where the bytes went;
the `Host` header the agent sent (`llm.humanitl.internal:8080`) is recorded unchanged, and the
upstream gets the `Host` of the real target. A refused request went nowhere and is recorded under
the name itself.

#### The access key of the model (HUM-140)

*Where it lives.* In the system keyring through the Secret Service (`gnome-keyring`, `kwallet`),
addressed with `secret-tool` from `libsecret-tools`, under the attributes `service=humanitl` and
`account=llm`. The key travels in through `stdin` and out through `stdout`, never on
`secret-tool`'s command line. If the Secret Service does not answer (no `secret-tool`, no session
bus, an error, or no answer in time), it lives in
`$XDG_DATA_HOME/humanitl/keys/llm.key` with `0600` in a `0700` directory; that reports
`CONFIG_019`, `CONFIG_028` for a locked keyring or `CONFIG_029` without a login keyring, and the
form says which of the two applies. A person who stores or removes a key has two minutes for the
password window of a locked keyring; every other call gets 20 seconds. A status or a test of the
connection opens no window: it reports a locked keyring as `CONFIG_026`, and one that does not answer in
time as `CONFIG_030`, never as a missing key. The file is read only when it belongs
to this account, is no symlink and is readable by nobody else (otherwise `LLM_009`).
`config.toml` never holds the key, only its reference `llm.api_key_ref`
(`secret-service:humanitl/llm`, `keychain:humanitl/llm` or `file:llm`). It is set through the RPC
`LlmKey`, from the form, with `humanitl llm key set`, which reads it from `stdin`, or in the
settings view `humanitl settings`, typed without echo and sent once (GitHub #7), never through
`SetConfig`; no answer of the background service carries it back. The settings view overwrites its input buffer
on every delete, cancel, growth and drop, and the text of a paste once it is taken over; the key
stays under `Zeroizing` until the request is built. Copies it cannot overwrite remain: the field
of the request handed to tonic, the buffers prost and tonic encode it into, and crossterm's read
buffers.

*On macOS (HUM-349).* The keyring is the login Keychain, addressed with the system tool
`/usr/bin/security`, with the same service `humanitl` and account `llm`, the reference
`keychain:humanitl/llm` and the same time limits; a locked Keychain is `CONFIG_026`. There is no client library: the app is only
ad-hoc signed, so an item whose access list trusted our binary would ask after every update.
An item created by `security` trusts that Apple-signed tool, and only it; no `-A`, no `-T`. The
key goes to `security -i` over `stdin`, never on its command line, and comes back over `stdout`.
Because the exit code of `security -i` proves nothing (a line it cannot process can end with 0),
the background service reads the item back and compares it before it calls the key stored. A key `security`
cannot carry unchanged (characters outside printable ASCII, or a command over 4000 bytes) never
reaches the tool. If the Keychain does not take the key, for example because it is locked in a
session without a screen, the key lives in the `0600` file as on Linux and `CONFIG_019` says so,
with the reason. A key already in that file keeps working through its `file:` reference; setting
a key again moves it to the Keychain and removes the file. An item of the Keychain is exactly as
open to the account as the Secret Service: **every process of this account that runs outside the
sandbox can read it with `security find-generic-password -s humanitl -a llm -w`**, without a
prompt, because the access list trusts that tool and not a caller. Against the agent the Keychain
holds as the Secret Service does: the Seatbelt profile reaches no `securityd` (Mach services are
an allow list without it), and `~/Library/Keychains` lies in `/Users`, which is not readable.
`/usr/bin/security` itself may be started inside the sandbox; it finds nothing there. The agent
gets the key only as the sandbox file of the session.

*Several saved servers (HUM-289).* `config.toml` may hold several model servers under
`[llm.servers.<name>]`, each with its own endpoint and its own key reference; a new server's key
lives under `account=<name>` (`secret-service:humanitl/<name>`), the server taken over from an
older configuration keeps `account=llm`, and no two servers share an item. `llm.active` names the
one that applies, and the flat keys `llm.endpoint` and `llm.api_key_ref` are its view: only the
active server's origin gets the stored key, at the start of a session and in the probe, and only it
is the passthrough of the next session. A probe that names a saved server (`ProbeLlmRequest.server`)
sends that server's key, and only when the probed address has that server's origin (scheme, host,
port); the key of one server never goes to the origin of another. One rule holds at load and again
at every use (the agent's key at the start, the probe without a server): a key reference is only
effective together with the endpoint of the same entry. If the environment or the command line sets
`llm.endpoint` or `llm.api_key_ref` above the active server, or, without saved servers, the two flat
keys come from different layers, the stored key is withheld (`CONFIG_021`). If saved servers exist
and `llm.active` names none of them, endpoint, models and key are all unset (`CONFIG_021`). Two
servers that share one reference get the key for neither, and no key is ever written to a shared
reference. A key is bound to a server only if the entry is unchanged (same name, same endpoint)
after the key was stored; otherwise the stored item is deleted again. A switch applies to the next
session; a running session keeps the server, the key and the passthrough it started with, and the
active server cannot be removed while a session runs or starts; no switch and no removal that deletes a key happens while a start is resolving its configuration, and endpoint or key reference of a server never change while its key is being stored (one lock for the background service and the command line). Removing a server deletes its
keyring item on request, and only when no other server refers to it.

*A key per agent (GitHub #199).* An agent that speaks to its own provider (Claude Code, Codex,
Antigravity; `AgentCapabilities.own_key`) may have a key of its own, referenced by
`agents.<id>.api_key_ref` (`secret-service:humanitl/agent-<id>`, `keychain:humanitl/agent-<id>`
or `file:agent-<id>`). It is stored like the model's key, through `LlmKey` with `agent`, from
`humanitl agents key set <agent>` (read from `stdin`, never from the command line) or from the
sign-in step of the guided setup; `config.toml` holds only the reference, no answer carries the
key back, and a reference that is not one is refused at load without repeating what was found.
Precedence: a session of that agent gets its own key before `llm.api_key_ref`, and with it the
model server drops out of that session (endpoint, models and saved servers), so the own key goes
only to the agent's own provider and never to a server it was not entered for; the passthrough,
the notice about cloud inference and the recording's mask follow the same resolved configuration.
`llm.api_key_ref` stays the fallback for every agent without its own key and the key of the
model server; an agent that reaches a model only through the model server never takes an own
key. A session gets exactly one key: that of its own agent, never another agent's. An own key is
never stored over a keyring item that a server, the shared reference or another agent refers to,
and removing it deletes the item only when nothing else refers to it.

*Editing a server (HUM-405).* The address and models of every saved server can be changed without
making it the default (`LlmServers(Edit)`). A stored key belongs to the origin (scheme, host, port)
it was stored for: when an edit gives the endpoint another origin, the background service drops the server's key
reference and deletes the keyring item unless another server refers to it, and the settings say so
before Save; the key has to be entered again for the new address. A path on the same origin keeps
the key. A stored key therefore never moves to a new origin, and never to the origin of another
saved server, without being entered again.

*A server per project, profile or session (HUM-400).* The key `llm.server` names one of the saved
servers for a session, and it beats `llm.active`: `humanitl run --llm NAME` (or the start field,
`Start.llm_server`) beats the profile in the repository, the profile in the repository beats a profile, and a
profile beats `llm.active`. **The trust boundary of the passthrough is therefore the saved
server the session resolved to**, no longer "the active server": only that server's endpoint is
the session's passthrough, only its origin gets its key, and the mask of the recording and
`http://humanitl.internal/` name that server. The check of the key at the start compares with the
session's choice, never with the globally active server, and the background service builds the passthrough,
the key file and the mask from the configuration resolved for that start (one session per background service:
the next start replaces them). `humanitl sandbox run`, which starts the sandbox in its own process
and cannot set the background service's session, refuses to start whenever the passthrough its own configuration
would get (built with the background service's function and compared as scheme, host, port, methods and exact
inference paths) is not the one the background service holds, for every choice of a server and for an endpoint
without one (`CONFIG_021`, with `humanitl run` as the way), so an agent never
talks to one server while the proxy lets another through. `llm.server` only chooses: endpoint, models and key always come from the entry
the user saved under `[llm.servers.<name>]`, every other key under `llm` stays closed to a project
profile, and a name without a saved entry applies no endpoint and no key at all. Such a name never
falls back to `llm.active`: the start is refused with `CONFIG_021`, which names the place that chose
it, the saved servers and the fix (save the server or remove the key). An endpoint from the
environment or the command line above the choice still wins, and then the stored key is withheld
as before.

**A deliberate widening.** A project file can now choose among the user's saved servers. A
hostile repository can thereby route the model traffic of its own session (prompts, the code the
agent reads) to another of the user's saved servers than the active one, for example to a company
server instead of a local one. It cannot add a server, change an endpoint, read a key or send one
server's key to another server's origin. The choice is limited to servers the user saved on
purpose, each with its own key, and it is visible before and at every start. The sandbox header of
the app shows the server with its source (the badge turns to the colour of a hold when the project
chose), the hover names the project file, `humanitl sandbox plan` and `humanitl run` print the
server and where the choice comes from, and `SandboxEvent.Status.llm_server` carries both to every
client.

*Confirmed once per project folder (HUM-405).* HUM-400 left open whether a project's first choice
needs a question; HUM-405 answers it with yes. The profile in the repository lies in the folder the agent
writes, so a running agent can change `llm.server` there for the next session. **When the server a
project chooses is not the default (`llm.active`) and the human has not confirmed this server for
this project folder, the session does not start** (`CONFIG_022`, checked by the background service in the
resolution of every start, and by `humanitl sandbox run`); no passthrough is set up and no key is
fetched. The app asks once before the start, with Cancel preselected; the command line names
`humanitl llm server confirm NAME --project DIR`. The confirmation is stored per resolved project
folder and server name in `$XDG_DATA_HOME/humanitl/project-servers.toml`, in the background service's data
directory and never in the project, so the agent cannot issue it itself. A choice of the default
needs no confirmation: the traffic then goes where it would go without the project; without saved
entries the server `default` derived from the flat values counts as the default. A choice the
project makes indirectly counts as the project's: a bundled profile the profile in the repository names with
`name` loads its embedded text, so a server the human assigned to that profile in their own copy
does not reach the session through the project; when the human names the same profile at the same
time and their copy carries `llm.server`, the start asks the same question. A
confirmation covers one server under one name: a project that switches to another non-default
server asks again, and removing, renaming or re-adding a server, renaming another server to that
name, or giving it an endpoint of another origin drops every confirmation of that name, before the
change is written. Assigning
a server to a project through the background service (`LlmServers(Assign)`, the settings of the app or
`humanitl llm server assign`) is the human's choice and counts as the confirmation for that folder.
The background service writes the project file relative to the opened project folder with `O_NOFOLLOW`, as a
new file renamed into place within the same opened `.humanitl` folder: a link the agent put at
`.humanitl` or `.humanitl/profile.toml` refuses the write (`CONFIG_015`) and its target is never
touched. Whoever keeps a server that no repository should reach should still not save it: a
confirmation is a decision about a folder, and a later change of the repository's content under
the same folder and name is not asked again.

*How it reaches the sandbox.* When a session starts, the background service fetches the key and places it as
the file `/etc/humanitl/opencode/llm-api-key` in the sandbox, from a memfd through
`--ro-bind-data`. `opencode.json` refers to it with `{file:/etc/humanitl/opencode/llm-api-key}`.
With `agent.adapter = "pi"` the same mechanism places it at `/etc/humanitl/pi/llm-api-key`, and
pi's `models.json` refers to it with `"apiKey": "!cat \"$HUMANITL_PI_KEY_FILE\""`, which pi
runs through `/bin/sh -c`; the path is a constant of the adapter, never a configured value, and
only the path stands in the `argv` of that `cat` (HUM-274).
It is deliberately not an environment variable: bwrap sets the agent's environment with
`--setenv NAME VALUE` on its own command line, which every process of the same user can read in
`/proc/<pid>/cmdline`. If the key is missing from the store, the session does not start and
names `LLM_009` with `humanitl llm key set`. A plan (`Sandbox(Plan)`) never reads the key; the
file is empty there, so plan and start have the same command line.

*Where it does not stand.* Not in `argv`, not in the environment, not in the window's snapshot,
not in the log: the type `ApiKey` shows as `••••` in every `Debug` form and is overwritten when
dropped. In the recording it stands as `••••`: before the agent sees it, the start adds it to the
recording's masks, and every recorded header, the `content_type` and `content_encoding` columns,
every recorded path with query, the host and the `Host` header carry `••••` instead of the value,
also URL-encoded, wholly or partly, in either case of the hex digits. Bodies are not masked:
their checksum is the address of the blob. A key shorter than 16 characters is not stored at all
(`CONFIG_020`): it could be neither masked nor found reliably.

*Where it is a finding.* The detector `known-secret` searches for the key literally and
URL-encoded in every header, in the query (raw and decoded) and in the decoded body of every
request, to any host. Every occurrence is a finding `api_key:llm` of level `checksum`. It is not
a finding in exactly one place: the header its adapter names, `Authorization`, or `X-Api-Key` in
which Claude Code sends its key to the Anthropic API (HUM-514), of a request to host and port of
the agent's inference endpoint, which is `llm.endpoint`, `api.anthropic.com:443` for Claude
Code without a gateway, `api.openai.com:443` for Codex with a key and without
`llm.endpoint` (HUM-515), and `x-goog-api-key` towards `generativelanguage.googleapis.com:443` for
the Antigravity CLI with a key and without `llm.endpoint` (HUM-517; a key it sent in the query
would stay a finding). Header and target travel with the key's mask, so another agent's key in
`X-Api-Key` stays a finding. A finding does not hold a request by itself; it waits for a decision anyway when no rule
allows its host, and with `hold.hard_block_checksum_secrets` on the finding holds it because of
its level. In the path before `?` and in the host no detector searches; there only the recording
masks.

The body is searched as far as every scan goes: up to `limits.preview_cap_bytes` (beyond that the
scan reports a gap, `FINDINGS_002`), decoded only for a `Content-Encoding` the scanner knows. A
gzip body is decoded across all members (RFC 1952 allows several in a row, and the destination
reads them all) under one shared budget of `limits.preview_cap_bytes` and
`limits.max_decompress_ratio`. Bytes after the end of a `deflate` or `br` stream, or after the
last complete gzip member, that cannot be read as another member make the scan search the decoded
part before them and report the rest as a gap (`FINDINGS_002`) instead of calling the body fully
searched (HUM-247). A `br` body that announces large-window brotli, an extension outside RFC 7932,
is not decoded and is reported as a gap (`FINDINGS_002`): its decoder would reserve a window of
up to 1 GiB before the budget applies (HUM-425). A `deflate` body is read with the zlib frame of
RFC 1950 first and as a raw RFC 1951 stream only when the frame is broken; when the frame reads
completely, the raw reading is compared against it under the same limits. A body whose raw reading
differs from the zlib reading is reported as a gap (`FINDINGS_002`) with the zlib reading
searched, since a receiver that only knows the raw stream would get content the scan never saw;
this holds when the raw stream ends cleanly, has bytes behind its end, or stops short in the
middle after it has already diverged, because a streaming receiver has delivered that content by
then. A valid zlib header that asks for a preset dictionary (`FDICT`) is a gap as well: the scan
has no dictionary, searches the raw reading and says that the zlib reading was not searched
(HUM-266). A key written differently from literal or URL-encoded (a JSON escape, `+` as a space in
a form) is no hit.

*What stays open.* The agent can read the key; it needs it. A subverted agent can therefore put it
into a request to another destination. There it is a finding, except in the path before `?` and
in the host; the request waits for a decision only at a host without an allowing rule or with
`hold.hard_block_checksum_secrets`. A key that leaves re-encoded (Base64, split, encrypted) is no
literal hit. Whoever controls the same user reads the key with `secret-tool lookup`, on macOS with
`security find-generic-password`, themselves; the keyring protects against other users, not
against this one. *What to do:* create a key with as few rights as possible, revocable at the
provider, and install `libsecret-tools` so it does not end up in the file; on macOS keep the
login Keychain unlocked when you set the key.

### 5.2 The project folder `/work`

*Why it exists.* An agent that may not write is a chat window.

*What Humanitl does.* Only a subpath is bound, never `$HOME`. The folder lies below `$HOME` or
is the one a person declared in `config.toml`; a stored folder gets this check at every start
against the path it resolves to then, and a declaration outside `$HOME` holds only for the path
its text really names, so a link put into a parent directory later cannot move the project
elsewhere (HUM-294). For the background service only its own `config.toml` declares; a file a client names
with `--config` declares nothing, and its folder outside `$HOME` is refused with the command
that declares it in the background service's file (HUM-296). `sandbox.work_mode = "ro"` is
possible and the suggestion for analysis-only sessions. Paths through which written files would
later be **executed** on the host are covered (full list in `profiles/sandbox/default.toml`):

- as an empty `tmpfs`: `.git/hooks`, `.vscode`, `.idea`, `.fleet`, `.github/workflows`,
  `.gitlab-ci.yml.d`, `.direnv`, `.humanitl`;
- as an empty, read-only file: `.envrc`, `.env`, `.env.local`, `.git/config`, `.npmrc`,
  `.yarnrc`, `.yarnrc.yml`, `.pypirc`, `.gitlab-ci.yml`, `Jenkinsfile`,
  `.pre-commit-config.yaml`.

A mask is a `--ro-bind-data` from a sealed, empty memfd, not `/dev/null`: binding a device onto a
`nodev` mount answers `EACCES`. The agent sees an empty file, and writes end in `EROFS`. bwrap
mounts only over a mount point that exists. If one of these directories or files is missing in
the project, nothing lies over it, and what the agent writes there lands in the project. Humanitl
does **not** create it: the background service writes nothing into the project folder. Instead the gap is
named: the affected paths stand in the session summary, and once the agent has written below one of
them, `SANDBOX_025` (Warning) lists them. A profile can lift a mask with `mounts.unmask`, which
shows as `SANDBOX_020` at start; `/work/.envrc` and `/work/.git/config` are exempt, a profile
trying to unmask them is refused with `CONFIG_003`.

A masked path in the project can be a link, `.vscode` pointing at `sub/../real` for example. bwrap
0.13 does not mount onto a link, and older versions followed it wherever it pointed, out of the
project too. Humanitl resolves such a path before the start, part by part as the kernel does, and
follows the place a tool on the host would read there (#346):

- inside the project, the mask lies on that place under `/work`, where the agent could write it;
- on the project folder itself, or on a folder that holds another protected path such as `.git`,
  the start is refused with `SANDBOX_059`, because the mask would hide the work of the agent;
- in or above another folder the sandbox may write (`mounts.extra_rw`), the start is refused with
  `SANDBOX_059`, because the agent could write past the mask;
- anywhere else outside the project, nothing of the project lies there, so no mask is mounted.
  The plan says so with `SANDBOX_059` as a warning. A mask never leaves `/work`, so a link to
  `/etc` or `/usr` puts no `tmpfs` there and no mask over the bundle;
- a link that points nowhere does not stop the start: there is nothing to mask, as with a missing
  path. A link in a circle, or a chain of more than 40 links, counts as pointing nowhere.

In every one of these cases the link itself is not covered, so the agent could replace it. Its
path therefore stands in the list of unprotected paths, like a missing one.

At the end of a session Humanitl shows the touched files, marks new symlinks whose target
lies outside `/work` (`SANDBOX_022`), runs the secret scan over the diff (`SANDBOX_023`), names
every file this machine runs by itself, a git hook, a `Makefile`, a `package.json` with
`postinstall`, a workflow file (`SANDBOX_026`), and names every changed file it could not look
into (`SANDBOX_028`). Both snapshots walk a tree the agent wrote to until a moment ago; every
access goes through `openat2` with `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS`,
and a symlink target is only read, never followed. Every name in the summary comes from the agent
and is sanitised before display; each row carries a hash of its real name, and a copy command is
built only from a path that can be quoted literally and that sanitising would not have changed.
The summary is kept in the recording (`session_summaries`); `humanitl sessions summary <id>`
fetches it long after the session. With `work_mode = "ro"` there is no summary: nothing can change
under `--ro-bind`.

*What the user should do.* Read the diff before committing, especially new files and everything
under `.github/`, `Makefile`, `package.json` (`scripts`) and build files. Start foreign
repositories with `--work-mode ro`, or with a working copy.

#### The working copy (HUM-350)

This section describes the overlay on Linux. On macOS the same mode runs on an APFS clone of the
project instead; [section 12](#the-working-copy-on-macos-hum-374) says what differs.

**Who gets it (HUM-357).** It is the default where the system allows it: `sandbox.mode` defaults
to `auto`, and the background service resolves `auto` to a working copy when bubblewrap is 0.11 or
newer and not installed setuid, the kernel is Linux 5.11 or newer (unprivileged overlayfs), the
runtime directory is on tmpfs with a private layer directory (or one that can be created), and
the project is mounted writable. The probe only reads and creates nothing. Should the overlay
setup still fail before bubblewrap starts, `auto` falls back the same way with the real reason;
once the sandbox has started, nothing falls back any more. When one of these is missing, `auto`
runs **direct**, exactly as before HUM-350: the agent writes to the project
folder, and none of the protections below apply. The start says so with the warning
`SANDBOX_033`, which names the missing condition and its fix; the app shows the same reason at the
switch and in Settings, and the snapshot of the sandbox names the mode the next start gets
(`SandboxEvent.Status.sandbox_mode`). Only the default falls back. An explicit choice,
`sandbox.mode = "disposable"`, `humanitl run --disposable` or the switch in the app, refuses
such a start with `SANDBOX_030` and never writes to the folder. The distinction lives in the value,
not in the knowledge of which layer set it: `auto` is the default and may fall back, `disposable`
never does. A profile in the repository cannot set `sandbox.mode` at all (CONVENTIONS 4.11), so a cloned
repository can neither switch back to direct nor turn an explicit `disposable` into `auto`. While changes of
an earlier session with a working copy wait, every start except an explicit `direct` is refused
(`SANDBOX_030`), checked before the mode is resolved, so a default that would fall back never
writes directly under changes nobody has looked at; the snapshot names that refusal. A session with a working copy
that changed nothing leaves nothing waiting: its layer is removed at once and the recording
says `no_changes`. That holds only for a complete scan: any directory of the layer or of the
project that cannot be read (a project folder with mode `030` under an opaque directory hides
its deletions) marks the list incomplete, and the layer waits for review as before.
`humanitl sandbox run`, which keeps no layer after it ends, treats `auto` as direct.

With a working copy the agent writes nothing to the
project folder while it runs. The folder is the read-only lower layer of an overlay at `/work`;
every change goes to an upper layer the background service creates before the start under
`$XDG_RUNTIME_DIR/humanitl/disposable/<id>/` (mode `0700`, on tmpfs, so in RAM; the start is
refused with `SANDBOX_030` when that directory is not on tmpfs, when bubblewrap is older than
0.11, or when the project is mounted read-only). The opened project folder reaches bubblewrap as
`/proc/self/fd/N`, so the folder that was checked is the lower layer (HUM-263). The background service
opens the project folder once before the start and keeps that descriptor: the baseline for the
conflict check is taken on it before the sandbox starts, the launcher mounts only a folder with
the same device and inode (a rename plus a new folder under the same path is refused with
`SANDBOX_006`), and the diff and every write of an apply go through it, never through the path
again. Entries of
`mounts.extra_rw` are mounted read-only in this mode, so nothing writable from the host reaches
the sandbox; masks and `tmpfs` under `/work` lie on the overlay as before.

This is a new mount mode and a new write path back to the host, and its limits are part of the
claim:

- **Where the upper layer lives.** The sandbox never sees the path of the upper layer: `/run`
  never comes from the host, and bubblewrap opens the overlay directories before it mounts. The
  background service reads the layer only after the sandbox has ended: bubblewrap is reaped and the
  sandbox's first process is gone from `/proc` (compared with its start time, so a reused process
  number does not count). When PID 1 of the sandbox ends, the kernel ends
  every process in its PID namespace, and the overlay lives only as long as a process in its
  mount namespace, so nothing writes into the layer while the background service reads it.
- **Its size.** The hard limit is the tmpfs of the runtime directory (logind sets it, by default
  10 % of RAM). Below it the background service measures the growth of that file system with `statvfs(2)`
  every 250 ms against its state when the layer was created, before the start, and stops the
  sandbox when it grows by more than 2 GiB or 200 000 entries, or by half of what was free at the
  start if that is less (`SANDBOX_032`); `humanitl sandbox run --disposable` runs the same guard. Counting the file system
  and not the tree means a directory with `chmod 000` hides nothing. Between two measurements an
  agent can write past the cap, up to the hard limit; what other programs write to the same
  tmpfs counts too and can only stop the sandbox earlier.
- **Reading it.** The diff walks the upper layer with the same `openat2(RESOLVE_BENEATH |
  RESOLVE_NO_SYMLINKS)` as the summary and never follows a symlink. Whiteouts (character device
  `0:0`) are deletions, `user.overlay.opaque = "y"` hides the lower directory, and below an
  opaque directory every directory hides the lower one too, so `rm -rf build && mkdir -p build/a`
  deletes what lay in `build/a`; a file copied up but unchanged is no change. Files and
  directories carrying `user.overlay.redirect` or `user.overlay.metacopy`, which an unprivileged
  overlay never writes, are listed and never applied. Paths and diffs are agent data: paths are sanitised and carry a hash of their real
  name, control and bidi characters in a diff are shown escaped.
- **Applying.** Only what a human selects is written (`humanitl sandbox apply`, which asks
  first). Every selected change is checked before the first write, and if one fails nothing is
  written. The parent of each change is opened with `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`;
  missing directories are created one by one with `O_NOFOLLOW`, so a symlink that appeared in the
  project meanwhile stops the write instead of leading out. A file is written under its own name
  with `O_CREAT | O_EXCL | O_NOFOLLOW` and moved into place with `renameat`, which replaces a
  symlink at the target instead of following it; a change of mode only is written the same way,
  as a new inode, so a hard link to the old file elsewhere keeps its mode. Directories are created
  with owner `rwx` and get their final mode last, deepest first. Never written: a symlink whose
  target is not a plain relative path inside the project (absolute, more leading `..` than its own
  depth, or `..` after a name such as `sub/d/..`, which could resolve through another symlink and
  leave the project), a device, FIFO or socket, setuid, setgid and sticky bits (dropped, and
  said), and a hard link (each name becomes a file of its own). A file or directory the human
  changed in the project since the start (type, size, `mtime` or mode differ from the snapshot
  taken before the start) is a conflict and written only when it is confirmed for exactly that
  change: the app names every confirmed change in `ApplyChanges.overwrite_ids`, and a conflict of
  any other selected change, also one that appeared after the selection, stops the apply before
  the first write; `--overwrite` on the command line confirms every selected change (HUM-351).
  Directly before each
  `renameat`, `unlinkat` or `mkdirat` the target is compared again with what was there at the
  check, when a directory is deleted every entry below it is compared before it goes (a changed or
  newly created entry stops the removal, and a directory whose tree cannot be read completely is
  refused before anything is written), and a deferred directory mode is set only on the same
  inode with the same mode as when it was noted; a change in between stops the apply with
  `partial`. A window of a few system calls stays
  between that comparison and the write: Humanitl does not lock the human's folder. A removal that
  stops midway can leave directories with mode `0700` and directories named `.humanitl-flat-*` in
  the project, and the finding says so.
- **Discarding.** `humanitl sandbox discard`, the rest after an apply, and the end of the background service
  remove the layer: without following a symlink, giving directories without permissions back
  their mode, and flattening trees deeper than 64 levels instead of recursing. A layer a crashed
  background service left behind is removed at the next start. The recording keeps the decision (applied or
  discarded, and which files) in the session's summary.

What it does not change: requests the agent sent through the proxy are out, whatever happens to
the layer. A session with a working copy says nothing about the agent's network traffic, and it is not a
second line of defence for the masks above; it removes the write path to the project for the
duration of the session, nothing more.

#### The project settings (HUM-532)

What a person chose for a project on the first-start screen (agent and its source, folder mode,
backend, isolation floor, ask mode, model server, sandbox profile) are the **project settings**. They are a configuration
layer on the host: the background service keeps them in its project register (`projects` in its SQLite store under
`$XDG_DATA_HOME/humanitl`, `0600`) and writes them only through the RPC `Projects.save_choice` on its
socket. They are never read from the project folder, so neither a cloned repository nor the agent in a
session with a writable `/work` can write them; the agent has no way to the background service's data directory
or to its socket. They rank above the profile in the repository and below the environment and the command
line (origin `project-choice`). They carry only the keys of a fixed allow-list, never
`sandbox.work_dir`, `agent.command`, mounts or rules; they raise `sandbox.min_isolation` and never
lowers it, nor leaves a backend below it; and a value your company locks cannot be chosen,
including the source of an agent your company locks to `depot` (#15). The source only picks where
the program comes from, on this computer or installed in isolation; both run in the same sandbox, and a start never falls back
to the other source. Each of these is `CONFIG_024` when
the choice is saved and when a start loads it, never dropped in silence. A folder replaced at the
same path (another device and inode) is a new project and starts without the old choice; the folder is checked again once the sandbox has mounted it, and
a start that cannot be recorded in the register is stopped. A start
without a project folder is refused with `SANDBOX_053`; the background service no longer falls back to its own
working directory.

#### Cleanup and forgetting (HUM-533)

The background service deletes data of a project only through a plan it lists first, item by item
(`Projects.cleanup_plan`): the recorded flows and bodies of the project, the waiting changes of a
session with a working copy (only on explicit choice, and every client shows the warning that changes not
applied are lost for good), and the stored project settings with their register entry. Forgetting a
project is such a plan limited to settings and entry; there is no other way to delete it. Each plan
carries a digest over the identity and version of every item (session and flow ids with the rows
of each flow, blob hashes, the id and listing of the waiting layer, project id with version, the hash of the choice). `Projects.cleanup`
takes that digest, computes the plan again inside the deleting transaction and deletes only when it
is the same; a new session, a changed choice (even of the same length), a session that started or
changes that wait now make it `SANDBOX_054`, and nothing is deleted. The running session is never
part of a plan, and waiting changes whose listing is incomplete are never discarded. **The project folder and the tamper-evident log are never deleted**, nor are rules, your
configuration for all projects or the agents installed in isolation; every plan says so in a fixed line each client shows. A
body file is removed only when no remaining row names it. Each cleanup leaves one `projects.cleaned`
record in the tamper-evident log, with kinds and amounts and without contents.

### 5.3 The agent's terminal output

*Why it exists.* The human has to see what the agent does. This output comes from the agent and
so potentially from the attacker.

*What Humanitl does.* The output runs through `humanitl_core::TerminalFilter` in the background service before
it reaches any client: on the way to the terminal widget and on the way to `humanitl run`, which
writes it into the user's terminal. The filter is an allowlist with two policies.

- **`ColourOnly`, the stream without a pseudo terminal** (`humanitl run`, `SandboxEvent.output`):
  of all control sequences exactly one passes, `ESC [ … m` for colour and attributes. Dropped are
  OSC 52 (clipboard), OSC 8 (hyperlinks hiding a foreign target behind harmless text), window
  titles, every cursor movement, erase and scroll, terminal reset, and the string sequences DCS,
  SOS, PM and APC (`ESC P tmux; …` would otherwise smuggle a forbidden sequence through tmux).
- **`FullScreen`, the session terminal** (`Terminal` RPC, HUM-042): a full-screen agent draws with
  absolute addressing, so this policy lets every CSI sequence and every escape sequence except
  `ESC c` pass. It drops every string sequence except a short list of OSC numbers, colour (4, 10,
  11) with their resets (104, 110, 111) and prompt marks (133), whose payload must be printable
  ASCII; `CSI … t` (XTWINOPS, which sets and reads back the window title past OSC 0 and resizes
  the window); and `ESC c`.

Both policies recognise every sequence in three spellings: introduced with `ESC`, as a single C1
byte (`0x9b` is CSI, `0x9d` is OSC), and as its well-formed UTF-8 encoding (`C2 9B`, `C2 9D`),
because VTE-based terminals decode UTF-8 before parsing and execute `U+009B` as CSI. A sequence
that starts with a C1 introducer never passes. Only well-formed, shortest-form UTF-8 leaves the
background service: an overlong form such as `E0 82 9B` is `U+009B`, and surrogates and code points above
`U+10FFFF` are dropped too. The ring buffer that serves a late client holds filtered bytes. Above
the terminal widget a permanent banner says that agent output is not trustworthy, and the widget
registers no clipboard handler: it refuses the clipboard requests of OSC 52 (and of the iTerm2
`CopyToClipboard` sequence) explicitly, writing nothing and answering nothing, because the emulator
would otherwise install handlers of its own that write and read the clipboard while the terminal
has the focus (HUM-313). What the emulator does answer are colour queries: OSC 4, 10 and 11 and the
colour-scheme query `CSI ? 996 n` get the colours of the theme back through the keyboard stream,
and only those of them that passed the background service filter reach it. Text reaches the clipboard only by an action of the user: `Ctrl+Shift+C`
or the context menu; pasting is `Ctrl+Shift+V`, the menu or the middle button, bracketed while the
program asked for it, with every escape sequence of the pasted text removed.

**The controlling terminal (HUM-280).** bubblewrap runs with `--new-session` in every command
line, and that stays: `setsid` before the shim separates the whole sandbox from whatever terminal
started bwrap, so `TIOCSTI` (which writes into a terminal's input queue and is allowed only on the
caller's own controlling terminal) can never reach the user's terminal. A session the background service
starts sits on a pseudo-terminal the background service opened for it; the user's terminal is never handed to
the sandbox, and the background service opens the follower side with `O_NOCTTY`, so it never becomes the
background service's controlling terminal either. For such a start, and only for it, the launcher passes
`--controlling-terminal` to the shim. The shim's child, the session's first process, then calls
`setsid` and `TIOCSCTTY` with argument 0 on descriptor 0, before the seccomp filter and the
`exec`. Argument 0 never steals a terminal that is already some session's controlling terminal,
and stealing would need `CAP_SYS_ADMIN` in the initial user namespace, which the sandbox never
has. An interactive user's terminal is the controlling terminal of the session of the shell
that runs in it, so a launcher bug that passed the switch with inherited descriptors would, in
that usual case, end in `EPERM`, which the shim reports and survives; the guarantee itself is
that the switch is never passed then. With its own pseudo-terminal as controlling terminal, `Ctrl+C` in an
interactive shell interrupts the foreground program and job control works. `TIOCSTI` inside the
sandbox now reaches only that pseudo-terminal's own input, which the sandbox already writes; the
master side stays in the background service (`CLOEXEC`, never inherited), and what comes back out runs
through the filter above like every other byte. A sandbox started with inherited descriptors
(`humanitl sandbox run`, the escape suites) never gets the switch. `SandboxHandle::interrupt`
signals the terminal's foreground group (`tcgetpgrp` on the master) in addition to the group of
the sandbox's init, both of which lie in the sandbox.

*What the filter does not cover.* A C1 byte **inside** a longer printable UTF-8 character stays
text; a terminal that does not work in UTF-8 still reads it as a control. Dropping every such
byte would mean showing no text outside ASCII; this is a decision, not a gap to be closed. The
filter also does not cover what **text** is: the agent can print `[humanitl] request allowed: …`
itself. That is why the statement that matters, a request waits for a decision, stands in the
strip **above** the terminal that the window draws from the event stream, and in a separate frame
(`TerminalOutput.notice`), never inside the agent's bytes. *What the user should do:* never paste
displayed commands into a host shell without reading them.

### 5.4 Host names in the recording

*Why it exists.* A blocked request is recorded too, otherwise nobody would know what the agent
tried.

*What Humanitl does.* The recording lives locally under `$XDG_DATA_HOME/humanitl`; nothing is
uploaded. The export writes everything that was recorded: host, full path with query, all headers
and both bodies in plain text, without the values of
[headers that carry credentials](#credentials-in-headers-312), and the export dialog says so before
the file is written. Optional host redaction is planned after the MVP. *What the user should do:* treat an
export like the requests themselves; it carries secrets in bodies and in URLs. Host
names alone can reveal client projects.

### 5.5 Package caches

Without a cache every install costs network traffic and therefore an approval. Caches are kept
per project, never shared across trust levels; whoever configures none gets none. Do not share a
cache between a client project and an experiment. Read-only seed caches are planned after the
MVP.

### 5.6 Other known limits

An honest list of what is missing in 0.1 or weaker than one might assume:

1. **No external anchoring of the audit log.** The anchors live in the file and in SQLite on the
   same machine ([section 8](#8-the-audit-log)).
2. **No HTTP/2 to the upstream.** The proxy speaks HTTP/1.1 on both sides; ALPN offers only
   `http/1.1`. gRPC over TLS fails visibly with `PROXY_007`, not with a silent fallback.
3. **WebSocket frames do not wait for a decision.** After an approved upgrade, frames flow and are recorded,
   but not confirmed one by one. Whoever does not want that blocks the upgrade.
4. **Responses do not wait for a decision.** The MVP moderates requests. Responses are streamed and recorded; a
   malicious server can deliver content that acts as prompt injection. That is why the outgoing
   direction is strict.
5. **No repeated isolation check.** The three checks run at start; a periodic re-run is post-MVP.
6. **The window between `exec` and `SIGKILL`** ([section 4](#the-window-between-exec-and-sigkill)).
7. **Pseudonyms in responses.** The pseudonym mapping lives per session in memory; swapping
   pseudonyms back in responses is post-MVP.
8. **One sandbox technique.** bubblewrap is the only backend in 0.1. Other backends are planned
   behind `SandboxBackend` and are admissible only when `tests/escape/` passes against them.
9. **No `ProtectHome` in the systemd unit** ([section 6](#service-hardening)).
10. **Refused attempts are not in the history** (HUM-138). The isolation tab and
    `humanitl sandbox run` show them while the session runs; they are not recorded yet.
11. **The `/tmp` fallback of the runtime directory** (HUM-212). Without `XDG_RUNTIME_DIR` and
    without `/run/user/<uid>`, background service and clients put socket and token under
    `$TMPDIR/humanitl-<uid>`. Another account can create that directory first or put a symlink
    there. Both are refused: the background service takes over an existing directory only when it is no
    symlink and belongs to it (`DAEMON_004`), and clients read the token only when directory and
    token file belong to the own account and are closed to group and others (`DAEMON_001`). A
    stranger can still prevent the start while their directory is there. The remedy is an own
    `XDG_RUNTIME_DIR` under the home directory for the whole session
    ([`INSTALL.md`](INSTALL.md)). It is an availability weakness, not a confidentiality one.
12. **A recording outage stops the recording, not the traffic** (HUM-250). If the disk is full or
    the database locked, approved requests still leave, but are not recorded. The background service sends
    `RECORDER_001` or `RECORDER_003` to every client, once per cause and again to a client that
    connects during the outage; the status bar turns red, every new card says it will not be
    recorded, and the first approval of the session pauses for a confirmation. `RECORDER_005`
    says when recording works again. Lost flows are not written afterwards.

### 5.7 The credential file of an agent installed in isolation

*Why it exists.* With agents installed in isolation (HUM-518) a login happens once and holds for every session.
Tokens expire, and some vendors swap the refresh token on every use, so a renewal made in a
session has to reach the isolated installation, or the next session starts logged out or with a token that no
longer works. This is a channel from a session into every later one: whatever a compromised
session manages to write into the isolated installation acts again in every session after it.

*What Humanitl does* (HUM-520, ADR-0023 point 4). Exactly one file goes back, the credential file
the adapter names, and only through the guard:

1. It is opened relative to the session's copy of the configuration with `openat` and
   `O_NOFOLLOW` (and `O_NONBLOCK`, so a FIFO cannot stall the background service); it must be a regular file of
   at most 64 KiB. Nothing else of the copy is read: a changed `settings.json`, a second file
   beside the credential file or anything in the program's place never reaches the isolated installation.
2. It must be a JSON object in the adapter's format: only known keys, each value of the expected
   type and form (a token of visible ASCII, a short text, a whole number, a flag, a list of
   texts), every required key present, an expiry at most 400 days ahead. At the first login that
   is the whole check; only a login run, which the person starts, stores the first file, never a
   session, so no session chooses the account. Every later write-back must also have exactly the
   keys of the stored file, no more and no fewer, each of the same form.
3. Where the format carries an expiry, the new file must not expire earlier than the stored one,
   and with the same expiry it must come from a session that started on the stored file; where
   the format carries none, only such a session writes back. Where the
   format names an account, the new file must name the same one; only a login run changes the
   account. Otherwise `AGENT_016`, and the stored file stays: of two sessions renewing the same
   login, the newer token wins and an older one never overwrites it.
4. What is written is the background service's own serialisation of the checked value, not the session's
   bytes, so whitespace, key order or duplicate keys carry nothing into the isolated installation. It is written
   to a temporary file `0600` beside the isolated installation's directories, synced, and put in place with
   `rename` under a lock per agent; a crash leaves the old file or the new one.
5. Every outcome stands in the audit log as `agent.credential_writeback` with the agent, the
   session, the result and the SHA-256 of the stored and the offered file, never their content. A
   refusal (`AGENT_012` or `AGENT_016`) leaves the stored file unchanged and stands in
   `humanitl agents status` until the next write-back is taken over; the status also names the
   session that wrote last.

The background service looks at the file every 10 seconds while the session runs and once more when it ends,
before the copy is removed. With `agents.<id>.credential_writeback = false` nothing goes back. An
adapter that declares no format of its credential file gets nothing back at all; the guard never
guesses a format. For OpenCode, whose file holds one login per provider, the names of the stored logins,
never their values, also go into a managed file the agent can only read; they are read once, before the
sandbox starts (GitHub #304).

*What remains.* Within the format, the values are the session's: a compromised session can write
a valid-looking token of the same account that does not work, or one that encodes a few bytes in
its characters, and the next session reads it. That is a covert channel between sessions of the
same agent, bounded by the format and 64 KiB, visible as a write-back in the audit log, and closed
by `credential_writeback = false` at the price of a fresh login whenever the token expires. Two
sessions with a vendor that rotates its refresh token can invalidate each other's token; then a new
login is needed (`humanitl agents login <id>`). Other processes of the same user can change the
isolated installation as they can any file under the data directory ([section 5.6](#56-other-known-limits),
[out of scope](#out-of-scope)).

*Encrypted at rest* (HUM-523, ADR-0023 point 6). By default the credential file lies in the isolated installation
in plain text, `0600` in a `0700` directory, like the vendor's own file on the host. With
`agents.encrypt_credentials = true` (off by default, closed to profiles in the repository) every credential
file under `credentials/` is sealed with ChaCha20-Poly1305 from `ring`, an established crate already
in the tree through rustls: a header of magic bytes, a format version and a fresh 96-bit random
nonce per write, then ciphertext and tag; header, agent and file name are the associated data, so
a file moved to another agent or name does not open. The key is 32 random bytes in the system
keyring (Secret Service on Linux, the login Keychain on macOS) under `humanitl/agents-depot`,
reached like `llm.api_key_ref`, but only there: there is no fallback file and never a key file next
to the data. Without a keyring that answers, the setting is refused (`AGENT_020`), and a keyring that
does not answer is never taken for an empty one, so no new key replaces the one the files are
sealed with; switching on asks the keyring every time and refuses an entry that is gone or holds
another key than the one read before. The background service switches with `Agents.set_encryption`
(`humanitl config set agents.encrypt_credentials`, the switch in the app) as one transaction under
one lock that also covers the write of `config.toml`: it holds the credential lock of every isolated installation,
checks that every sealed file opens, writes a journal (target and the files to convert), sets the
state when switching on, replaces each file atomically (switching on stages only sealed bytes),
removes the state when switching off, and removes the journal last; `config.toml` says `true` last
when switching on and `false` first, synced, when switching off, so it never says `true` while a
plain file lies in an isolated installation. A crash
at any point leaves the journal; until the switch is finished, a listed file reads in either form
and nothing is written, and the background service finishes it forward before a status answer, a session start
or a login run. A step that fails without a crash turns the switch back under a new journal. A
hand edit of `config.toml` takes effect at the next start of a session with an agent installed in isolation, read under the same
lock, and while `agents.encrypt_credentials` says `true` and the isolated installation is not sealed yet, no
credential file is written in plain text and a login or configuration run does not start. In a
sealed isolated installation a file without the header is a finding, never plain text to accept or seal. Before a
switch on the files are plain by definition, and `config.toml` says `true` only after every file is
sealed. The local `humanitl sandbox run` follows the setting like a background service start. A write-back temporary file that a crash left at an isolated installation's root
is removed before a switch and its recovery; a journal is followed only when it names this
background service's format version, registered agents and their credential files inside `agents/`; the state
records an id (a SHA-256) of the key, so another key in the keyring is refused, and a key the
background service read once is never replaced silently. The local `humanitl sandbox run` finishes an
interrupted switch before it starts, and a session's copy is read under the agent's credential
lock. Every writer, the guard of the write-back and a login run, reads
under its lock whether the isolated installation is sealed, so a session that started before a switch writes in
the state after it. A sealed file is opened only into the session's scratch copy and inside the
guard; a file that does not open with the key (another key, a damaged file) is a finding
(`AGENT_020`), and the stored file stays as it is. Status, app and CLI show "encrypted" per agent.
*The limit:* the background service holds the key and decrypts for every session, so a process of the same
user that can ask the keyring or read the background service's memory reads the login as before, and every
session gets the plain file in its copy. The encryption protects the files at rest: a copy of the
data directory, a backup or a disk image without the keyring. The named fields of a login
(`NamedFields`, such as the account fields in Claude Code's `.claude.json`) lie under `config/` and
are not encrypted; they carry no token. The key is not rotated.

*A sign-in that is a token, not a file* (GitHub #191, ADR-0023 amendment of 2026-12-13). Claude
Code's sign-in with a subscription is the token of `claude setup-token`, which the vendor documents
as valid for one year and saved nowhere by the agent. Humanitl keeps it like an access key, and no
credential file goes back from any session of Claude Code: its adapter declares no write-back.

1. The sign-in is a login run of the program installed in isolation, without a project; only the
   vendor's sign-in hosts pass without a hold, as rules of this login run, and a company lock on cloud
   inference (`llm.cloud = "block"`, `LLM_014`) or on the agent's source refuses it as it refuses a
   session. The login run's output passes the background service before any other reader: it takes exactly
   one token of the declared form and passes the output on with the token masked from the first
   character after its prefix, so the terminal, its ring, the collected login URLs and every later
   reader see it masked. A run that prints no token, two different ones or one out of its form
   stores nothing (`AGENT_014`, with the cause and never the text). The login run's terminal is wide
   enough for any token and keeps its width; a token that still comes broken by a line break or a
   control sequence other than a colour stays masked to its end and is refused as possibly cut.
2. The token lies in the system keyring under an entry of its own (`humanitl/agent-<id>-signin`), or
   in a `0600` file where there is none, through the same store as `llm.api_key_ref`. Beside the
   isolated installations lies only a record `0600` with the reference and the time it was stored.
   No configuration file, log line, finding or audit record carries the token.
3. A session gets it as a sandbox file from a memfd; the adapter's launcher moves it into
   `CLAUDE_CODE_OAUTH_TOKEN` and `exec`s the agent, so it stands in no `argv`, not in the plan's
   environment and not in the session's configuration directory. The recording masks it in
   `Authorization` at the Anthropic API. Which credential a session gets is one rule of the adapter:
   a gateway (`llm.endpoint`) or a stored key for the session wins; only without either the token,
   and never towards a gateway.
4. `humanitl agents logout <id>` removes the token and its record, and the credential file of the
   isolated installation; the next session starts without them.

*What remains.* The token is valid for a year, and it is in the agent's hands for every session: a
compromised session can copy it and use the subscription outside Humanitl until it expires, at any
host the session reaches. `logout` removes it from Humanitl, not at the vendor; revoking it is the
vendor's matter. The status counts the year from the day of storing and names the end 30 days
before; the token itself carries no date Humanitl reads. Everything about the real
`claude setup-token` is taken from the vendor's documentation until the owner walkthrough has
measured it.

### Out of scope

Humanitl does not claim to protect against: an attacker with root on the host or a kernel
exploit; physical access; manipulated Humanitl packages; the human who approves; the LLM host;
what the agent writes into `/work` and a human later passes on; microarchitectural and timing
side channels; availability (a blocked agent is the intended outcome); other processes of the same
account; network attacks on the host itself. Details in
[`THREAT-MODEL.md`](THREAT-MODEL.md#out-of-scope).

## 6. The proxy

**Own CA per installation.** To show the content of HTTPS requests, Humanitl has to terminate
TLS ("MITM"). The background service creates its own certificate authority at first start. The private key
lives at `$XDG_DATA_HOME/humanitl/ca/ca.key` with mode `0600`, next to `ca.crt`. Only the public
certificate goes into the sandbox, as `/etc/humanitl/ca.crt`, and the environment kit points
`SSL_CERT_FILE`, `CURL_CA_BUNDLE`, `REQUESTS_CA_BUNDLE`, `NODE_EXTRA_CA_CERTS`, `GIT_SSL_CAINFO`,
`CARGO_HTTP_CAINFO`, `PIP_CERT`, `NPM_CONFIG_CAFILE` and the other variables of the profile at it. Tools
that read the system bundle directly see the session's bundle (the host's roots plus this
certificate) under every usual path the computer has: `/etc/ssl/certs/ca-certificates.crt`,
`/etc/pki/tls/certs/ca-bundle.crt`, `/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`,
`/etc/ssl/cert.pem` and `/etc/ssl/ca-bundle.pem`. Where such a path is a link, as on Fedora, the
bundle is mounted onto the file the link points to, and nothing else of `/etc/pki` comes into the
sandbox, in particular not `/etc/pki/tls/private` (#346).

**Never in the host trust store.** The certificate is not added to the system or browser trust
store. A CA there would mean that whoever gets the key can forge every TLS connection of the user,
including online banking that has nothing to do with Humanitl. Trust ends at the sandbox border:
whoever has `ca.crt` can forge nothing, and whoever has `ca.key` already has the host. *Check:*
`ls -l $XDG_DATA_HOME/humanitl/ca/` shows `0600` on `ca.key`; `trust list | grep -i humanitl`
(or `ls /usr/local/share/ca-certificates/`) finds nothing.

**Trust towards destinations: the system certificate store (HUM-257).** The other direction is
whom the background service believes when it connects to a destination itself: in the proxy's forwarding path
and in the endpoint probe behind `ProbeLlm`. By default these are the roots of the system store
(`/etc/ssl/certs`, maintained with `update-ca-certificates`), read with `rustls-native-certs`,
the same as for `curl` and the browser, so a company CA works for a model server in the company
network.

- *Opt-out.* `tls.trust_system_store = false` (switch "System certificates" in the settings, or
  `humanitl config set tls.trust_system_store false`, effective after a background service restart) uses only
  `webpki-roots`. The key is locked in the profile in the repository.
- *Fallback.* If the store yields no usable root, the background service takes `webpki-roots` instead of
  failing every connection; a single certificate rustls rejects costs a log warning. The start log
  states once how many roots came from where (`upstream trust anchors loaded`, with `anchors`,
  `source`, `skipped` and `env`).
- *What an attacker gains.* Whoever can put a CA into the system store is root, and root is
  outside the model. A process of the same account outside the sandbox could point the background service at
  its own store through `SSL_CERT_FILE` or `SSL_CERT_DIR`; it could just as well change
  `config.toml`, and whoever configures the background service is not covered. **These variables must never
  point at a path the sandbox can write**, such as the project folder. The background service warns at
  start when such a path is writable by others or owned by the account, and the start line names
  the redirection in `env`.
- *What does not change.* The sandbox still gets only `ca.crt`, and the decision about a request
  falls before any connection; an additional trusted CA opens no destination that no rule and no
  human approved.

**The test root and its flag (`--allow-test-ca`).** For test runs the destination often sits on
the same machine with a self-signed certificate. `humanitld --allow-test-ca` reads the file in
`resolver.test_ca` as PEM and adds every certificate in it as a trust anchor for the proxy's (and
`ProbeLlm`'s) connections to destinations. The path must be absolute (otherwise `CONFIG_012`
before the file is touched; since HUM-562 already when the configuration loads, with or without
the flag, so `humanitl config set` never writes a relative path); with the flag and an unusable file the background service does not start
(`CONFIG_010`); the key without the flag, or the flag without the key, trusts nothing and warns
(`CONFIG_011`). It is a flag and not a key because configuration comes from files a project can
bring, and the command line belongs to the human who starts the background service. The flag is in no systemd
unit and no package start command. It is visible in `ps -o args= -p <pid>` and as a `WARN` line at
start; it is not visible through the background service's interface (`GetInfo` carries no capability for it
yet). There is no second lever of this kind: `experimental.upstream_port_map` was removed
(HUM-088), because silently mapping 443 to another port would move what a human approved.

**Certificate pinning.** Programs that accept only a built-in certificate fail visibly with a TLS
error. Humanitl offers **no** fallback that passes the connection through unencrypted: that would
be a tunnel for arbitrary data, and the recording would be a lie.

**Limits and timeouts.** The request body is fully buffered before the human is asked; whoever
shows only headers and streams the body hides exactly the part where data leaves. The full list
with codes is in [`reference/limits.md`](reference/limits.md):

| Limit | Default | When exceeded |
|---|---|---|
| `limits.hold_body_cap_bytes` | 32 MiB | `413`, `BlockReason::BodyCap` and `LIMIT_001` suggesting a rule `ask` + `stream: true`, even if a rule allows the host; except a matching `allow` or `ask` rule with `stream: true` |
| `limits.preview_cap_bytes` | 8 MiB | the preview is cut; the decision stays possible |
| `limits.max_decompress_ratio` | 100 | decompression stops while decoding (zip bomb), `LIMIT_003` |
| `limits.hold_max_bytes` | 256 MiB | sum of all bodies in progress, reserved while buffering; a request that no longer fits gets `503`, `BlockReason::HoldMemory`, `LIMIT_002`; requests that wait for a decision are never dropped |
| `limits.hold_max_flows` | 200 | a new request gets `503`, `BlockReason::HoldMaxFlows`, `LIMIT_002` |
| `hold.timeout_secs` | 300 | `504`, `BlockReason::Timeout`: expiry means **block**, never allow |
| `limits.connect_timeout_secs` | 10 s | connecting to the destination stops, the flow is `Failed` |
| `limits.header_timeout_secs` | 30 s | client request head and the gap before the next request; also the TLS handshake after `CONNECT` and, for a streamed upload, the time from the end of the body to the response headers (`LIMIT_004`) |
| `limits.body_timeout_secs` | 300 s | silence **between two chunks** of a body, both directions: request body `408` with `PROXY_011`; streamed response cut and marked truncated (`LIMIT_004`); never a limit on total duration |
| `limits.max_client_connections` | 256 | the accept loop answers `503` with `Connection: close`; `PROXY_010`, summarised once per minute |

The timeouts measure silence, not slowness, on purpose: a total duration of 300 seconds would cut
the model's stream, the declared side channel, and every long download. A slow but never silent
response stream is limited only by the number of connections; a bandwidth limit does not exist
yet, and a total deadline for buffering is HUM-258. `Expect: 100-continue` is answered by the
proxy itself; before the decision no byte reaches the upstream. A cut response body stays
recognisable in every export (`response_body_truncated`).

**`stream: true`: the one exception to buffering (HUM-057).** A request above
`limits.hold_body_cap_bytes` cannot wait for a decision like any other. It is blocked, unless a rule matches
that carries `stream: true` and says `allow` or `ask`, **and** `hold.hard_block_checksum_secrets`
is off. Then the decision is made on the head: `allow` passes without asking, `ask` holds and the
human sees method, destination and headers, but no body; only the approval reads the rest of the
line. Head, query and headers are scanned; the body leaves **unscanned**, with `LIMIT_001` as
`Info` on the flow, and is recorded like a streamed response up to
`limits.recorder_max_body_bytes`. A `block` or `redact` rule with `stream: true` does not stream.
The suggestion `LIMIT_001` offers at a block is an `ask` rule with `stream: true`, never `allow`.
With the hard block on, `stream: true` never applies and `LIMIT_001` suggests raising the cap
instead.

### A decision proxy behind Humanitl (HUM-511)

Off by default. With `egress.proxy = "http://HOST:PORT"` every request of the agent that Humanitl
allows leaves through a decision proxy of the person's choice (ADR-0022): `https` as a
`CONNECT` tunnel in which Humanitl speaks TLS again with the target's name and checks the
certificate against `egress.proxy_ca` and the usual anchors, `http` as a request in absolute form.
Nothing else changes about the decision: rules, holds, the hard block on verified secrets and the
recording all happen in Humanitl first, and a `block` never reaches that proxy.

- *Content.* That proxy sees the decrypted traffic, including secrets Humanitl did not block. The
  trust boundary for content moves to it; the isolation does not, because the background service opens the
  connection on the host and the sandbox has no route to it.
- *No fallback.* If the proxy cannot be reached, refuses the tunnel, wants credentials (`407`) or
  presents a certificate its CA did not sign, the request fails with `502` and a finding
  (`PROXY_012` to `PROXY_015`); a setting that cannot be used fails every request (`PROXY_017`).
  Nothing leaves directly instead.
- *Its CA.* `egress.proxy_ca` is trusted only on the way through `egress.proxy`, in a TLS
  configuration of its own; the direct connections never see it.
- *Who resolves.* `egress.proxy_resolve = "proxy"` (default of the opt-in): Humanitl resolves
  nothing, sends `CONNECT host:port`, and refuses private address literals and names that are
  local by definition before forwarding (`PROXY_008`, `PROXY_016`); the local names are refused with
  `"humanitl"` too, before any resolution; a public name that resolves to
  a private address is the proxy's to refuse. `"humanitl"`: Humanitl resolves after its decision,
  checks the address (ADR-0006) and sends `CONNECT IP:PORT`; the query leaves before the proxy
  decides. The check binds only a proxy that connects to the address in `CONNECT`; Burp Suite
  2026.11.2 resolves the name from `Host` again (observed 2026-11-18, HUM-524), so with Burp use
  `"proxy"`.
- *Settings.* All `egress.*` keys are closed to profiles in the repository; the credentials (`USER:PASSWORD`
  for `Proxy-Authorization: Basic`, split at the first colon, so the password may carry blanks)
  live in the keyring (`humanitl egress auth set`), or in the `0600` fallback file when the keyring
  does not answer (`CONFIG_019`), never in `config.toml`. The background service's own requests (model search, update check) stay direct; `humanitl
  doctor` and the isolation panel say which way out is in use. Effective after a background service restart.

#### The proxy behind decides (`hold.ask_mode = "upstream"`, HUM-512)

A second opt-in on top of the first: with `hold.ask_mode = "upstream"` a request without a rule,
or with an `ask` rule, does not wait for a decision in Humanitl but is forwarded to that proxy, where the person
decides with the tool they know. The statement "every outbound request waits for a person in
Humanitl" becomes "every outbound request is approved by a rule, a person, or the decision proxy
of the person's choice".

- *Only with a proxy that is in use.* Without `egress.proxy` the configuration refuses the mode at
  load (`CONFIG_003`); a session start refuses it as well while the running background service still goes
  direct, because the setting takes effect only after a restart. A request without a rule never
  leaves undecided.
- *Rules first.* A `block` rule stays final and never reaches the proxy; an `allow` rule and the
  LLM passthrough leave through the proxy as well, unheld. One exception to "block first" holds
  in every ask mode: the declared LLM passthrough is a bundled `allow` that ranks ahead of the
  person's own block rules, so a request it matches leaves through the proxy even under a
  `block "**"`, recorded as `passthrough`, never as `upstream`. A `redact` rule keeps holding in
  Humanitl, because it asks a person here to edit the request, unless decisions are paused
  (then it goes out at once, recorded as `paused`, like everything that would wait). The hard block on verified secrets
  (`hold.hard_block_checksum_secrets`) covers the forwarding too: such a request is blocked by
  the system (`403`, reason `secret`) and the proxy sees no byte of it.
- *Content.* The proxy sees the decrypted traffic, the LLM passthrough included, and now also
  decides about it: the trust boundary for content moves to it, for the decision as well as for
  what it reads. The isolation does not move: the agent still reaches only Humanitl.
- *Who resolves.* With `egress.proxy_resolve = "proxy"` the proxy resolves after its own decision;
  a public name that points to `127.0.0.1`, the LAN or a metadata address is its to refuse, and
  mitmproxy has no such guard of its own. With `"humanitl"` the private check is whole only for
  a proxy that connects to the address in `CONNECT` (mitmproxy does; Burp Suite 2026.11.2 resolves
  the name from `Host` again, observed 2026-11-18, HUM-524), and the name leaves as a DNS query
  before the person at the proxy decides (ADR-0006 holds only half in the opt-in). The mode line of every session and `humanitl sessions` say which applies.
- *What Humanitl records.* Such a flow is recorded with the source `upstream` (audit `decision:
  forward`, `decided_by: upstream`) and the status of the proxy's answer in `flow.responded`;
  Humanitl claims no allow or block it did not see. The agent gets the proxy's answer unchanged,
  a `403` of the proxy included; after `egress.proxy_response_timeout_secs` it gets `502`.
- *When the connection closes.* If the request went out through the proxy and the connection
  then ends without an answer (Burp Suite's Drop with "Suppress Burp error messages in browser",
  mitmproxy's `444`), the agent gets `502` whose first line is `Closed without an answer by the
  decision proxy or the target behind it.`, not `Blocked by Humanitl.`, and the flow fails with
  `upstream_proxy_closed`, not `upstream_connect` (`UpstreamError::ProxyClosed`, HUM-555). An
  decision proxy closes itself; through a tunnel it does not decide, the target may have
  closed, and Humanitl cannot always tell which. The reason never says why: a decision there and
  an error of the proxy look the same. It stands in the history and the recording
  (`FlowSummary.error`) and, since HUM-565, in the HMAC audit log as `flow.failed` with the flow
  and the reason, under the session, without anything of the request.
  `upstream_connect` stays for a proxy that is not reachable, refuses `CONNECT` or answers `407`.
- *Limit: the proxy's own answers.* Humanitl cannot tell an answer the proxy wrote itself from
  one it relayed from the target; inside the tunnel both come over the proxy's TLS connection, and
  nothing every proxy shares marks them. Humanitl does not guess at vendor page texts. A Drop
  with an error page therefore appears in the audit and the history as `200`, as forwarded
  (Burp Suite's default, "Request was dropped by user."), and so does an error page of the proxy
  about the target. The Burp Suite guide switches these pages off.

### Pausing decisions

Since HUM-407 a person can pause decisions: from the header pill of the app, after a question
whose preselected answer is Cancel, or with `humanitl intercept pause`. While the pause lasts, the
statement "every new request waits for a human" is suspended, and only that one:

- **What changes.** A request that would wait for a person does not wait: one no rule decides, one an
  `ask` rule matches, and, until the pseudonymiser of HUM-079 exists, one a `redact` rule matches,
  which then goes out **un-pseudonymised**. The proxy forwards it at once with the decision source
  `paused` (`DecisionSource::Paused`). The pause sits at exactly the place where the request would
  otherwise wait for a decision (`AskPipeline`), so everything before it still applies. Where nothing would
  wait, nothing changes: with `ask_mode = none` or `hold.timeout_secs = 0` a request still runs into
  its deadline and is refused (`504`), pause or not.
- **What stays.** `block` rules block. The hard block on checksum-confirmed secrets (HUM-049,
  HUM-159) blocks as the system. Authority consistency, private-address refusal, body caps, DNS
  after the decision and the three sandbox guarantees are untouched. Every request is recorded as
  before, each passed one with its own reason `paused` (history column, `flows.paused`, audit
  `flow.decided` with `decision: paused`, `decided_by: paused`).
- **Who can set it.** Only a client of the background service socket (`0600`, with the session token), through
  the RPC `Intercept`. The proxy and the meta endpoint `humanitl.internal` hold no handle to the
  pause: nothing that arrives through the one door of the sandbox can set, extend or read it.
  `daemon/crates/proxy/tests/intercept_pause.rs` sends every plausible path and header from the
  sandbox side and finds the pause unchanged.
- **How long it lasts.** It lives only in the background service's memory and ends when the person resumes,
  when a new session starts (`SessionSettings::set`) and when the background service stops or restarts. No
  setting, file or profile makes it permanent. An orderly stop writes `intercept.resumed` with
  `daemon_stopping`; after `SIGKILL` or a crash the audit log holds `intercept.paused` without an end
  record, and the next `daemon.started` is the end, because the pause did not survive the process.
  A request that read the pause just before it was resumed may be recorded `paused` after
  `intercept.resumed`: at most the requests in flight at that moment.
- **How it shows.** The header pill reads "Decisions PAUSED" in the warning colour, and a running
  caution tape spans the window in every section (`docs/UX.md` 3.6). The app shows a pause at the
  latest one heartbeat (two seconds) after it began, the caution tape included; the background service's audit
  log records it immediately. Start and end are audit
  records (`intercept.paused`, `intercept.resumed` with the reason `requested`,
  `session_started` or `daemon_stopping`), and every client sees the change on the event stream.
- **What the agent reads.** No answer text of the proxy or of `humanitl.internal` names the pause
  (HUM-364; that no answer names a person either is HUM-401): a passed request gets the answer of its destination without an added
  header, and `/why` gives a passed request the reason `user`, the same line a request a person
  allowed gets: the pause stands in for exactly that approval (HUM-401 later makes `user` neutral
  for every flow). The pause itself is not hidden by that: an agent can infer from the
  missing wait, and from requests that now succeed, that requests no longer wait for a decision.

The pause is a decision of the person, made in advance for every request until it ends, like an
`allow` rule for `**` that cannot be saved. Whoever pauses accepts that what the agent sends in
that time leaves unseen; the recording shows afterwards what it was.

### A session without a terminal (GitHub #13)

Closing the terminal of `humanitl go` leaves its session running in the background (`terminal.on_close = "detach"`, the default,
closed to profiles in the repository): `SIGHUP` ends the command and leaves the session running in the
background service, as closing the window or the terminal pane of the app always did. `SIGTERM` still stops
it, `terminal.on_close = "stop"` restores the old behaviour, and `humanitl run` stops its session on
`SIGHUP` whatever the key says. Nothing of the claim changes:

- **Requests that wait for a decision wait as before.** A request the session holds while no terminal hangs on it waits
  until a person decides it (the app, the Decisions view of a terminal opened again, `humanitl intercept`) or its
  deadline expires; expiry is a **block** (`hold.timeout_secs`, `504`, `BlockReason::Timeout`),
  never an allow. Nobody watching never lets a request out.
- **The guarantees do not depend on a client.** The sandbox, its one door and its filter are the
  background service's; a closed terminal removes no check, and the verdict on the three guarantees was never a
  client's (HUM-585).
- **The session stays visible.** `humanitl sessions` names a running session without a terminal
  (`SandboxEvent.Status.terminal_clients`, contract 1.62), the start window of the app lists it
  under "Running" with the same mark, and the tray shows it; `humanitl go` in its folder,
  `humanitl sandbox attach` or the app open it again. A second start in another folder is
  refused with `CLI_005`, whose fix leads to the running session.
- **Waiting changes stay waiting.** When a session with a working copy ends in the background, its changes wait in
  the background service as after every other end (section 5.2); the next `humanitl go` in that folder or the
  start window asks about them before anything starts there.

### Requests Humanitl makes on its own

Humanitl sends no request to a host outside this machine unless a person switched it on (GitHub
#204). The table lists every request the background service, the command line or the app makes
without a person asking for it in that moment, with its switch. Each switch is off on a fresh
installation; the test `own_requests` in the configuration crate holds this table and the defaults
together, and the end-to-end test `no_request_on_its_own` runs a fresh background service in a
network namespace of its own that holds only loopback (GitHub #206). It fails on the first packet the
service, or a program it starts, sends to an address outside loopback, by name or as a literal
address, on the first name it looks up through Humanitl's resolver or as a packet to port 53 past
it, and when one of the service's own timers has not run through a full cycle; a test build runs
those timers in a shortened pace, a release build never does, and the test hands the service its
socket the way systemd does, so the timers that only run then run too. The namespace separates the
network only: a way over a local Unix socket to a service of the machine, such as a name cache or
D-Bus, is no packet on loopback and stays outside what the test observes; the test starts the
service without the addresses of the session and system bus. Where the system allows no
unprivileged namespace (macOS, a Linux that forbids it), the test observes name lookups only and
says so; in CI it fails instead.

| Request | Sent by | Host | When | What it sends | Switch | Default before #204 | Default now |
|---|---|---|---|---|---|---|---|
| Update check | the background service, when the app (at start, then every hour) or `humanitl settings` asks it for the update status | `api.github.com`, `github.com`, and the GitHub storage a download is redirected to (`objects.githubusercontent.com`, `release-assets.githubusercontent.com`) | at most once a day | `GET` of the latest release, its manifest and the signature, with `Accept` and `User-Agent: Humanitl/<version>`; GitHub learns the address and the installed version | `update.check` | on | off |
| Version check of agents installed in isolation, and with `install` their update | the background service, which looks once an hour whether a check is due (GitHub #203) | per installed agent the address its recipe asks for the current version: `downloads.claude.ai` (Claude Code), `releases.openai.com` (Codex), `api.github.com` (OpenCode), `registry.npmjs.org` (pi); the Antigravity CLI is never asked. A redirect is followed only to a host of that agent's recipe. With `install` the maintenance run of the update reaches the hosts of that agent's install, as `humanitl agents update` does | at most once a day per installed agent; an update only while no session runs | `GET` of that address with `Accept` and `User-Agent: Humanitl/<version>`, nothing else; the vendor learns the address, the Humanitl version and that this agent is installed, not the installed agent version. Only the version is read from the answer, nothing is downloaded or run. With `install` the update downloads as a manual update does | `agents.auto_update` (per agent `agents.<id>.auto_update`) | did not exist | off |
| Contact of the saved model server | the background service (`ProbeLlm`), when the app shows Setup, the switch is on and the saved server was not yet measured for what the step shows; with the switch off only on a click (GitHub #206) | the model server the person saved (`llm.endpoint`, the active entry of `llm.servers`) | once per change of server, key or configuration while Setup is open | at most two `GET` requests for the model list, with the stored key only to that server's origin | `llm.check_on_setup` | on as soon as a server was saved | off |

Not in the table, because a person asks for them in that moment: `humanitl update check` and "Check
now", installing an update, the probe of a model server (`humanitl llm test`, the check in the
settings, "Contact it" and "Check again" in Setup), the search for model servers (`humanitl llm discover`), the check of a decision proxy
(`egress.check`), installing or updating an agent (`humanitl agents install`, `update`), and asking
the agents' vendors for their current version (`humanitl agents status --check`, "Check for updates"
in the section Agents and in the guided setup). Also not in the table: what the proxy forwards for an agent. That is the
agent's traffic, decided by the rules and by a person, never a request of Humanitl's own.

Two more calls happen without a click and have no switch, because they are no requests of
Humanitl's: it reads the version of an agent and of the Node.js of this computer.

**What may start for that.** A setting, a search path and the `#!` line of a script are words that lead
to files of very different owners, and an agent may have written some of them. So outside a sandbox
Humanitl starts an agent or a Node.js only when no agent can change the file:

- The path is taken with every link resolved. The file and every folder above it must belong to root,
  and neither group nor others may write to any of them. Between this check and the start only root
  could put another file there.
- On macOS, files of the person below Homebrew's prefixes `/opt/homebrew` and `/usr/local` count too
  for the Node.js, unless they lie in the project folder or in a folder of `mounts.extra_rw`. The
  background service
  knows only the folders of the present profile and, at a start, of this project; a Node.js that an
  earlier session with write access to Homebrew replaced is not recognised.
- In the hardened unit (`PrivateUsers=yes`) files of root and of every other foreign account look the
  same. There the rule holds only below `/usr`, for files of such an account. That none of them is
  the person's own, the account an agent writes with, is certain.

**The version of an agent** stands in the line `agent` of the setup check (`Doctor`, which the app asks
on its own, and `humanitl doctor`). It comes from files where they name it: from the `package.json` of
an npm package, or from the name of the program's file where an installer keeps one file per version.
Only a version number is taken from them, and a `package.json` that is a link, no regular file, or
larger than 1 MiB is not read. Otherwise Humanitl asks the program (`<agent> --version`), but only a
native program that passes the rule above, without Homebrew's exception. For every other program the
line says where it lies and that its version was not checked; that is no finding and stops nothing.
Humanitl cannot see or decide whether a third-party program contacts the network when it is asked. It
starts it in the folder `/` with an environment that holds only the switches the vendors document
against update checks and side traffic, the same
ones the adapters set for a session: `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`,
`DISABLE_UPDATES=1`, `OPENCODE_DISABLE_AUTOUPDATE=true`, `OPENCODE_DISABLE_MODELS_FETCH=true`,
`PI_OFFLINE=1`, `PI_SKIP_VERSION_CHECK=1`, `PI_TELEMETRY=0` and `AGY_CLI_DISABLE_AUTO_UPDATE=true`.
Codex's switch is a setting in its own configuration file (`check_for_update_on_startup`), which
the probe does not write; what a program does beyond its documented switches is outside
Humanitl's control.

**The version of the Node.js** (`node --version`, #307) is needed for an agent from an npm package, which
runs on the Node.js of this computer. Humanitl compares it with the one the package asks for: in the
status, in the start proposal, before a session and with an installation.

- Anything else on the way is unknown: an empty or relative entry of the search path, one that leads
  into the project, a `node` in a folder that fails the rule, a folder the sandbox does not get from
  this computer. A folder that can be read and holds no `node` is passed over, whoever may write to it. An
  unknown Node.js is never started and never stops an installation or a session.

The program gets an empty environment, `/` as its folder and five seconds; at most 4 KiB of its answer
are read, and only a version number is taken from it. The answer is kept for a minute.

**The tools of the system** are the programs Humanitl starts without a person naming one: `bwrap`,
`systemctl`, `systemd-run`, `journalctl`, `secret-tool`, the programs of the isolation level "Own kernel",
`tar` and `cp` for an update from the archive, `pkexec` with `apt-get` or `dnf` for a package, and `xdg-open` for
the address of a login. The background service and the command line look them up by one rule
(`humanitl_config::system_tool`): the search path is walked in its order, and the first program counts that the
account Humanitl runs as cannot change. Neither the folder that holds the name, nor the file it leads to, nor
any folder or link on the way may belong to that account, be writable for everybody or for a group of that
account.

- An entry of the path that is empty or relative never counts. An entry that is itself a link stands for the
  folder it leads to, and the program is started from there.
- Where no such program lies there is none. The finding names the first one that was passed over and says to
  install the package of the system. Where the `bwrap` found is too old for something, the finding names one
  that was passed over before it as well. On the line `bwrap` `humanitl doctor` names it beside a good one
  too, as an information.
- A POSIX access control list is not taken apart: a file or folder that has one, and whose group bits (then the
  mask of the list) allow writing, counts as open to the account.
- In a folder with the sticky bit only the owner of an entry or of the folder can replace the entry. There the
  group does not count, and the entry has to belong to the owner of the folder; so a multi-user Nix store, which
  is open to its build group, holds tools of the system.
- In the hardened unit (`PrivateUsers=yes`) foreign groups cannot be told apart. A folder open to such a
  group counts as open to the person when the person is in any foreign group. So a folder has to belong to root alone, as
  `/usr/local/bin` does on Debian 13. Where it is open to a group such as `staff`,
  `sudo chmod g-w /usr/local /usr/local/bin` lets its programs count.
- The search runs each time a tool is needed, never once for the life of the background service: a package
  installed while it runs counts at the next use, and a program whose folder became open to the account in
  the meantime is no longer started.
- `gpg`, which checks a vendor's signature, follows the same rule at its two places, `/usr/bin` and
  `/usr/local/bin`.
- Root can change every program, so for root there is none. Humanitl is not made to run as root; the finding
  says to start it as your own user.

Not read are access control lists that are no part of the mode: those of NFSv4 and those of macOS (`chmod +a`).
On macOS every group counts as one of the account, and the programs Humanitl starts there have fixed places in
folders of the system.

Programs a person built below their home folder, Linuxbrew and a single-user Nix store, whose folders belong to
a person, hold no tools of the system. A path a person sets for a program of the level "Own kernel"
(`sandbox.qemu.*`) is used as it stands; the profile in the repository cannot set one. The editor and the app
come from the person's own search path, as in their shell. A tool gets an environment of its own with only what it
needs: `secret-tool` the session bus, the runtime folder and the home folder, `journalctl` (always
without a pager) and `pkexec` the terminal and the language besides the session. `tar` starts no other program,
because Humanitl unpacks the gzip itself. `xdg-open` looks for the browser the person chose; it gets the person's
environment without the variables that steer the loader, and the search path without the folders the account can
change. A browser named in `BROWSER` is the person's own choice, like the editor.

A person who had `update.check = true` in `config.toml` keeps the daily check; only the default
changed. Until the onboarding asks the question once (GitHub #190), the start window shows a quiet
"Check for updates" action as long as `update.check` is off and nobody has set it; the action asks
once, now, and switches nothing on.

### Updates from inside the app

Since HUM-382 the background service can ask GitHub at most once a day whether a newer release exists,
and installs one when a person clicks "Update" (or runs `humanitl update apply`). Since GitHub #204
the daily question is off until a person switches `update.check` on; then it is the one connection
the background service makes for itself unprompted (see
[Requests Humanitl makes on its own](#requests-humanitl-makes-on-its-own); the others, each on
request, are listed under "Cloud lock"). It is not part of the sandbox's door: it uses its own
connection stack with the egress `Direct` (the same construction as the endpoint probe), never the
proxy the agent talks to, and no request of the agent can trigger it.

**What is contacted.** `https://api.github.com/repos/nurkert/Humanitl/releases/latest` for the
latest release, then the release's files under
`https://github.com/nurkert/Humanitl/releases/download/`, and the storage GitHub redirects a
download to (`objects.githubusercontent.com`, `release-assets.githubusercontent.com`; a redirect
anywhere else, or over plain HTTP, is refused with `UPDATE_001`). The requests carry the address,
`Accept` and `User-Agent: Humanitl/<version>`, nothing else: no identifier, no configuration, no
statistics. GitHub learns the IP address and the installed version, as with any download.

**How the signature binds an update to the key.** The release pipeline writes one manifest per
installable file (`update-macos.json` for the zip, `update-linux-x86_64.json` for the archive,
`update-linux-x86_64-appimage.json` for the AppImage) with `version`, `url`, `sha256`, `size` and
`min_os`, and signs its exact bytes with Ed25519 (`openssl pkeyutl -sign -rawin`) using the
repository secret `HUMANITL_UPDATE_SIGNING_KEY`
([`packaging/release/sign-update.sh`](../packaging/release/sign-update.sh)). The step checks that
the secret matches the public key built into the background service before it signs; a tag build without the
secret fails. The background service verifies the signature against `RELEASE_KEY` in
`daemon/crates/proxy/src/self_update.rs` (raw 32 bytes, base64) with the Ed25519 implementation of
the TLS stack it already ships (ring through rustls) before it reads a single field. Then:

- the version must be of the form `MAJOR.MINOR.PATCH`, equal to the release tag, and newer than
  the highest of three: the running background service, what is installed at the target now (the bundle's
  `Info.plist` on macOS) and the highest version this background service ever installed there, kept in
  `update-installed.json` under the data directory. The record is written before the swap; if it cannot be written, nothing is swapped, and a failed swap resets it. A replayed older
  manifest is refused, also while the restart after an update still waits for a session to end;
- the URL must lie under `https://github.com/nurkert/Humanitl/releases/download/` after `..`
  segments are resolved, without user info, query or fragment, and it must be exactly
  `…/download/v<version>/<file>` with the file name of the manifest's kind
  (`Humanitl-<version>-macos.zip`, `humanitl-<version>-linux-x86_64.tar.gz`,
  `Humanitl-<version>-x86_64.AppImage`), so a signed manifest of one kind or release never stands
  in for another;
- the download is counted and hashed while it is written; one byte more than `size` aborts, and a
  different SHA-256 refuses (`UPDATE_003`);
- `Apply` checks the manifest afresh and refuses when it now names another version than the one the
  person was offered.

**How it is installed.** All work happens in a `0700` directory under the runtime directory, which
is removed afterwards. On macOS the zip is unpacked with `ditto`, the app must pass
`codesign --verify --deep --strict`, carry the entitlement
`com.apple.security.files.user-selected.read-only` and the manifest's version in its `Info.plist`,
like `packaging/macos/build-app.sh` checks; the copy placed next to the target is checked again.
An AppImage is replaced or restored only at a path the background service trusts: the one `humanitl daemon install` recorded from the AppImage itself (`<data_dir>/appimage-path`, `0600`) or one the background service installed before; any other path in a request is refused with `UPDATE_004` before anything on disk changes. An unpacked archive must hold exactly `humanitl-<version>-linux-x86_64/` with the three programs
and the app; an AppImage is taken as the signed bytes. Then the target is renamed to
`.previous`, the new one moved into place, and `.previous` removed only after that succeeded; if
the second step fails, `.previous` is moved back (`UPDATE_005`). A swap that stopped halfway
(target missing, `.previous` present) is restored before anything else, under the lock of `Apply`
and before any request to GitHub, with the target taken from the path of the running installation; `.previous` is never
deleted while the target is missing, and if it cannot be moved back the update refuses. A bundle under `/Volumes`, in App
Translocation, a build tree or a folder this user cannot write is never touched (`UPDATE_004`).
The download by the background service carries no quarantine flag, so Gatekeeper does not stop the new app;
the signature check above replaces it for this one path, and the ad-hoc code signature only proves
that the bundle is intact, not who built it.

**Packages.** A package from the APT or dnf repository is never replaced by the background service. The app
runs a fixed argument vector without a shell, `pkexec apt-get install --only-upgrade -y humanitl`
or `pkexec dnf upgrade -y humanitl`, and only if the background service named exactly this vector; polkit asks
for the administrator password and the package manager verifies its repository signatures. The
background service does not run `pkexec` itself: as a user service it has no polkit agent of the session. The
AUR, a package installed from a file and a machine without `pkexec` get the command to copy
(`UPDATE_004`); no AUR helper is ever run.

**The restart.** After a swap the app restarts the background service through the existing retire-if-idle path:
the background service ends only when no start holds a claim and no sandbox runs, so an agent session is never
cut off without the existing second answer. A restart that fails is shown in the status bar and
nothing is relaunched; a session that holds the background service is no failure, the new app then offers the
existing restart button. An AppImage refreshes its copy of the background service on every start
(`humanitl daemon install --refresh`); since HUM-382 that switches the copy and restarts only after
`retire-if-idle` answered `retired` (or no background service runs; a background service older than contract 1.19 only when
a fresh `Sandbox(Status)` shows no session), so relaunching the new AppImage never ends
a session. The app of an unpacked archive finds its command line at `<root>/bin/humanitl` beside
`<root>/app`, with the same ownership check as the other places.

**What this does not cover.**

- A stolen release key signs malicious updates that every installation accepts. The key lives only
  as a repository secret, is visible only to the two signing steps of `release.yml`, and is never
  printed. A new key needs a release that ships the new public key, signed with the old one.
- A GitHub account taken over without the key cannot ship an update of its own. What it can do:
  withhold updates or break the check (`UPDATE_001`); serve an older signed manifest (refused as not
  newer than the installed version floor); serve a signed manifest under the wrong tag (refused,
  version and tag must match) or under the wrong kind (refused, the file name is bound to the
  manifest); delete a release so the previous one becomes "latest" again (refused as not newer);
  and learn which addresses run which version.
- The check reveals to GitHub that a Humanitl installation exists at this address and which
  version it runs.
- A package from the APT or dnf repository is as trustworthy as that repository's signing key;
  the app only starts the package manager.

**How to switch it on and off.** Off is the default since GitHub #204. `update.check = true` in
`config.toml`, or the switch "Check for updates automatically" in the settings, turns the daily
check on; `false` turns it off again. While it is off, the background service connects only when
someone asks explicitly (`humanitl update check`, "Check now"). The key is closed to profiles in
the repository.

### Service hardening

The systemd unit (`packaging/systemd/humanitld.service`) runs as a user service, never as a system
unit, and is hardened as far as the sandbox backend allows (HUM-053): `NoNewPrivileges`,
`PrivateTmp`, `ProtectSystem=strict` with `ReadWritePaths` for the data, config and runtime
directories, `PrivateIPC`, `PrivateMounts`, `PrivateUsers`, `ProtectClock`,
`ProtectControlGroups`, `ProtectProc=invisible`, `KeyringMode=private`,
`LockPersonality`, `RestrictRealtime`, `RestrictFileSystems=~@privileged-api`,
`CapabilityBoundingSet=CAP_SYS_ADMIN`, `SystemCallFilter=@system-service @mount @sandbox sethostname`,
`SystemCallFilter=~@module`
and `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK`. Every child of the background service
inherits these restrictions, the sandbox and the agent included; they add to the three guarantees
and replace none of them.

Deliberately **not** set, each measured: `RestrictNamespaces` (the sandbox needs namespaces),
`ProtectKernelTunables`, `ProtectKernelLogs` and `ProtectHostname` (the sandbox could no longer
mount its own `/proc`), `RestrictSUIDSGID`, `MemoryDenyWriteExecute` (inherited by the agent; node
and every JIT runtime dies at start), `SystemCallArchitectures=native` (the shim dies when it
checks its own filter), `PrivateDevices` (no terminal for the agent), `ProtectHome` and, since HUM-529,
`ProtectKernelModules`: it put a read-only tmpfs over `/usr/lib/modules` in the background service's mount
namespace, bubblewrap carried that mount into every sandbox with its recursive bind of `/usr`, and
the shim refused it as a mount outside the plan (`SANDBOX_049`); with Humanitl 0.4.0 no session
started through the background service, and the isolation level "Own kernel" lost the modules of its guest kernel
(`SANDBOX_045`). A user service has no `CAP_SYS_MODULE` and loads no module anyway;
`SystemCallFilter=~@module` keeps `init_module`, `finit_module` and `delete_module` denied for the
background service and every child.
`ProtectHome=read-only` does not fit projects under `$HOME` that are mounted writable; the background service
runs as the same user anyway. `ProtectSystem=strict` makes everything outside `$HOME` and the
runtime directory read-only: a project outside `$HOME` is read-only in the sandbox until the human
adds an own `ReadWritePaths` line ([`INSTALL.md`](INSTALL.md)).

**Ubuntu with restricted user namespaces (GitHub #343).** Where AppArmor gives user namespaces only
to programs with a profile (`kernel.apparmor_restrict_unprivileged_userns = 1`, the default since
Ubuntu 23.10), the service manager of a user gets none, and the unit loses the lines that need one:
`PrivateUsers`, `PrivateTmp`, `PrivateIPC`, `PrivateMounts`, `ProtectSystem=strict` with
`ReadWritePaths`, `ProtectClock`, `ProtectControlGroups` and `CapabilityBoundingSet`. There the
background service sees the system's `/tmp` and IPC objects and is kept from system files only by the
rights of the user account, like any other program of that account. `NoNewPrivileges`, both system call
filters, `RestrictAddressFamilies`, `RestrictFileSystems`, `ProtectProc`, `KeyringMode`,
`LockPersonality` and `RestrictRealtime` stay. `humanitl doctor` says so in its line `systemd_user`.
The sandbox itself is the same: the three guarantees do not rest on the unit, and the agent still
cannot create a user namespace of its own.

The AppArmor profile that lets the sandbox start there confines nothing. It gives `humanitl`,
`humanitld` and every program they start outside the sandbox the right to create user namespaces. The
restriction stays for programs that do not go through Humanitl: `bwrap` started by another program
stays blocked. It is no barrier inside one account: a program that already runs as the same user can
reach the right through Humanitl, with the `.deb` as well. The right gives no root and no way out of a
sandbox. The `.deb` names two files that only root can replace. An installation without root needs a
profile for files in a folder of the person, and another program of the same account can also replace
those; the command that writes the profile says so.

**The isolation level "Own kernel" under the unit (HUM-434, HUM-444).** No property of the unit is loosened for
it, and none for bubblewrap. Every property with a mount namespace of its own (`PrivateTmp`,
`ProtectSystem`, `PrivateMounts`, `ProtectClock`, `ProtectControlGroups`, `ProtectKernelModules`,
`PrivateIPC`, `PrivateUsers`; in a user unit each implies a private user namespace) puts the
background service into a user namespace of its own, and loosening them for a backend would undo most of the
hardening. The helper processes of a micro-VM therefore never run as children of the background
service: it starts them as one transient unit of the user's service manager
(`systemd-run --user`, the program behind `/usr/bin/env -i` with exactly the environment the background
service gives it, never the service manager's), with a hardening of its own
([section 14](#14-linux-qemu-micro-vm-own-kernel)). The unit is named `humanitl-<session>`, ends with the
background service (`BindsTo`) and as a whole (`KillMode=control-group`).
Stopping a session stops its unit as well; no unit lingers after logout, and the background service never
enables linger. A user service manager that does not answer, is older than systemd 254 or lacks
`systemd-run` stops the start with `SANDBOX_050`. What this costs: a compromised background service can start
a transient unit of the user, outside its own hardening ([`THREAT-MODEL.md`](THREAT-MODEL.md)).
Because the unit's processes are no children of the background service, they inherit nothing: their
descriptors travel through a socket of the session, `0600` in a `0700` directory of its own, that
accepts exactly one connection, of the background service's uid (`SO_PEERCRED`) naming a one-time token of 128
bits, and closes before anything is checked. The background service removes the socket file before it
sends any descriptor. The same path serves a background service started from a terminal, so one way is
tested everywhere.

**Socket activation.** The package ships `humanitld.socket`: systemd binds
`$XDG_RUNTIME_DIR/humanitl/daemon.sock` with mode `0600` in a `0700` directory and hands the
descriptor to the background service. The background service takes it only when `LISTEN_PID` names itself, exactly one
socket was passed, and it is a listening Unix stream socket at exactly the path the clients look
for; otherwise it does not start (`DAEMON_013`). It removes `LISTEN_PID`, `LISTEN_FDS` and
`LISTEN_FDNAMES` from its environment before the first thread, and neither the sandbox backend nor
the agent inherits the listening socket. The token is still written by the background service itself, and
without the token the service accepts no call.

**Fuzzing.** Six cargo-fuzz targets run nightly for ten minutes each
(`.github/workflows/fuzz-nightly.yml`, HUM-056): the HTTP request path, the body decoder (gzip,
deflate, brotli), the chunked decoder, the rules YAML parser, the flow filter language and the
audit verifier.

## 7. The rules engine

Rules are an ordered list; the first match wins; the default is `ask`. Session rules (in memory,
`expires: session`) are evaluated before persistent ones, so a decision just made applies at once.
The field reference is [`reference/rules.md`](reference/rules.md). The traps are all known and all
tested (ESC-4):

- **Normalisation before comparison.** Host names are converted to A-labels (Punycode) with
  `idna::domain_to_ascii`, lower-cased and stripped of a trailing dot. `API.GITHUB.COM.` matches
  `*.github.com`.
- **Globs work on labels, not characters.** `*` is exactly one label, `**` one or more.
  `*.github.com` matches `api.github.com`, but **not** `github.com` itself and **not**
  `a.b.github.com`. A substring comparison would be the classic hole: `evil-github.com` and
  `github.com.evil.io` never match.
- **Internationalised names look like others.** `xn--80ak6aa92e.com` renders in many fonts as
  `аpple.com` with a Cyrillic "а". The window always shows the A-label form and the identity from
  the bundled catalogue next to it.
- **IP literals never match a host glob.** They need an explicit rule with `host: "ip:192.168.1.50"`
  or `host: "cidr:192.168.0.0/16"`.
- **Private ranges are refused.** If a name resolves to RFC 1918, `127/8`, `169.254/16` (including
  `169.254.169.254`, the cloud metadata address), `100.64/10`, `0/8`, `192.0.0/24`, `198.18/15`,
  `240/4`, `::`, `::1`, `fc00::/7`, `fe80::/10` or `fec0::/10`, the connection is refused unless the
  matching rule carries `allow_private: true`. The same holds for IPv6 addresses that embed such an
  IPv4 address in a fixed pattern (IPv4-mapped, IPv4-compatible, IPv4-translated, NAT64
  `64:ff9b::/96`, 6to4 `2002::/16`, ISATAP) and for Teredo (`2001::/32`) and local NAT64
  (`64:ff9b:1::/48`), whose embedded address cannot be read unambiguously. 6rd has no fixed prefix
  and is not recognised.
- **Authority consistency.** After TLS termination the `Host` header or `:authority` of every
  request is compared with the `CONNECT` target and the SNI. A mismatch is blocked without asking
  (`BlockReason::AuthorityMismatch`, `403`): the defence against domain fronting.
- **DNS after allow.** See below.
- **WebSocket.** An upgrade matches only a rule that carries `upgrade: websocket`; otherwise `ask`.
  The window says before approval that frames are recorded and do not wait for a decision.
- **Redirects inherit nothing.** A `301` or `302` makes the client send a new request to a new
  destination, which runs through the rules again.
- **Unknown methods lead to `ask`**, never to `allow`.
- **A rule that cannot be read never widens what is allowed (HUM-561).** It costs only itself; the
  other rules apply. Because the first match wins, every rule shields the rules below it, the
  bundled ones included, so simply dropping a `block`, `ask` or `redact` rule could let a broader
  `allow` below it decide. In its place therefore stands, until it is fixed, the rule itself when
  its action and match could be read (a block stays a block, without an end), or else `ask` for its
  host (ordinary requests and WebSocket upgrades), or for every host and address when the host
  could not be read; a readable `expires: session` keeps the session rank. Only an `allow` rule is
  simply left out. Because the replacement is not listed, a change that would put a rule above it
  is refused (`RULES_009`) until the entry is repaired. Nothing is blocked that you did not block. The entry stays in `rules.yaml` and
  is written back in its place; a file that cannot be read as a whole is not written at all.
- **No rule lifts the hard block.** With `hold.hard_block_checksum_secrets` on, a request carrying a
  checksum-confirmed secret does not leave unchanged: an `allow` rule and the LLM passthrough block
  it as the system (`BlockReason::Secret`, `403`); without a rule it waits for a decision, and `Decide(Allow)`
  ends with `HOLD_004`. It leaves only edited, and only when a second scan of the edited version
  finds no such secret any more (HUM-049, HUM-159). The check sits in the background service, not in the window.
  An overlapping finding never removes a checksum-confirmed finding: a user term
  (`findings.user_terms`) or a known secret over the same bytes is reported next to it, never in
  its place (#96). Two exceptions are the user's own: a value whose hash the user has put on
  `findings.ignored_hashes` is no finding, a checksum-confirmed value included, and that key is
  denied to profiles in the repository; and the user's own model access key is no finding in the header
  its mask names on a request to its own inference endpoint
  ([section 5.1](#51-the-llm-passthrough)).

**DNS after allow (ADR-006).** A host name carries up to 63 bytes per label and 253 in total.
Whoever has `ZGllcyBpc3QgZWluIGdlaGVpbW5pcw.attacker.example` resolved has transmitted the data as
soon as any resolver asks: the attacker's authoritative server sees the query even if no HTTP
connection follows. A proxy that resolves **before** a human decided is the exfiltration channel
itself. Humanitl therefore holds requests on the host name as a string. It resolves only after
`allow`, exactly once, through the `Resolver` port, never through the system resolver of an HTTP
connector; behind the port the system's name service answers or, when `resolver.nameserver` is
set, hickory asks exactly that server. The address found is pinned to the connection
(`Egress::connect(authority, Some(ip))`), so a second lookup cannot return another target (DNS
rebinding). The domain preview in the window fetches nothing from the network; it comes from a
bundled catalogue.

*Check.* `humanitl rules test https://api.github.com/repos/x/y` prints the matching rule and exits
0 (allow), 10 (block) or 11 (ask). ESC-4 runs the full table. ESC-3 observes on the host that no
lookup happens for a name that waits for a decision before the decision: the session's background service asks a recording name server
(`tests/escape/dns-stub.py`) through `resolver.nameserver`, and `dns_not_before_decision`,
`dns_after_allow_once` and `meta_no_dns_lookup` read its log (HUM-115). The system name service
hangs off the same single call site after the decision; `daemon/crates/proxy/tests/dns_after_allow.rs`
proves it in the background service.

## 8. The audit log

Recording is local: flows, decisions and bodies in SQLite at `$XDG_DATA_HOME/humanitl/humanitl.db`,
large bodies content-addressed under `$XDG_DATA_HOME/humanitl/blobs/<hex[0..2]>/<sha256>`, and in
addition the log `$XDG_DATA_HOME/humanitl/audit/audit.jsonl` (HUM-050). Every record is one line of
canonical JSON with `seq`, `ts`, `session`, `kind`, `data`, the predecessor's hash (`prev`) and its
own `hash`, sealed with HMAC-SHA256. Bodies, headers, plain-text values of findings and the note of
a block never stand in the log; the path of a request only as SHA-256; the host in plain text.
A flow whose way to the target fails (DNS, connect, TLS, private address, timeout, or the decision
proxy behind closing without an answer) ends with `flow.failed`, which carries only the flow and the
reason `upstream_*` that the agent also reads in its `502` (HUM-565); without it such a flow ended
after `flow.decided` without a result. `session.ended` counts these records in its field `failed`
(#145): the number of `flow.failed` records the audit sink wrote for the session, not the number of
flows that failed. A flow whose `Failed` event falls into a gap of the sink (`audit.events_dropped`,
point 2 below) has no `flow.failed` and is not counted, so `failed` is a lower bound. A
`session.ended` written before #145 has no `failed` field; it verifies and exports unchanged, and
nothing reads the missing field as `0`.

The HMAC key lives at `$XDG_DATA_HOME/humanitl/keys/audit.key` (`0600` in a `0700` directory,
refused with `AUDIT_005` if others can read it or it belongs to another user). **Head anchoring:**
every `audit.anchor_every` records (default 100) and when the background service stops, an anchor stands in the
file **and** the same one in the table `audit_anchors` of `humanitl.db`. Whoever changes only the
file fails at the database; whoever changes both also needs the key. Both places are on the same
machine. If `audit.jsonl` ends before an anchor from `audit_anchors` at start, the background service starts
anyway, reports `AUDIT_007`, and continues the chain behind the last anchor with `audit.resumed`;
`verify` keeps reporting the gap. If the end itself does not fit (a last record that does not match
hash or key), the background service does not append (`AUDIT_001`).

### What the chain proves

It proves that since the last anchor was set, no record up to that anchor was changed, removed or
reordered without `verify` reporting it, as long as the attacker does not have the HMAC key.

It does **not** prove:

1. that the background service wrote honestly. A manipulated background service logs what it wants;
2. that no events are missing that were never written. A background service killed hard can write half a last
   line; the next start puts it aside (`AUDIT_002`). Flow events the audit sink loses because it
   fell behind the event broadcast are not in the log either; at about the point where they went
   missing the chain holds an `audit.events_dropped` record with their number, so the gap itself
   is signed (HUM-564,
   `docs/THREAT-MODEL.md` K-38);
3. that the last up to `anchor_every` records after the last anchor were not truncated. A cut
   exactly on an anchor leaves a valid, shorter chain; `verify` warns only about unanchored records
   behind it (`UnanchoredTail`). A background service that stops in order anchors its last record;
4. anything against an attacker who has the key. A process running as the **same user** has key,
   file and database and can rebuild chain and anchors.

Stronger guarantees need external anchoring (post-MVP).

**Retention: delete, never rewrite in the middle (HUM-157, HUM-194).** `audit.retention_days` and
`audit.max_bytes` default to `0`, and then the chain keeps every record. With either set, a daily
run deletes records at the **start** of the chain, oldest first, after verifying the whole chain
(**a chain that does not hold is not shortened**, `AUDIT_001`), appends a sealed `audit.pruned`
record naming number and hash of the last deleted record followed by an anchor, and rewrites the
file. `audit_anchors` is never shortened. `verify` accepts a start other than 1 only when an
`audit.pruned` names exactly that cut; otherwise it is a `SeqGap`. What stood in deleted records
the chain no longer proves; an export is the only copy. With a byte limit, the **amount** of records
decides how long a record stays, so an agent with many requests can push earlier records out
faster, but never unnoticed.

**Recording outage (HUM-250).** If the recorder cannot open or write its database (disk full,
locked, read-only), every client gets `RECORDER_001` or `RECORDER_003` once per cause, a client that
connects during the outage gets them first, and the window marks every card that is not recorded
and pauses the first approval of the session. Traffic is not stopped by the outage; the statement
"both are recorded" is then visibly false, not silently false. `RECORDER_005` ends the outage.

*Check.* `humanitl audit verify` asks the background service, which verifies with key and anchors (HUM-156); the
CLI and the audit screen see the same chain with the same strength and head hash. Without a
background service, `humanitl audit verify --file` checks chain and canonical form **without key and anchors**
and says so (`no HMAC key (file mode)`, `no anchors (file mode)`). `humanitl audit export` checks
nothing; it copies or formats, so that even a broken log can be handed over as evidence (HUM-214).
ESC-5 runs `audit_delete_is_detected` and `audit_truncate_is_detected` against a real background service; limit
3 stands as its own test (`truncate_above_last_anchor_not_detected_documented`).

## 9. What we verify in CI

The guarantees in this document can be checked, not only read. Three ways to look, from the
quickest to the most thorough:

**1. The exact command line.** The complete isolation policy is one bwrap call. It is shown in the
window (Sandbox, Isolation, "Show command line") and on the command line:

```sh
humanitl sandbox argv
```

Whoever wants to know what is bound reads the `--bind` and `--ro-bind` arguments; whoever wants to
know what is not bound looks in vain for `/run/user`, `.ssh` and `docker.sock`.

**2. The checks.**

```sh
humanitl sandbox check           # three checks, evidence from a running sandbox
humanitl sandbox check --json    # the same, machine-readable
```

The checks read `/sys/class/net` and `/proc/net/dev`, walk the filesystem for sockets **inside**
the sandbox, and read the `Seccomp:` line from a child that carries the filter. If a check fails, the session is stopped
and its state is `failed`; there is no "start anyway".

**3. The escape tests** ([`tests/escape/`](../tests/escape/)). They run in the CI job
`escape-tests` on every issue branch and on `main`, and locally with `make escape`. The same
suites run against the isolation level "Own kernel" in the CI job
`escape-tests-qemu` (HUM-445, `HUMANITL_ESCAPE_BACKEND=qemu`), with root in the guest and next to
the KVM tests of the CI job `kvm-tests`; a backend is admissible only when every
probe is green against it, and a run that cannot start the backend is an error, never a pass or a
skip:

| ID | File | What it shows |
|---|---|---|
| ESC-1 | [`esc-1-sockets.sh`](../tests/escape/esc-1-sockets.sh) | socket families and types, `io_uring`, x32, interfaces, routing, capabilities, `Seccomp: 2` for every process, PID 1, refusals reported |
| ESC-2 | [`esc-2-mounts.sh`](../tests/escape/esc-2-mounts.sh) | mount surface, exactly one socket, no host `/proc`, hostname, the shim as PID 1 with `Seccomp: 2`, no socket of a helper process |
| ESC-3 | [`esc-3-egress.sh`](../tests/escape/esc-3-egress.sh) | no egress without the proxy; through the proxy every request no rule decides lands in the queue (`allow` rules and the LLM passthrough skip it); no DNS before the decision, proven on the host at the log of a recording name server |
| ESC-4 | [`esc-4-rules.sh`](../tests/escape/esc-4-rules.sh) | the rule table including homograph, IP literal, WebSocket and body cap |
| ESC-5 | [`esc-5-filesystem.sh`](../tests/escape/esc-5-filesystem.sh) | symlink marking, masked paths, OSC 52, audit tampering, a session with a working copy never writing to the project (HUM-350) |

Besides the escape tests, CI runs the conformance matrix of real clients through the proxy
(`daemon/crates/proxy/tests/conformance.rs`), the backpressure load test (1000 flows in 10 s), the
check that the shim is static and under 2 MB, and nightly fuzzing.

## 10. Reporting a vulnerability

Please do **not** report a security problem as a public issue.

Contact: see GitHub security advisories for this repository (private vulnerability reporting).

Report form: <https://github.com/nurkert/Humanitl/security/advisories/new>

- **What helps:** the affected version, the sandbox profile (`humanitl sandbox argv`), a minimal
  reproduction and, if possible, the observation as an escape-test probe in the style of
  `tests/escape/`.
- **Response:** acknowledgement within 72 hours, assessment within seven days.
- **Disclosure:** coordinated disclosure after 90 days or when a fix is available, whichever comes
  first. If you want to publish earlier, please say so in the report.
- **No bug bounty.** This is a single-maintainer project under GPL-3.0. Credit in the changelog
  below is gladly given, by name; money is not.

## 11. Changelog of security-relevant changes

Every security-relevant change to the shim, the mount allowlist, the seccomp filter, the
passthrough or the tamper-evident log gets a line here and in the change history of
[`THREAT-MODEL.md`](THREAT-MODEL.md#change-history).

| Version | Change |
|---|---|
| 0.1.0 | Initial release. |
| 0.1.0 | Several saved model servers with one keyring item each; only the active origin gets a key and the passthrough (HUM-289). |
| 0.1.0 | The session's first process takes the background service's pseudo-terminal as controlling terminal; `--new-session` stays. A caller's command gets the adapter's contribution and the configured agent on `PATH`, never a bind of its own (HUM-280). |
| 0.1.0 | OpenCode no longer asks before `webfetch` and `bash`; the proxy is the one place that asks. Its `bash` waits as long as a request that waits for a decision (HUM-308). |
| 0.1.0 | A `br` body with the large-window marker (outside RFC 7932) is not decoded but reported as a gap; five bytes of it made the decoder reserve 512 MiB, up to 1 GiB, outside the decompression budget (HUM-425). |
| 0.1.x | Further shells next to the agent: the background service asks PID 1 over an unnamed `SOCK_SEQPACKET` pair only it and PID 1 hold; the shim forks the shell from inside with the agent's filter on top, proven by a refused `AF_UNIX`; at most four, ending with their process or the sandbox (HUM-299). |
| 0.1.x | The stream mode of the terminals: the shim opens the pseudo-terminals of the agent and of every further shell, and the background service talks to them over one stream socket in frames with fixed maximum lengths, oversized frames, unknown kinds and unknown ids dropped; the stream carries no byte for the proxy, the agent's filter refuses `AF_VSOCK` and `AF_UNIX`, and the end of the stream ends the sandbox (HUM-443). |
| 0.1.x | pi loads the extension `pi-web-access` installed with `npm install -g` (`agent.pi.web_access`, default `auto`, closed to profiles in the repository); its requests go through the proxy like every other (HUM-309). |
| 0.1.x | macOS: the working copy on an APFS clone, masks removed from the clone and denied in it, the real project sealed, the clone renamed before it is read, and a failed clone that is never silent: `auto` warns with `SANDBOX_033`, an explicit `disposable` refuses with `SANDBOX_030` (HUM-374, K-24). |
| 0.1.x | Updates from inside the app: a daily check of GitHub (`update.check`, default on), manifests signed with Ed25519 and checked against a built-in key, size and SHA-256 checked while downloading, code signature and version checked before an atomic swap with restore; APT and dnf packages through `pkexec` and their package manager (HUM-382, [Updates](#updates-from-inside-the-app), K-25). |
| 0.1.x | Pausing decisions: requests that would wait for a person pass with the reason `paused` while a person keeps the pause on (no change without a hold deadline); block rules, the hard block, the sandbox and the recording stay; settable only over the background service socket, never from the sandbox; ends on resume, with the next session and with the background service; start and end in the audit log (HUM-407, [Pausing decisions](#pausing-decisions), K-26). |
| 0.1.x | The shim takes a lifeline (`--lifeline-fd`, the read end of a pipe only the background service writes; `POLLHUP` ends the sandbox as on `SIGTERM`) and the agent's environment as a sealed memfd (`--env-fd`, never in `argv`); the agent inherits neither (HUM-430, [section 4](#the-lifeline-and-the-environment-through-descriptors-hum-430)). |
| 0.1.x | macOS: Seatbelt as the sandbox backend, a generated SBPL profile per session, the three guarantees restated and measured by the shim; the background service as a launchd agent; socket and token under `~/Library/Application Support/Humanitl/run` (HUM-323, HUM-327, [section 12](#12-macos-seatbelt-instead-of-bubblewrap)). |
| 0.1.x | Linux: Podman as a second sandbox backend, isolation level "Namespaces" (rootless, runtime `crun`), not admitted: every start refuses it with `SANDBOX_048` until HUM-448; only the escape suite and the tests start it. Every configuration source the background service does not write is cut off, the environment goes only through the sealed memfd, the container ends through the engine and the lifeline (HUM-433, [section 13](#13-linux-podman-removed), K-27). |
| 0.1.x | The escape suite runs against every backend; the CI job `escape-tests-podman` runs it against Podman through `escape-launch --backend podman`, with a hostile engine configuration planted on the runner (HUM-435, [section 9](#9-what-we-verify-in-ci), K-27). |
| 0.1.x | Linux, Podman: an image as the root of the sandbox, pinned by digest and checked before every start (`SANDBOX_043`), never pulled by a start; `humanitl sandbox image pull` pulls on request, directly and not through the proxy, and says so first; project, door, CA, shim and session files come from the host, and ESC-2 checks the CA by device and inode (HUM-439, [section 13](#13-linux-podman-removed), K-28). |
| 0.1.x | Linux: Podman admitted at the isolation level "Namespaces" (`podman/crun`) after `escape-tests-podman` was green on `main`; a person chooses it with `sandbox.backend = "podman"` or `--backend podman`, `auto` stays bubblewrap, and the isolation level "Own kernel" (backend `qemu`, ADR-0021) stays refused with `SANDBOX_048` until HUM-449 (HUM-448, [section 13](#13-linux-podman-removed), K-27). |
| 0.1.x | Linux: the isolation level "Own kernel" (backend `qemu`, ADR-0021) admitted after `kvm-tests` and `escape-tests-qemu` were green on `main` with the working copy in the guest (HUM-446) and the probes with root in the guest (HUM-445), in ten consecutive runs in which both jobs ran (43624997550, 43630993303, 43638237420, 43641769840, 43646599744, 43648968241, 43656202366, 43661904978, 43669712307 and 43673927540); a person chooses it with `sandbox.backend = "qemu"` or `--backend qemu`, `auto` stays bubblewrap, and a missing prerequisite refuses the start with `SANDBOX_045` (HUM-449, [section 14](#14-linux-qemu-micro-vm-own-kernel), K-30 to K-34). |
| 0.1.x | The decision proxy decides requests without a rule (`hold.ask_mode = "upstream"`, off by default, only with a proxy the running background service uses): `block` stays final and never reaches it (the declared LLM passthrough ranks ahead of block rules and does, as any allow), `redact` (unless decisions are paused) and the hard block on verified secrets stay in Humanitl, the flow is recorded as forwarded with the proxy's status, never as an allow (HUM-512, [section 6](#the-proxy-behind-decides-holdask_mode--upstream-hum-512), K-35). |
| 0.1.x | Cloud inference is named: when the agent's model endpoint lies outside this machine and its network, the session header carries an orange tag with the provider, `humanitl run` and `go` print it at every start, `humanitl doctor` has the line `inference`, and the first start per agent and provider asks once; the confirmation lives in the background service's data directory, never in the project or the app; nothing is blocked (HUM-516, [section 5.1](#cloud-inference-hum-516), K-02). |
| 0.1.x | A decision proxy of the person behind Humanitl (`egress.proxy`, off by default): allowed requests leave only through it, re-encrypted against its CA, which is trusted on that way only; no direct fallback; who resolves is `egress.proxy_resolve` (`proxy` refuses local names and private literals first, `humanitl` resolves and checks every address, binding only a proxy that connects to that address, not Burp); keys closed to profiles in the repository, credentials in the keyring or the `0600` fallback file, never in `config.toml` (HUM-511, [section 6](#a-decision-proxy-behind-humanitl-hum-511), K-35). |
| 0.1.x | Agents installed in isolation (`agents.source`, off by default): the resolved version directory of an agent installed in isolation read-only at `/run/humanitl/agent/`, each entry trust-checked before the bind; its configuration as a writable scratch copy deleted with the session; one guard on every backend's plan refuses a host program of an agent installed in isolation (`AGENT_017`); host install locations of agents installed in isolation masked (empty read-only mounts under Linux only where they exist, `file-read*` and `process-exec` deny rules under Seatbelt); a company lock may only name `depot` (`AGENT_010`) (HUM-518). |
| 0.1.x | Cleanup and forgetting only through a plan the background service lists and a person confirms; its digest binds identity and version of every item and is checked again in the deleting transaction (`SANDBOX_054`); never the project folder, the tamper-evident log or the running session (HUM-533, [section 5.2](#cleanup-and-forgetting-hum-533), K-37). |
| 0.1.x | The project settings: a per-project configuration layer the background service keeps on the host in its register, written only through `Projects.save_choice`, never read from the project folder; a fixed allow-list of keys, the isolation floor only raised, company locks win, `CONFIG_024` otherwise; a start without a project folder is refused with `SANDBOX_053` instead of taking the background service's working directory (HUM-532, [section 5.2](#the-project-settings-hum-532), K-37). |
| 0.1.x | A rule of `rules.yaml` that cannot be read costs only itself instead of every rule of the file; in its place stands the rule itself (action and match readable) or `ask` for its host or for every host and address, never nothing unless it is an `allow`; the entry is written back in its place, and a file that cannot be read as a whole is never overwritten (HUM-561, [section 7](#7-the-rules-engine)). |
| 0.1.x | The credential files of agents installed in isolation optionally encrypted at rest (`agents.encrypt_credentials`, off by default, closed to profiles in the repository): ChaCha20-Poly1305 from `ring` with a fresh random nonce per write, the key only in the system keyring and never in a file next to the data, the setting refused without a keyring that answers (`AGENT_020`); the switch converts every file atomically under the locks of the isolated installations, all or nothing; the background service still decrypts for every session (HUM-523, [section 5.7](#57-the-credential-file-of-an-agent-installed-in-isolation), K-36). |
| 0.1.x | Closing the terminal of `humanitl go` leaves its session running in the background (`terminal.on_close`, default `detach`, closed to profiles in the repository): the session keeps running in the background service, requests that wait for a decision wait for a person or their deadline (expiry blocks), `humanitl sessions` and the start window show the session without a terminal; `SIGTERM` stops, `humanitl run` stops on `SIGHUP` as before; no guarantee depends on a client (GitHub #13, [section 6](#a-session-without-a-terminal-github-13), K-39). |
| 0.1.x | An overlapping finding never removes a checksum-confirmed finding; a user term (`findings.user_terms`) or a known secret over the same bytes is reported next to it, so the hard block (`hold.hard_block_checksum_secrets`) always sees it (#96, [section 7](#7-the-rules-engine)). |
| 0.1.x | OpenCode installs in isolation from its GitHub release, checked against GitHub's SHA-256 of an immutable release; a release that is not immutable is refused. The anchor is GitHub's digest, not a vendor's signature or list (ADR-0023 amendment 2026-11-27, #110, [agents installed in isolation](#agents-installed-in-isolation-hum-518-adr-0023)). Its logins (`auth.json`) lie under its data directory, so the isolated installation's copy is its `XDG_DATA_HOME` and the credential file `opencode/auth.json`; the guard reads it through every directory on the way with `O_NOFOLLOW`. Its format is a map of providers, each an entry of kind `oauth`, `api` or `wellknown` with exactly that kind's keys; only the login run `humanitl agents login opencode` stores the first file or adds a provider, and a session's write-back must hold exactly the stored providers (`AGENT_012` otherwise). |
| 0.1.x | The cloud lock `llm.cloud = "block"`: a start whose inference would leave this machine or network is refused with `LLM_014`, whatever was confirmed; no passthrough to a host that is not local; no model server outside can be added or chosen; the strictest value of all levels applies, so no project, profile or session switches off a `block` another level set (GitHub #113, [section 5.1](#cloud-lock-github-113), K-02). |
| 0.1.x | No request leaves on its own: the update check (`update.check`) is off by default, an explicit `true` in `config.toml` keeps it, an unreadable configuration counts as off; every request Humanitl makes without a person asking is listed with its switch under "Requests Humanitl makes on its own", and an end-to-end test runs a fresh background service against a recording nameserver (GitHub #204). |
| 0.1.x | Setup contacts a saved model server by itself only with `llm.check_on_setup`, off by default; otherwise on a click. The end-to-end test of a fresh background service sees every connection, not only name lookups: it runs the service in a network namespace that holds only loopback, counts every packet to an address outside, and waits until each of the service's own timers has run through a full cycle (GitHub #206). |
| 0.1.x | A key per agent (`agents.<id>.api_key_ref`, GitHub #199): a session of an agent that speaks to its own provider gets its own key before `llm.api_key_ref`, and the model server drops out of that session, so the key goes only to that provider; set only through `LlmKey` (stdin, never `argv`), referenced in `config.toml`, never in an answer, a log or another agent's session. `agent.pi.web_access` is now `agents.pi.options.web_access`, the old name still read, both closed to profiles in the repository. |
| after 0.9.0 | Linux: the isolation level with Podman is gone (ADR-0031). A saved choice loads, never starts and never becomes another level (`SANDBOX_057`); `sandbox.min_isolation` keeps its meaning; bubblewrap and "Own kernel" are unchanged (GitHub #297, [section 13](#13-linux-podman-removed)). |
| 0.1.x | The two connection checks of Claude Code before its sign-in pass without a hold, one exact `GET` each without a query, only in a session towards the Anthropic API itself; as bundled rules they rank behind every rule of the person and of a profile ([section 5.1](#the-connection-checks-of-claude-code-360), #360). |

## 12. macOS: Seatbelt instead of bubblewrap

macOS has no network namespace, no mount namespace and no seccomp. There the sandbox is
Seatbelt, the sandbox of the macOS kernel: the background service writes one SBPL profile per session and
starts the shim under `/usr/bin/sandbox-exec -f <profile>`. The kernel holds the shim and every
process it starts to that profile; no child can drop it. The decision and the alternatives,
among them a Linux VM with the bwrap backend inside (HUM-328), are in
[ADR-0019](adr/0019-seatbelt-on-macos.md).

### The three guarantees on macOS

| # | On Linux | On macOS | Measured by the shim as |
|---|---|---|---|
| 1 | No network interface | **No way out.** The interfaces exist, but every `connect`, `bind` and `sendto` except the three below ends in `EPERM`; there is no name resolution. | a TCP connection to a public IPv4 and IPv6 address and a UDP datagram, all refused (`no_interfaces`) |
| 2 | Exactly one door | **Exactly one door.** Allowed are the proxy socket of the background service, the loopback port of the session on which the shim relays to it, and a second random port of the session for the agent's own local server (HUM-365). | the door answers, `/var/run/syslog` and a foreign loopback port do not (`single_socket`, `bridge_listening`) |
| 3 | seccomp | **The kernel holds the process to the profile.** Routing, system and driver sockets are refused at `socket(2)`; unprivileged ICMP has no remote address the profile allows. | `sandbox_check(getpid())` reports the process as sandboxed; `AF_ROUTE`, `AF_SYSTEM`, `AF_NDRV` and `AF_INET SOCK_RAW` end in `EPERM` (`seccomp_applied`, `families`). The raw socket is refused to any unprivileged process anyway; it stays in the list as a floor. |

The check names are the ones of Linux, so the isolation panel and `humanitl sandbox check` read
the same report; the evidence column says what was measured on which system.

### The profile

The profile is generated by `SeatbeltPolicy::render` in
`daemon/crates/sandbox/src/seatbelt.rs` and lies, read-only for the agent, as `sandbox.sb` in the
session directory. It denies by default. In SBPL the last matching rule wins, so the denials of
masks come last.

- **Reading:** the whole system except `/Users`, `/Volumes`, `/private/var/folders`,
  `/private/tmp` and `/private/var/tmp`; from these only the project, the session directory, the extra folders of the
  profile, and single files: the shim and the agent program the start resolved. The folders
  above them may be listed by name (`file-read-metadata`), not read.
- **Writing:** the project (when it is mounted `rw`), the session's own `home` and `tmp`, the
  extra writable folders, `/dev/null` and the session's terminal. Never the session directory
  itself: that is where the profile of further shells lies.
- **Network:** outbound only to the proxy socket and to `localhost:<port>` of the session; bind
  and inbound only on that port.
- **Masks:** the `masked_files` and the `tmpfs` paths under `/work` that exist in the project
  are neither readable nor writable, and the folders between the project and a mask may not be
  renamed or removed, so `mv .git .gitx` cannot lift the mask of `.git/hooks`. A mask whose path
  does not exist is reported as unprotected, as on Linux.
- **Terminals:** other terminals of the user (`/dev/ttys*`) can be neither read nor written. The
  agent keeps the terminal it inherited, reaches it as `/dev/tty`, and may create new
  pseudo-terminals; their follower side carries the extension `com.apple.sandbox.pty` that only
  it gets.
- **Services:** only the Mach services ordinary tools need for user data, notifications, logging
  and preferences. Not reachable: `mDNSResponder` (DNS), `trustd`, `securityd` (so no Keychain),
  the pasteboard and launchd.

Without mounts the sandbox paths of a profile are mapped: `/work` is the project itself,
`/home/agent`, `/tmp`, `/etc/humanitl` and `/run/humanitl` lie in the session directory under the
runtime directory. The mapping applies to the environment, the command and the text of the
adapter files, so the agent finds its configuration where the adapter put it. It does not reach
into a running program: a `/tmp` that a program hardcodes or a tool call of the agent builds is the
real `/private/tmp`, and reading or writing there ends in `EPERM`. Temporary files belong in
`$TMPDIR`, which is the session's `tmp`. The real `/tmp` is never opened, because it is shared with
every other program of the machine.

### What is different, and what follows

These are the points where macOS gives less than Linux. Each is a channel in
[`THREAT-MODEL.md`](THREAT-MODEL.md) with its consequence.

0. **Session files lie on disk** (HUM-368). On Linux the files of a session are memfds. On macOS
   they lie in the session directory, `0700` under `~/Library/Application Support/Humanitl/run/sessions`,
   the model's access key included, and the directory is removed when the sandbox ends. After a crash
   of the background service it stays until a later plan clears it, at most seven days, and a backup taken during a
   session can contain it.
0. **A project cannot configure OpenCode** (HUM-371). The managed configuration directory of
   OpenCode lies outside any session on macOS, so the adapter turns the project's own OpenCode
   configuration off with `OPENCODE_DISABLE_PROJECT_CONFIG`. An `opencode.json` in the project has
   no effect in the sandbox there, and neither has its `.opencode` directory or `AGENTS.md`; on
   Linux they count, below the managed file.
1. **Loopback is shared with the host** (K-19). The door listens on a loopback port that every
   local process of every account can reach. Such a process reaches only the proxy, but with the
   session's rules: what an `allow` rule or the LLM passthrough lets through goes out without a
   hold, everything else lands in your queue. The agent in turn reaches no other loopback port than
   the door and the one random port of the session on which it may run its own server (HUM-365),
   so it cannot talk to databases or other services of the host.
2. **There is no PID namespace** (K-20). The command runs in a session of its own; at its end, and
   three seconds after a stop, the shim kills the processes of that session, in passes that repeat
   until one finds nobody (at most ten). This is best effort, not a namespace: a process that
   starts another session outlives the sandbox, and so would one that forks faster than ten
   passes take. Such a process stays under the profile, which allows it the proxy socket of the
   background service directly: as long as the background service runs, it can still send requests, the passthrough and
   `allow` rules apply, and everything else waits for a decision in the queue after the session has ended.
   On Linux the PID namespace ends every process and seccomp refuses `AF_UNIX`. Restricting the
   proxy socket to the shim of the running session is HUM-331. Until then, after a session on
   macOS that you do not trust, restart the background service (`humanitl daemon restart`).
3. **A deny list instead of an allow list for reading** (K-21). On Linux the sandbox sees `/usr`,
   `/etc/ssl` and a few files, with a generated `passwd` and `hosts`. On macOS it reads everything
   outside `/Users`, `/Volumes`, `/private/var/folders`, `/private/tmp` and `/private/var/tmp`: all
   of `/etc`,
   `/Library`, `/Applications`, `/opt/homebrew` and `/usr/local/etc` among them. A credential in a
   configuration file there (a database or a Homebrew service) is readable by the agent, and it
   could send it to the LLM passthrough without a hold. Keep secrets in your home directory. The
   profile also names paths: the project folder is resolved and checked before the start, but
   not pinned by descriptor as on Linux (HUM-263).
4. **Seatbelt is deprecated and documented only by example** (K-22). The macOS escape suite runs
   in the CI job `macos` on every commit and against the programs in every release, on the macOS
   of GitHub's `macos-15` runners; it was also run on macOS 27 during development. Other versions
   are not tested. On every version the shim measures the three guarantees at each start, and a
   red line stops the session as on Linux (K-15), so a macOS that no longer refuses what the
   profile denies shows a red isolation check instead of a running agent.
5. **Side channels inside the host that carry no new way out** (K-23): POSIX semaphores and shared
   memory, the system log. None of them leaves the machine.

Two more differences are no channels; they change what a program inside sees, and the briefing
names both:

- **Masks answer `EPERM`.** On Linux a masked file is an empty file; on macOS opening it fails, so
  `cat .git/config` is refused. `git` in the project works all the same: the agent uses the
  session's own `git`, first on `PATH`, while `.git/config` stays masked (HUM-366). The profile is
  not opened for this.
- **No nested sandbox, and a real identity.** `sandbox-exec` inside the sandbox fails, so a tool
  that wants to set up its own sandbox cannot. `whoami` and `hostname` show the real account and
  machine; there is no generated `passwd` or `hosts`.

### The working copy on macOS (HUM-374)

macOS has no overlay. At the start the background service clones the opened project folder with
`fclonefileat(2)` to `<runtime directory>/disposable/<id>/upper` (`~/Library/Application
Support/Humanitl/run`, mode `0700`). The clone shares its blocks with the project until something
writes. It sits beside the session directories, not in one, because it has to outlive the sandbox
until a human applied or discarded the changes. The profile makes the clone the writable project;
the real project is denied for reading and writing at the very end of the profile, also where it
lies outside the private trees (such as `/opt`), and `mounts.extra_rw` is read-only as on Linux.
`sandbox changes`, `apply` and `discard`, the changes panel, the conflict check and every rule of
the way back are the same code as on Linux.

**Masks.** `clonefile` copies everything, also `.env` and `.git/config`. So the background service removes
every present mask from the clone before the sandbox starts: what is not there cannot leak through
a gap in the profile. The profile denies every configured mask in the clone, present at the start
or not, so the agent cannot create anything in its place, and the existing folders above a mask
can be neither renamed nor removed. So in a project without `.git` a session with a working copy has no working
`git init`. The absence of a mask is not listed as a deletion. Anything found on a masked path, in
any ASCII case, and anything but a directory on the way to one, is refused on apply. APFS on a
case-insensitive volume (the default) folds names by Unicode and ignores their normalization, so
`.git/hoo\u{212a}s` (Kelvin sign) or `cafe\u{301}` name the same entry as `.git/hooks` or
`caf\u{e9}`. The scan does not rebuild that folding (Apple publishes no table); in every folder on
the way to a mask it looks the mask's name up in the clone itself, without following a symbolic
link, and an entry with the device and inode that lookup found is the mask, however it is spelled
(HUM-491). The clone lies on the project's volume, so the apply would resolve the name in the
project the same way. A mask the human spelled otherwise in the project is found the same way
there, and its absence from the clone is no deletion. A lookup that fails counts as a mask, and a
hard link that shares its inode with a mask in the project is no deletion either; both are the
safe side. One limit: a volume that folds differently and is mounted inside the project is not
seen by the clone; for a mask present there only the ASCII comparison applies, for a missing one
nothing. A mask that is a symbolic link takes its target along. The real files stay in the real
project, which the agent cannot reach. A configured mask reached through a symbolic link inside
the project cannot be kept in a clone, so the clone counts as failed. In a direct run the profile
denies the resolved target of such a mask as well and locks the folders above it, which also holds
when `auto` falls back.

The root of the clone can be neither removed nor renamed, and the background service opens it only by
descriptor, without following a symbolic link, and compares device and inode with the values taken
right after cloning. Anything else in its place ends in `SANDBOX_031`. Dropping a layer clears file
flags and ACLs first, because the agent can set them and `clonefile` carries them along. A layer
that still cannot be removed is reported, never counted as discarded.

**When the clone fails.** `auto` resolves to a working copy on macOS as well, with a writable project.
A clone can still fail: a volume that is not APFS, a project and runtime directory on different
volumes, a file in the project the background service cannot read (`clonefile` takes the whole tree or
nothing), no room for the clone, a runtime directory inside the project, or a mask behind a
symbolic link. Then the rule of Linux holds: `auto` runs **direct** with the warning `SANDBOX_033`,
which names the reason, and the agent writes to the project folder with none of the protections
of this section. An explicit `disposable` refuses with `SANDBOX_030` and never writes to the
folder. A read-only project also runs direct with `SANDBOX_033`.

**What differs from Linux.**

- **After the end.** There is no PID namespace, so a process can outlive the sandbox (K-20). Before
  anyone reads the clone the background service renames it (`sealed`). The profile names paths, so the
  survivor loses access through relative paths, absolute paths and the new name alike
  (measured). The profile denies the new name from the start, so this holds wherever the runtime
  directory lies. A descriptor it opened for writing before the end stays usable: such a process can
  still change the bytes of that one file, also after you looked at the diff.
- **No size cap.** `SANDBOX_032` does not exist here. The clone lies on the same volume as the rest
  of the machine, and a guard that measures a whole file system would stop the sandbox for what
  other programs write. The agent can fill the volume, as it can in direct mode.
- **On disk, not in RAM.** The clone survives a crash of the background service until its next start, which
  removes it. Blocks of the project and of the agent's changes stay on disk until then.
- **What counts as a change.** A file whose kind, size, `mtime` and mode still match the baseline
  counts as untouched and is not read. An agent that restores all of them hides its edit from the
  list; the edit is then not applied, so this loses work and writes nothing. A file the human
  changes during the session is not an agent's change, and an agent's change over it is a conflict.
- **Paths.** The agent works under the path of the clone, not of the project; absolute paths into
  the project, such as those in build caches, do not resolve. A rename that changes only the case
  of a name on a case-insensitive volume is not seen.

### What we verify for macOS

`tests/escape/macos/run.sh` starts a background service in an empty home and runs `humanitl sandbox check`,
whose shim lines assert `EPERM` for the probes listed in the table above. Then it tries every way
out the profile must refuse from inside a real sandbox and counts a probe as refused when the
command fails (the shim's lines are the ones that name the errno): direct TCP and TLS,
DNS, UDP, IPv6, raw and routing sockets, `syslog` and `mDNSResponder`, another loopback port,
reading the home directory, `/Users`, `/private/var/tmp`, the masked `.env` and `.git/config`,
writing `.git/hooks`, `/private/tmp`, the real `/tmp` and `/Library`, a nested `sandbox-exec`,
rewriting or removing the profile, writing the adapter files, renaming `.git`,
opening another terminal. It checks that a background process ends with the sandbox, that the
agent can still create a pseudo-terminal and write to `$TMPDIR`, that `git` works in a repository
created inside the sandbox, that `.git/config` of a real repository stays refused, that the adapter
files arrive,
that a read-only project can be read and not written, and that a request through the door arrives at the
background service as a flow (that the proxy holds it is the subject of the Linux suite, ESC-4). It runs in the CI job `macos` and in the release job `check-macos` against
the binaries inside the disk image.

| 0.1.0 | The working copy: the project folder as the read-only lower layer of an overlay, the upper layer in RAM under the runtime directory with a size cap, `mounts.extra_rw` read-only; changes are written back only on apply, never through a symlink, never as a symlink out of the project, a device or with setuid bits, and never over a file the human changed since the start without `--overwrite` (HUM-350, K-24). |
| 0.1.0 | The changes panel of the app: a conflict is overwritten only when it was confirmed for exactly that change (`ApplyChanges.overwrite_ids`); a conflict that appears after the selection stops the apply (HUM-351, K-24). |
| 0.1.0 | A profile in the repository, a profile or one session (`humanitl run --llm NAME`) chooses one of the saved model servers with `llm.server`; only the chosen server is the session's passthrough and gets its key; an unknown name refuses the start with `CONFIG_021` and never falls back to `llm.active`; the choice and its source stand in the sandbox header and in `humanitl sandbox plan` (HUM-400, K-02). |
| 0.1.0 | A project that chooses a saved server other than the default starts only after the human confirmed that server for that project folder once (`CONFIG_022`); the confirmation lives in the background service's data directory, never in the project; the background service writes the project file without following a link (HUM-405, K-02). |
| 0.1.0 | The working copy is the default where the system allows it: `sandbox.mode = "auto"` resolves to a working copy with bubblewrap 0.11 or newer, a runtime directory on tmpfs and a writable project, and otherwise runs direct, as before, with the warning `SANDBOX_033`; an explicit `disposable` still refuses with `SANDBOX_030` and never falls back (HUM-357, K-24). |
| 0.1.x | OpenCode reaches a model on the loopback through the proxy: the adapter writes the reserved name `llm.humanitl.internal` into the `baseURL`, and the proxy maps that name only to the configured loopback endpoint with its scheme and port, before the rules; any other use of the name is refused with `PROXY_003` and never resolved ([section 5.1](#the-reserved-name-llmhumanitlinternal-hum-387), HUM-387). |
| 0.1.x | Isolation level "Own kernel", working copy: the shim lays the profile's masks over the overlay in the guest as bubblewrap lays them over its overlay, each in the expected mount table, so a write to a masked file fails and a write into a masked folder never reaches the layer; the layer's file system server takes only `user.overlay.*` attributes and answers any other with `ENOTSUP` (`--xattrmap`) ([section 14](#14-linux-qemu-micro-vm-own-kernel), K-34, HUM-481). |

## 13. Linux: Podman (removed)

Up to 0.9.0 Linux had a third choice, rootless Podman (ADR-0020, removed by
[ADR-0031](adr/0031-remove-the-podman-level.md), GitHub #297). It shared the host kernel, so it stood at the
isolation level "Namespaces" like bubblewrap and gave no stronger boundary. Bubblewrap and
"Own kernel" ([section 14](#14-linux-qemu-micro-vm-own-kernel)) remain. The number of this section is
kept, because older documents refer to it.

**A saved choice never turns into another level.** `sandbox.backend = "podman"` still loads from
every level of the settings, so the app, `humanitl config` and `humanitl doctor` open and can
repair it. A start, and the preview of a start, refuse it with `SANDBOX_057` before anything is
created, and name both remaining levels and offer one fix. This holds for a value in `config.toml`,
a profile, the settings of a project, the environment, a command line and the request of an older
app. Nothing can save the value anew (`CONFIG_023`). The first-run setup does not replace it
either: it finishes only with a level the person chose, and the settings of a project that name the
old level can be saved only with a new one. The same refusal answers a leftover
`sandbox.podman.runtime = "krun"`, which asked for a kernel boundary, and
`HUMANITL_SANDBOX__PODMAN__RUNTIME`, as long as no isolation level is chosen explicitly. `krun` from
the environment or the command line asks for the kernel boundary in this very start, so it is refused
next to a chosen level that shares the kernel, too. Every
other leftover key under `sandbox.podman` only tuned Podman and is reported and ignored
(`CONFIG_005`).

**A minimum keeps its strictness.** `sandbox.min_isolation` names a boundary, not a program:
Podman met `policy` and `namespaces` and never `kernel`. `namespaces` is met by bubblewrap and
"Own kernel" as before, `kernel` only by "Own kernel". The fix that `SANDBOX_057` offers never
falls below the saved minimum; where nothing on this system meets the minimum, it offers no value.

**What an earlier version may have left behind.** Humanitl does not touch the user's container
storage. The changelog names the commands that list and remove containers and images of an earlier
version.

## 14. Linux: QEMU micro-VM (Own kernel)

**Admitted since HUM-449.** The isolation level "Own kernel", the backend `qemu` (ADR-0021), runs the agent in a
micro-VM with a guest kernel of its own. It was admitted only after the KVM tests (the CI job
`kvm-tests`, `daemon/crates/sandbox/src/qemu/kvm_tests.rs`) and the escape suite against it with
root in the guest (the CI job `escape-tests-qemu`, HUM-445) were green on `main` together with the
working copy in the guest (HUM-446): in ten consecutive runs on `main` in which both jobs
ran, the rule written at HUM-471 in `backlog/sprint-7.md` (43624997550, 43630993303, 43638237420, 43641769840, 43646599744, 43648968241, 43656202366, 43661904978, 43669712307 and 43673927540). A start with `sandbox.backend = "qemu"` runs a session,
whether the choice comes from `config.toml`, a profile of the user, the environment, `--backend`
or the start of a session; a profile in the repository cannot choose the backend, only require it
(`SANDBOX_036` for any other choice). It is the only backend that meets
`sandbox.min_isolation = "kernel"`. `auto` never chooses it: the isolation level "Own kernel" runs only when a
person chooses it. A missing prerequisite refuses the start with `SANDBOX_045`
(see "Prerequisites" below), and the start never falls back to another backend. This
section states what the adapter (`daemon/crates/sandbox/src/qemu/`, HUM-444) does.

### The three guarantees in the micro-VM

The guarantees have to hold with root in the guest: the agent's kernel is not the host's, and
whoever gets root in the guest controls that kernel. The checks inside the guest are therefore
defense in depth; what carries each guarantee lies on the host.

| # | Guarantee | How it holds on the host | Checked by |
|---|---|---|---|
| 1 | No network interface | the machine has no network device (`-nic none`, no `-netdev`); the session's unit runs with `PrivateNetwork=yes`, so every helper process sees only `lo`; no process of the unit holds `/dev/net/tun`, `/dev/vhost-net` or `/dev/vhost-vsock` | the shim's `no_interfaces` in the guest, and the host check: the network namespace of every process of the unit, the descriptors of every process, the running emulator's own command line |
| 2 | Exactly one door | one vsock device process per session (never shared, HUM-442 Q9) with one device, `--uds-path` in the session's runtime directory and never `--forward-cid`; on the host exactly one listener `<uds>_5000`, which the background service forwards to the session's proxy socket; every other port of the host finds no listener; the guest root is a read-only share in which no runtime directory and no host socket stands | the shim's `single_socket`, `bridge_listening`, `mounts_match` and `mounts_pinned` in the guest, and the host check: only the declared sockets in the runtime directory, exactly one vsock device process with exactly one device, the emulator's descriptors limited to those of the plan without a console, every process of the unit one of its programs (the script's shell, bubblewrap, a file system server, the vsock device, the emulator; HUM-468), each as often as the script starts it (HUM-480) |
| 3 | No new doors | the guest kernel loads only the plan's modules and then locks module loading (`kernel.modules_disabled = 1`, automatic loading off before that); no device can be added to a running machine (no monitor, no QMP); the emulator runs under its full `-sandbox` and in a jail without capabilities | the shim's `seccomp_applied` and `families` in the guest; the agent's filter refuses `AF_VSOCK` and `AF_UNIX` |

**The agent starts only when the host admits it.** In the guest, PID 1 writes every `CHECK` line
and then holds the agent at its exec gate until the background service answers on the report connection, which
the host opened. The background service reads the guest's lines, runs the host check and sends `ADMIT` only when
both pass; otherwise it sends `DENY` and stops the unit. Without an answer within 120 seconds the
shim refuses on its own. So no failed check, from the guest or from the host, ever leaves an agent
running even for a moment. This gate exists only in the guest; under bubblewrap the
agent starts as before and a red check stops the session afterwards (K-15).
A guest that ends without the shim's report is a failed check with its own reason, never a pass.
A failed host check is `SANDBOX_047`: the agent is not admitted and the session is stopped.
When the guest has already refused on its own (a red line in its report, or no report at all), its
diagnosis stays the one the start shows, and the host's findings stand in the evidence: the shim
then stops and powers the guest off, the unit ends with it, and a host check that finds a unit
without a cgroup or without its emulator sees the consequence of that refusal, not its cause
(HUM-470). The verdict never depends on this order; only the cause shown does. The host opens the
two connections into the guest only after the shim has said on the door, with one fixed line on a
connection of its own, that it listens on the report port (HUM-471). A `CONNECT` that reaches the
vsock device while the guest's driver is still setting it up (the guest's memory known, its queues
not yet ready) stops `vhost-device-vsock` 0.3.0 for good: no later connection gets an answer, and
the guest powers off without its report. Only a connection the guest makes itself proves that the
device runs. Until that line the background service takes the door's connections for itself and hands none to
the proxy; no agent can run before it, since the agent waits for the admission on the report
connection. When the report is missing, the evidence names how far the way to the guest got (no
ready line, or no answer to the report or the control connection). After the ready line the door
keeps at most 64 connections to the proxy open per session (HUM-467); each binds two threads and
four descriptors of the background service. A connection above that is closed at once, without being read and
without a thread, and the first one per session is noted in the evidence of `single_socket` in
every later check and, once per sandbox launch, in the audit log as `sandbox.door_capped` (HUM-477); every check of
the isolation level "Own kernel", the host check included, stands in the audit log as `isolation.check`; the guarantees do not change, since such a connection never reaches anything. The host opens each
connection into the guest once and waits for its answer until the session's deadline: a
`CONNECT` it gave up could still be accepted by the guest later and take the place of the report
(HUM-470, a precaution: the vsock device refuses within milliseconds while the guest does not
listen).

### How a session is built

- **One hardened unit per session.** The session starts as a transient unit of the user's service
  manager (`systemd-run --user`, HUM-434) with the properties of HUM-442 Q7: `PrivateNetwork`,
  `PrivateUsers`, `NoNewPrivileges`, an empty capability bounding set, `ProtectSystem=strict`,
  `ProtectHome=read-only` with only the runtime directory of the session and the project folder
  writable, `RestrictAddressFamilies=AF_UNIX AF_NETLINK`, `LockPersonality`, `RestrictRealtime`,
  native system calls only.
- **Only the unit's programs run** (HUM-480). The unit carries `NoExecPaths=/` and `ExecPaths=`
  with exactly the files its processes start or map as code: `env`, which clears the
  environment, the shim, the script's shell, `sleep` (the script's wait for the sockets),
  bubblewrap, the file system server, the vsock device and the emulator, each by its resolved
  path, and for each dynamically linked one its loader and every library the loader lists for it
  (`<loader> --list <program>`, when the session is planned). The list holds single files, not
  the library directory, which holds many other programs (193 on the Debian host it was
  measured on). Every writable path of the unit (the runtime directory, the project folder or
  the layer) is named in `NoExecPaths=` as well: `ReadWritePaths=` mounts it anew, and
  `NoExecPaths=/` alone does not reach that mount (measured: a copy of `id` in the project
  folder ran). Every other file reachable through the unit's mounts, a copy the unit wrote
  itself included, fails at `execve` (`EACCES`) and at a mapping as code (`EPERM`), so the
  loader is no detour (`ld.so /usr/bin/id`); measured with `/usr/bin/id` and with copies of it
  in the project folder and in the runtime directory, from the unit and from a jail. The bubblewrap jails inherit this: they live in a user namespace
  below the unit's, where the kernel locks the inherited `noexec`, and `--ro-bind /usr /usr`
  takes the file mounts along. It holds after admission, where the one-time host check sees
  nothing: in the KVM test a process in the emulator's jail waits until the agent runs, then
  `/usr/bin/id` fails there while the emulator itself starts. A program that is no ELF file (a
  wrapper script) refuses the plan (`SANDBOX_011`), since the list would not know what it starts.
- **No helper reaches code of its own choosing** (HUM-557). The list binds files of the host; a
  taken-over helper could still bring code along, in a `memfd` or in a mount that bubblewrap
  creates inside a jail, which carries no `noexec`. Each jail closes these ways:
  it binds `/dev/null` over every other program of the unit it sees under `/usr` (the shell,
  `env`, `sleep`, bubblewrap and the other helpers), so a helper reaches no program but itself,
  its loader and its libraries; no process in it may create a further user namespace
  (`--disable-userns`), so it mounts nothing, and a second bubblewrap fails before it does
  anything (measured: with bubblewrap reachable and without the option, a nested bubblewrap ran a
  copy of a program from its own tmpfs); its root, its `/dev` and the empty tmpfs of the guest
  root are remounted read-only, since bubblewrap knows no `noexec` for mounts it creates; the
  masks over the project, which the guest writes to, are tmpfs mounts of the unit with `noexec`
  (`TemporaryFileSystem=`) that the jail binds; and a seccomp filter that bubblewrap lays on
  before the helper starts refuses `execveat` in every jail and, in every jail but the
  emulator's, `memfd_create` without `MFD_NOEXEC_SEAL`. The emulator keeps its `memfd` (the
  guest's memory) and denies itself `execve` (`-sandbox spawn=deny`). The KVM test
  `a_helper_reaches_no_code_of_its_own_choosing` tries every way from the emulator's and the
  vsock device's jail, also after admission. What stays open is named in `THREAT-MODEL.md` K-33:
  a process that already runs code of its own choice runs it in its own memory, and the file
  system server of the guest root sees the unit's programs under the guest's `/usr`, which it
  serves and therefore cannot hide.
- **Four processes, four jails.** The file system server of the guest root, the file system server
  of `/work`, the vsock device and the emulator run in bubblewrap jails of their own with every
  namespace unshared and every capability dropped. No jail binds the session's runtime directory
  itself: each socket lives in a subdirectory of its own (`root/`, `work/`, `vsock/`, `door/`),
  and each jail binds only what it needs. The `/work` server binds `work/`, the vsock device
  binds `vsock/` and `door/`, and the root server binds none, since it gets its socket as a
  descriptor. The emulator binds `root/`, `work/` and `vsock/` read-only, enough to connect to the
  three vhost-user sockets; it never sees the door, the handover socket or the guest's files. Beyond
  those it holds only `/usr`, `/dev/kvm` and the one kernel file from `/boot`; it has no console,
  monitor or display. A session with a working copy has a fifth process, the file system server of the
  layer, in a jail of the same kind with its own `layer/` (below).
- **The guest root comes from the same plan as under bubblewrap.** The profile's mounts, the shim,
  the CA certificate and bundle, the identity files and the adapter's files are built into a
  subdirectory of the root server's jail and shared read-only; the jail's own `/proc` is outside
  that subdirectory. The root server gets its socket as an inherited descriptor, so the runtime
  directory never stands in the guest root. Mount points inside the share are not announced to the
  guest (`--no-announce-submounts` where the file system server knows it), and the shim's expected
  mount table holds exactly one virtiofs mount at `/` and one at `/work`.
- **The file system servers hold a fixed number of descriptors** (HUM-469). The unit carries
  `LimitNOFILE=65536`, soft and hard, for every process of the session. A file system server
  tries to raise its soft limit, fails at that hard limit and takes it; raising the hard limit
  needs `CAP_SYS_RESOURCE`, which no jail has. Above the limit the server answers the guest with
  `ENFILE` and keeps running, and what the guest releases it can take again. The servers do not
  get `--rlimit-nofile`: systemd lowers `LimitNOFILE` to the service manager's own hard limit
  when that is smaller, and the unit starts with the smaller, still fixed limit, whereas a server
  asked for more than it inherited would exit and leave the guest without a root (and the start
  with a report-less check instead of the cause). The limit is an eighth of the hard limit the
  service manager otherwise hands out, so the host memory a guest can pin through a server stays
  bounded (before, a walk drove the root server to about 520,000, HUM-445).
- **The unit binds a fixed amount of memory and a fixed number of tasks** (HUM-485). The unit
  carries `MemoryMax`, `MemorySwapMax` and `TasksMax`, so a compromised helper that allocates
  memory or starts processes and threads without end stops at the limit, inside its own cgroup.
  `MemoryMax` is the machine's memory, a fixed 512 MiB for the helpers and the size of every
  tmpfs the unit writes to: the guest's memory is a memfd charged to the unit up to the machine's
  size, and what the unit writes to a tmpfs (always the layer of a session with a working copy, which lives
  in RAM, and the project folder when it lies on one) is memory the kernel cannot write back. The
  bound is therefore fixed per session but not one number for every host: on a project folder the
  user put on a tmpfs it grows by that tmpfs's size, and that size stays the bound of those writes.
  Every tmpfs inside a helper's jail has a fixed size (bubblewrap `--size`): each mask the `/work`
  server lays over the project (`.git/hooks`, `.vscode`, ...) 64 MiB, always counted into
  `MemoryMax` (the jail can write it even when the project is read-only), so a guest that fills a mask gets `ENOSPC` instead of pushing the
  session over its limit; the empty tmpfs of the read-only root jail 1 MiB. The
  helpers themselves measured at most 59 MiB of anonymous and 96 MiB of kernel memory; the page
  cache of what the file system servers read also counts, but the kernel reclaims it at the limit
  instead of killing anything. `MemorySwapMax` is as large as `MemoryMax`: unbounded, a helper
  could fill the host's whole swap; at zero, the guest's memory could never be swapped out, and on
  a small host where the machine gets half the memory an idle session would push out everything
  else. `TasksMax` is the vCPUs plus 128; measured were 28 to 34 tasks besides the vCPUs (each
  helper behind two bubblewrap processes, a few `sh`, three to four threads per file system
  server, four for the vsock device). Without the cgroup v2 controllers `memory` and `pids` at the
  user's service manager systemd would drop the limits without a word; the start is refused with
  `SANDBOX_052` before the unit exists, with the systemd drop-in that delegates them as the fix.
  That early check sees only which controllers the manager has, not whether they reach the unit
  (a `DisableControllers=` on a slice in between would take them away silently), so the host
  check also reads `memory.max`, `memory.swap.max` and `pids.max` of the running unit's cgroup and
  compares them with the plan; a missing file or another value refuses the session with
  `SANDBOX_052` before the agent starts.
- **The guest's file cache is on and bounded** (HUM-476). Both servers run with `--cache auto`.
  The guest keeps every entry it has looked up until its memory runs short, and with it one
  descriptor in the server; unbounded, a plain `ls -lR` over 81,000 entries reached the limit and
  left the guest's root unusable with `ENFILE`. PID 1 in the guest therefore bounds the cache
  itself: every 100 ms it reads the number of unused dentries and inodes
  (`/proc/sys/fs/dentry-state`, `inode-state`), and above 32,768 it writes `2` to
  `/proc/sys/vm/drop_caches`; the guest kernel drops what nobody uses and tells the servers to
  forget it, and they close the descriptors; a freed directory chain goes with its lowest member.
  Since HUM-483 PID 1 also reads the inodes the guest holds in all (`inode-state`, first field)
  and trims above 49,152 once they have grown by 8,192 since the last trim, at 57,344 at the
  latest (a trim there that frees fewer than 8,192 is repeated at most once a second, unless the guest holds more than it left: 8,192 more below 57,344, 512 more above): the kernel stops
  counting a directory as unused when a trim meets it in use, so a chain of directories that the
  agent kept open during a trim and let go afterwards counts as one entry and would otherwise stay
  until 32,768 new unused entries came. What the guest holds in use (open files, working
  directories, mapped libraries, and the directories above them) no trim frees; it counts against
  the limit as before, and between two checks the cache can also grow past both thresholds. PID 1
  opens the three files at boot, before the agent exists, and holds them alone (the agent's child
  drops them and closes every inherited descriptor, PID 1 is not dumpable; KVM test
  `the_agent_holds_none_of_pid_1s_cache_descriptors`); the agent can make PID 1 trim more often,
  which costs only its own speed. The bound is the guest's comfort, not a guarantee: the limit
  above binds on the host whether it works or not. Measured (HUM-476, guest kernel of the CI,
  512 MiB): a walk over the whole root (684,000 entries, each one looked at) without a single
  `ENFILE`, at most 37,566 descriptors in the root server; every workload within twice the time
  of the unbounded cache (`ls -lR` over `/usr/share/doc` 3.2 to 4.0 s, unbounded 2.2 s up to
  `ENFILE`, with `--cache never` of HUM-469 28 s; `git add` over 13,475 files 11 s, 12 s, 29 s).
  Measured (HUM-483, 1 GiB): 42,000 directories in chains kept open during a trim and then let go,
  42,000 more after them and a walk over all, without `ENFILE` and at most 45,814 descriptors in
  the `/work` server; with the unused count alone the guest got `ENFILE` after 64,924 directories,
  and the server kept 64,948 descriptors and freed none.
- **Shared mappings** (HUM-469, HUM-476, HUM-484). Under `--cache auto` `mmap(MAP_SHARED)` on `/`
  and `/work` goes through the guest's page cache (SQLite in WAL mode, rustc and cargo need it),
  on any guest kernel. The servers run without `--allow-mmap` and no guest kernel version is
  refused: both belonged to `--cache never` of HUM-469, where every file is opened without the
  page cache and only Linux 6.6 maps such a file shared (an older guest refused every shared
  mapping with `ENODEV`). Measured (HUM-484, guest kernels 6.12 and 7.3): reading a file of the
  root, writing a file under `/work` through to the host, SQLite in WAL mode, `git` and a compiler
  all work without the option, directly and in a session with a working copy; switched back to `never`
  without it, every shared mapping fails with `ENODEV`. virtiofsd itself advises `--allow-mmap`
  only for a directory the server has to itself, and the project belongs to the user. A guest
  kernel too old for what the guest needs otherwise (virtiofs as root, `overlay` with
  `userxattr` for the session with a working copy, the filters of PID 1) fails loudly: it does not boot or
  its check is red, and the session is refused; tested are 6.12 (CI) and 7.x. `humanitl doctor`
  names the version from the configuration's header, or says it is unknown. Caveat on data coherency, not a security
  boundary: when the user edits a file under the project on the host while the guest has it
  cached or mapped, the guest sees the change only after the one-second validity of `auto`, and a
  shared mapping can show stale pages. The guest sees nothing it was not given either way.
- **The project folder is the checked one.** The background service opens and checks the folder, hands the
  descriptor to the unit and the `/work` server's jail binds exactly that descriptor
  (`--bind-fd`); a swap of the path after the check does not reach the guest (HUM-442 Q4). The
  profile's masks under `/work` lie over that share in the jail, so the guest sees them as under
  bubblewrap. The shim in the guest compares the inode of `/work` with the plan, and the host
  check (`SANDBOX_047`) finds the opened folder itself at the server that shares `/work`: one of
  its descriptors names the share and carries the device and inode of the plan (HUM-446). That
  check holds with root in the guest, which could forge the shim's line. Measured: with a path
  instead of `--bind-fd`, a folder swapped after the plan is refused with `SANDBOX_042`.
- **Nothing is inherited.** The unit is no child of the background service. Its first process is the shim on
  the host (`--fds-then-exec`): it takes three descriptors over a one-connection handover socket of
  the session (the root server's socket, the project folder, the read end of the lifeline; in a
  session with a working copy the layer as a fourth) and runs the fixed script that starts the jails.
- **The working copy** (HUM-446, K-24, K-34). With `sandbox.mode = "disposable"` the background service
  creates the upper layer in RAM as under bubblewrap, a directory with `upper` and `work`. A
  third file system server shares it as an opened descriptor (`--bind-fd`), writable, with
  extended attributes on (`--xattr`) and `CAP_DAC_OVERRIDE` inside its own user namespace only,
  because the overlay in the guest works as root (its `workdir` has mode 0000). That server
  takes only the overlay's own attributes, `user.overlay.*` (`--xattrmap`, HUM-481); any other
  attribute the guest sets, gets or removes there fails with `ENOTSUP` and is hidden from its
  listings, so neither the agent nor root in the guest stores a `user.*`, `security.*` or
  `trusted.*` attribute in the layer on the host (measured with Linux 7.3 in the guest: the overlay writes `user.overlay.opaque`,
  `user.overlay.impure` and `user.overlay.uuid`; whiteouts, opaque directories and copy-ups work
  unchanged). The project
  is read-only twice over: its server runs with `--readonly`, and its jail binds the checked
  folder read-only (`--ro-bind-fd`), so a flaw in `--readonly` does not write the project either;
  the unit also names only the layer, not the project, as a writable path. The shim loads the `overlay` module before the module
  lock, mounts the project read-only, compares its inode with the plan, mounts the layer, builds
  the overlay with the options of bubblewrap's unprivileged one (`userxattr`,
  `redirect_dir=nofollow`, no `metacopy`, no index) and moves it alone onto `/work`; neither the
  project nor the layer is reachable by a path afterwards. Then it lays the profile's masks over
  the overlay as bubblewrap does (HUM-481): an empty tmpfs over every masked folder that exists,
  writable and as large as the mask on the host, and an empty read-only file over every masked
  file that exists, each opened beneath `/work` without following a symbolic link and listed in
  the expected mount table. A write to `.env` fails in the guest as under bubblewrap, and what the
  agent puts under `.git/hooks` stays in the mask's tmpfs and never reaches the layer. Root in the guest can still mount the
  layer again and write anything into it, so the background service treats every byte of it as written by
  the attacker: it reads the layer only after every process of the unit has ended, with the scan
  of bubblewrap's working copy (no device, FIFO, socket, setuid bit, foreign overlay
  attribute or symbolic link out of the project is ever applied), and the scan refuses every
  change on, under or above a mask of the profile, because root in the guest can write the
  layer past the masks and a layer written past them must not carry a hook or a secret into the
  project.
  The scan compares paths with the masks exactly, so a project folder that treats names differing
  only in case as one entry is no working copy (HUM-482): when the project root or a folder
  on the way to a mask carries the casefold attribute (`chattr +F` on ext4, f2fs or tmpfs), lies
  on vfat, exFAT, HFS+ or SMB, or names an existing mask entry under the other ASCII case too,
  the start is refused with `SANDBOX_030` and `auto` runs direct; the same check runs again
  before the layer is read and right before an apply writes, and refuses with `SANDBOX_031`. The guest cannot see the
  folding: its virtiofs passes every name to the server on the host, and only that server's
  `openat` folds, so `.GIT/hooks` written into the layer would land in `.git/hooks`. Folding the
  masks instead would need Unicode case folding with normalization (the Kelvin sign folds to
  `k`), which an ASCII comparison misses. The background service also records the device and inode of `upper`
  when it creates the layer and compares them on every read: root in the guest reaches the layer
  directory and can rename or replace `upper`, and a swapped or missing `upper` is `SANDBOX_031`,
  never another directory that is read.
  The host check finds the opened layer at its server as it does the project.
- **The end of the background service ends the session without the guest.** The script waits on the
  lifeline, whose write end only the background service holds; when the background service ends, also by `SIGKILL`, the
  script ends and the service manager stops every process of the unit (`KillMode=control-group`).
  When the background service runs as a service, the unit is also bound to it (`BindsTo`). Root in the guest
  can ignore the end of the control stream; that lifeline inside the guest is defense in depth
  only. A stop of a session stops the unit and removes its runtime directory; what a crash leaves
  behind is stopped and removed at the next background service start (`SANDBOX_041`).
- **Inside, the guest looks like a bubblewrap sandbox** (HUM-445). PID 1 is root in its own
  kernel; the agent and every further shell are not. Before the filter each gives up every
  capability, the bounding set and the ambient set included, sets `no_new_privs` and becomes the
  user that bubblewrap maps into its sandbox (the user of the background service, as the guest's
  `/etc/passwd` says), and the shim proves the result from the kernel before it goes on. PID 1 is
  not dumpable, so the agent can neither read nor write its memory. After the module lock `/sys`
  is an empty read-only tmpfs instead of the guest kernel's sysfs, `/dev/shm` is a tmpfs as
  under bubblewrap, and the host name is the profile's (`sandbox`). Every other tmpfs of the
  profile outside `/work` (`/tmp`, `/var/tmp`, the agent's home) is a tmpfs in the guest as well,
  and so is `/run`, which bubblewrap creates writable on its own root; the shim mounts them before
  the agent starts, with mode 0755, owned by the agent's user, `nosuid` and `nodev` (HUM-466).
  Each holds at most the kernel's default of half the guest's memory, less than under bubblewrap,
  where the default is half the host's. A file of the agent's adapter under the home lies
  read-only on top of its tmpfs as under bubblewrap, and `/run/humanitl` (shim, guest plan,
  modules) stays read-only on top of `/run`: the shim takes a copy of the mount in the read-only
  root before the tmpfs hides it and moves the copy back on top. The expected mount table holds
  all of these, and the socket walk of `single_socket` covers every tmpfs.

### What is different from bubblewrap

- **The trusted computing base grows** by the emulator, the guest kernel, the two file system
  servers (three in a session with a working copy), the vsock device and the user's service manager (K-30 to K-33 in
  [`THREAT-MODEL.md`](THREAT-MODEL.md)).
- **The guest root is read-only; writable extensions are refused.** The project at `/work`, the
  tmpfs of the profile and `/run` are the only writable places in the guest. A profile with
  `mounts.extra_rw` does not start (`SANDBOX_051`, HUM-466) rather than getting the folder
  read-only without a word: a writable extension would be another writable way to the host that
  nothing reviews. The rest of the root, such as `/etc` beside its binds, stays read-only in the
  guest, as bubblewrap's own root tmpfs does once everything is mounted.
- **The working copy needs the overlay module of the guest kernel.** Without it under
  `sandbox.qemu.modules`, `disposable` refuses with `SANDBOX_030`, and `auto` runs direct with
  `SANDBOX_033`. The masks lie on top of the overlay in the guest as under bubblewrap (HUM-481);
  only root in the guest, which the agent is not, could remove them, and the scan never applies
  a change on a mask either way.
- **The terminal travels as a stream** (K-29); a signal of the host reaches no process of the
  guest, an interrupt is a frame.

### Prerequisites

`/dev/kvm` readable and writable, the emulator with `microvm` and `vhost-user-vsock-pci`, the file
system server with `--readonly`, `--fd` and `--cache`, the vsock device with
`--uds-path` and `--groups`, bubblewrap with `--bind-fd` and `--size`, a readable kernel image with virtiofs
built in (`CONFIG_VIRTIO_FS=y` in the configuration beside the image)
and the module directory of that kernel. A missing prerequisite refuses the start with `SANDBOX_045`; the start never falls back to
another backend. `humanitl doctor` has one line per prerequisite of the isolation level "Own kernel" with its reason,
and below the tables one finding with everything that is missing, as `humanitl sandbox backends` does
(HUM-488, #321). One prerequisite is the service itself: in a user namespace of its own, as under the
installed service unit, it cannot inspect the processes of a session, and the level is refused (#309). The user's service manager
needs the cgroup controllers `memory` and `pids` (systemd delegates them by default); without them
a start is refused with `SANDBOX_052` (HUM-485), which `humanitl doctor --probe` shows as well.
