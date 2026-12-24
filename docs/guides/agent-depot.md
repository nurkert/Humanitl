# Agents installed in isolation

Applies to: Humanitl 0.1

By default Humanitl takes the agent from this machine: the adapter finds its program on the
background service's `PATH` or in your bin directories and binds that one file read-only into the sandbox.
**Installing in isolation** is the other way: Humanitl installs the agent once under its own data
directory, inside a sandbox, and every session takes it from there. The agent then never has to
exist on this machine at all.

Claude Code installed in isolation runs with a Claude subscription, an API key or a gateway. The
subscription sign-in (GitHub #191) is a token the background service keeps in the keyring, not a file in
the isolated installation (see [With a Claude subscription](#with-a-claude-subscription)).

This guide says when installing in isolation is worth it, how to switch, what it protects and what it does not,
and what works today. The decision behind it is [ADR-0023](../adr/0023-agent-depot.md); the
security statement is [SECURITY, agents installed in isolation](../SECURITY.md#agents-installed-in-isolation-hum-518-adr-0023)
and [section 5.7](../SECURITY.md#57-the-credential-file-of-an-agent-installed-in-isolation); the threat is
[K-36](../THREAT-MODEL.md#k-36-agents-installed-in-isolation). Every command is in
[`docs/cli.md`](../cli.md#humanitl-agents) and the [CLI reference](../reference/cli.md).

## When to install in isolation

Use it when:

- **you do not want the agent on this machine.** An agent installed on the host can run outside
  any sandbox, update itself and read your whole home directory. Installed in isolation it only ever runs
  inside a Humanitl sandbox; nothing from its isolated installation is started on the host, not even
  `--version` (status and `doctor` read the version from the isolated installation's `manifest.json`).
- **you want to choose when the agent changes.** The version is pinned. Only `humanitl agents
  update` changes it, a running session keeps the version it started with, and inside a session
  the program directory is read-only, so the agent cannot update itself.
- **your company requires it.** Your company can lock the source to `depot` (see
  [Company lock](#company-lock)).

Stay with the host when you run the agent outside Humanitl anyway, or where an agent installed in isolation cannot run
yet: under the isolation level "Own kernel" such a session is refused, and on macOS (Seatbelt) the install run is
refused, so nothing can be installed in isolation there (`AGENT_015`, see [Current limits](#current-limits)).

## What works today

| Agent | Install in isolation | Login inside the isolated installation | Session installed in isolation |
|---|---|---|---|
| Claude Code (`claude`) | yes, from `downloads.claude.ai`, the vendor's signed `manifest.json` verified with the host's `gpg` | with a subscription: `humanitl agents login claude` runs `claude setup-token`, and the background service keeps the token in the keyring (GitHub #191); not yet tried with the real `claude` | yes, with the subscription token, an API key or a gateway (below) |
| Codex (`codex`) | yes, the vendor's whole package from `releases.openai.com`, checked against its list of checksums (no signature) | declared (device login), not tried with the real `codex` | installed in isolation, but see [Current limits](#current-limits) |
| OpenCode (`opencode`) | yes, the release archive from GitHub, checked against GitHub's SHA-256 of an immutable release (no signature, no vendor list) | yes: `humanitl agents login opencode` runs `opencode auth login` in its terminal; pick a provider and paste its key | yes, with the logins stored in the isolated installation |
| pi | yes, its npm package through the vendor's installer, run only in the maintenance run; no check of Humanitl's own (GitHub #202) | none, it reaches a model through the model server | yes, installed in isolation |
| Antigravity CLI (`agy`) | yes, through the vendor's install script, run only in the maintenance run; no check of Humanitl's own, only the vendor's current version (GitHub #202) | none, API key only: `humanitl agents login agy` answers `AGENT_014` | yes, with a Gemini API key |

Why, and what follows, is in [Current limits](#current-limits).

An agent that uses your configured model server needs no login of its own: it counts as ready in the setup,
in Settings and in `humanitl agents status`. The same holds for an agent with a stored access key, its own
or the shared one. An agent that has a login can still be logged in. With `agents.<id>.inference = "own"` the
agent needs its own login as before.

The server has to speak the API of the agent: the Responses API for Codex, the format of the Anthropic API
for Claude Code, the Gemini API for the Antigravity CLI. Humanitl does not check this. Without a key for the
server, Claude Code gets the fixed word `humanitl-no-key` as its token, because the address alone does not
replace a login; the Antigravity CLI uses a server only when a key for it is stored. If `llm.endpoint` is
the address of the agent's own vendor, it is no such server: without a key the agent needs its login.

## Claude Code installed in isolation, step by step

Prerequisites, besides a working Humanitl on Linux ([install](install.md)): `gpg` on the host
(`/usr/bin/gpg` or `/usr/local/bin/gpg`), because the background service verifies the vendor's signature
itself, and `curl` under `/usr`, because the install run downloads with the host's `/usr`
mounted read-only. Claude Code itself is not needed on the host, and it does not hurt there
either: with `depot` as the source, the host install locations the recipe lists (`/usr/bin/claude`,
`/usr/local/bin/claude`, `/usr/lib/node_modules/@anthropic-ai/claude-code`,
`/usr/local/lib/node_modules/@anthropic-ai/claude-code`) are covered in every session.

### 1. Switch the source

```sh
humanitl agents source claude depot
```

This writes `agents.claude.source = "depot"` to your `config.toml` (the same as
`humanitl config set agents.claude.source depot`). `humanitl agents source claude host` switches back and keeps
the isolated installation until `humanitl agents remove claude`. `agents.source` sets the default for every
agent. None of these keys can be set by a profile in the repository.

For a single project, the first-start screen (`humanitl go`, or "New" in the start window of the
app) has a field "Source" beside the agent: it stores the source in the project settings, above
`config.toml`. When you have not set a source, it preselects the isolated installation for an agent installed only
there; a source you set stays as it is. A start of that
project then takes the stored source, and never the other one. Without project settings the
setting above applies.

### 2. Install

```sh
humanitl agents install claude                  # the vendor's current version
humanitl agents install claude --version 2.1.90 # or a fixed one
```

The command asks first (`--yes` does not), then connects this terminal to the **maintenance
run**: a sandbox with the three guarantees and the proxy, without a project. Only
`downloads.claude.ai` passes without a hold, as a rule of this maintenance run that goes when it ends; any
other request waits for a decision as in any session. The maintenance run only downloads: manifest, signature, the
vendor's key and the program. The vendor's installer is not executed, and nothing lands in your
`~/.local/bin`. After the maintenance run the background service checks the downloaded tree, verifies the signature of
`manifest.json` against the fingerprint fixed in Humanitl, compares the program's SHA-256 with the
manifest and only then switches the isolated installation to the new version. A run that fails changes nothing.

```sh
humanitl agents status claude
```

shows the source, the version and `verified`.

### 3. Give Claude Code its access

Claude Code gets its access from Humanitl, never from a file the session writes: a Claude
subscription (next section), or an Anthropic API key from the Anthropic Console, or the address and
key of a gateway. For an API key, the same way as from the host:

```sh
humanitl config set agent.adapter claude
humanitl llm key set          # reads the Anthropic API key from stdin
```

The key lives in the system keyring (or a `0600` file where there is none), never in the
configuration file. Each session gets it as a file inside the sandbox; a small launcher in front
of `claude` moves it into `ANTHROPIC_API_KEY`, so it stands in no command line. Without
`llm.endpoint` Claude Code talks to `api.anthropic.com`. To use a gateway instead, save it as a
server (`humanitl llm server add NAME URL --model MODEL --use`, then `humanitl llm key set
--server NAME`): Claude Code then gets `ANTHROPIC_BASE_URL`, the key as `ANTHROPIC_AUTH_TOKEN` and
the first model as `ANTHROPIC_MODEL`. Either way the inference endpoint passes without a
hold ([SECURITY 5.1](../SECURITY.md#51-the-llm-passthrough)).

Towards `api.anthropic.com` two more requests pass without a hold: Claude Code checks
`https://api.anthropic.com/api/hello` and `https://platform.claude.com/v1/oauth/hello` before its
sign-in shows, and it ends after 10 seconds without an answer. Only these two `GET` requests without a
query pass; you find both rules on the rules page and the requests in the history. With a gateway or
under `llm.cloud = "block"` the rules do not exist, and a block rule of yours goes first
([SECURITY 5.1](../SECURITY.md#the-connection-checks-of-claude-code-360)). Everything else, the steps
of a sign-in inside the session included, waits for your decision.

#### With a Claude subscription

```sh
humanitl agents login claude
```

The sign-in is a maintenance run of the program installed in isolation, without a project. It runs
`claude setup-token`, which, as the vendor documents it, opens the same browser sign-in as `/login`
and prints an OAuth token valid for one year. Only the sign-in hosts (`claude.ai`, `claude.com`,
`platform.claude.com`, `sso.claude.com`) pass without a hold, as rules of this login run. No browser opens
from the sandbox: the address stands in the login run's terminal as text to copy (`--open` opens it on this
computer), and a code the browser shows goes back into that terminal.

The background service reads the login run's output as it passes, recognises exactly one token, and stores
it in the system keyring (or a `0600` file where there is none) under an entry of its own
(`humanitl/agent-claude-signin`). The terminal shows the token masked from the first character after
its prefix `sk-ant-oat01-`; it stands in no log line, no finding, no audit record and no configuration
file. A run that prints no token, two different ones or one out of its form stores nothing and
answers `AGENT_014` with the cause. The login run's terminal is wide enough for any token and keeps its
width; should a token still come broken across lines or by a terminal control sequence, the rest
stays masked as well and nothing is stored, because the token may be cut: sign in again, or store
an API key with `humanitl agents key set claude`.

```sh
humanitl agents status claude   # sign-in: signed in with a subscription, until 2027-12-13
humanitl agents logout claude   # removes the token; the next session starts without it
```

Every session of Claude Code then gets the token the way it gets an API key: as a file inside the
sandbox, which the launcher in front of `claude` moves into `CLAUDE_CODE_OAUTH_TOKEN`; it is in no
command line and not in the session's configuration directory. A gateway (`llm.endpoint`) or an API
key you stored, `agents.claude.api_key_ref` or `llm.api_key_ref`, goes first: then the session gets
that and not the token, and `agents status` says so. The status counts the year from the day the
token was stored and names the date 30 days before it runs out; then sign in again. The vendor says
such a token cannot start Remote Control sessions or fetch claude.ai connectors.

The token is valid for a year, and a session that holds it can copy it and use it outside Humanitl
for that long; `logout` removes it from Humanitl, not at the vendor
([SECURITY 5.7](../SECURITY.md#57-the-credential-file-of-an-agent-installed-in-isolation)). On macOS
the sign-in run is refused like every maintenance run (`AGENT_015`); there Claude Code takes an API
key (`humanitl agents key set claude`). Under `llm.cloud = "block"` the sign-in is refused
(`LLM_014`).

### 4. Start, twice

```sh
cd ~/projects/example
humanitl go
```

The first start of Claude Code with a provider outside this machine asks once whether that is
intended (cloud inference); the answer is kept for this agent and provider. Claude Code then
starts installed in isolation, in a session with a working copy. Start it again: Humanitl does not ask for the cloud
notice again, and it hands the key from its keyring to every session, so no login is needed for
the access. That is shown in CI with a stand-in program for the API-key and gateway path (see
[What CI proves](#what-ci-proves)); what a real Claude Code asks on its own at a start with an
empty configuration directory is not measured yet (see below).

Each session works on its own copy of the isolated installation's configuration; what the agent writes there goes
with the session. A setting meant to stay goes through `humanitl agents config claude`: the agent
runs on a copy, you see every changed file with the keys that run commands highlighted (`hooks`,
`apiKeyHelper`, `statusLine`, `mcpServers`, `env` and more), and only your confirmation takes it
over. A file that is neither JSON nor TOML, or that cannot be read or parsed, is listed as not
checked.

What a real Claude Code shows on its very first start with an API key and an empty configuration
directory, and whether that repeats in every fresh copy, has not been measured yet; the owner
walkthrough does that (HUM-553). CI proves the chain with a stand-in program in place of Claude
Code (below).

### 5. Update, go back, remove

```sh
humanitl agents update claude                   # the vendor's current version
humanitl agents update claude --version 2.1.90  # back to a version the isolated installation still holds, without a maintenance run
humanitl agents remove claude                   # the whole isolated installation: program, configuration, login
```

One maintenance run at a time, and only while no session runs in the background service (`CLI_005`).
`remove` asks first and is refused while a session or a maintenance run uses the isolated installation (`AGENT_018`); the
source setting stays as it is.

**Kept up to date (GitHub #203).** `humanitl agents status --check` (or "Check for updates" in the section
Agents and in the guided setup) asks each installed agent's vendor once for its current version, at the same
address its install asks, only for the version, and shows `version: 2.1.0, newer: 2.2.0`. Nothing leaves on its
own until you switch it on:

```sh
humanitl config set agents.auto_update notify   # at most once a day per installed agent, only shown
humanitl config set agents.auto_update install  # also installs it, only while no session runs
humanitl config set agents.claude.auto_update off   # per agent
```

With `install` the background service runs the same maintenance run as `humanitl agents update`, to exactly the
version the last check named, and only while no session runs and none holds the agent. A running session keeps
its version; the next one starts the new version; the previous version stays for `agents update --version`. A
finished update is one quiet line in the start window and in `agents status`; a failed one shows its cause and
"Try again", and the old version keeps working. The agent never updates itself. The Antigravity CLI names no
version of its own and is not checked.

## What installing in isolation protects

- **No agent on the host.** The program lives under `$XDG_DATA_HOME/humanitl/agents/<id>/`, owned
  by the background service's user, directories `0700`, files `0600` or `0700`, checked on every open
  (`AGENT_013`). It runs only inside a sandbox.
- **A verified, pinned version.** For Claude Code the background service checks the vendor's signature with
  the host's `gpg` and the program's SHA-256. Codex signs nothing; there the background service checks its own
  copy of the vendor's chain: the release metadata names the SHA-256 of
  `codex-package_SHA256SUMS`, that list names the SHA-256 of the package archive. What vouches for
  the chain is TLS to `releases.openai.com`, the same trust the vendor's own installer has.
  OpenCode publishes neither; there the background service checks GitHub's release metadata: the release must
  be immutable, and the archive must have the SHA-256 GitHub names for it. That anchor is weaker:
  the SHA-256 is GitHub's, computed at upload, not the vendor's (ADR-0023, amendment 2026-11-27). The
  session mounts the resolved version directory read-only, never the `current` link, so an update
  never changes a running session.
- **Nothing from a session persists in the isolated installation.** A session gets a writable scratch copy of the
  isolated installation's configuration, which is deleted when it ends. The only thing that may go back into the
  isolated installation is the one credential file the adapter declares, and only through the guard of the
  write-back (next point). Claude Code declares none: its subscription sign-in is a token the
  background service keeps (GitHub #191), so nothing at all goes back into its isolated installation.
- **The write-back guard.** Where an adapter declares the format of its credential file, the
  background service reads exactly that file with `O_NOFOLLOW`, at most 64 KiB, checks every key against the
  format, refuses a token older than the stored one, refuses **another account** (only a login run
  you start can change the account), writes its own serialisation atomically and logs every
  outcome with SHA-256 only (`agent.credential_writeback`). `agents.<id>.credential_writeback =
  false` turns the write-back off.
- **One way to the agent.** With `depot`, a session that names a host copy of the agent, by path,
  through a wrapper or a bind, is refused (`AGENT_017`), and the known host install locations are
  covered inside the sandbox.

## What installing in isolation does not protect

- **Your project.** The isolated installation covers the agent's program and configuration, not `/work`. What the
  agent writes into the project stays there like in any session; a session with a working copy lets you
  review it before it is applied ([SECURITY 5.2](../SECURITY.md#52-the-project-folder-work)).
- **Your own user on the host.** The isolated installation is files of your user. Any other process running as
  you can change them, like any file in your home ([SECURITY 5.6](../SECURITY.md#56-other-known-limits),
  [out of scope](../SECURITY.md#out-of-scope)). Installing in isolation keeps the agent away from the host; it
  does not keep the host away from the isolated installation.
- **A side channel through the credential file.** Within its format the credential file is the
  session's: a compromised session can write a token of the same account that does not work, or
  one that carries a few bytes for the next session. That is a covert channel between sessions of
  the same agent, bounded by the format and 64 KiB, visible in the audit log, and closed by
  `credential_writeback = false` at the price of a new login when the token expires
  ([SECURITY 5.7](../SECURITY.md#57-the-credential-file-of-an-agent-installed-in-isolation)).
- **The account a login run stores.** The guard compares accounts only against the stored file: a
  session that writes another account is refused (`AGENT_016`), but a login run you start may
  store any account, because changing the account is what a login is for.
- **Parallel sessions with a rotating token.** Two sessions renewing the same login with a vendor
  that rotates its refresh token can invalidate each other's token; then log in again.
- **The credential file at rest.** It lies unencrypted in the isolated installation, `0600`, like the vendor's own
  file on the host. Encryption with a key from the keyring is planned (HUM-523).
- **A deliberate copy.** The company lock keeps Humanitl from starting a host agent. It is no
  defence against someone who copies an agent binary to a path no recipe lists.
- **Inference.** Installing in isolation changes where the program comes from, not where its requests go.
  Everything the agent sends to its model leaves through the passthrough as before.

## Company lock

ADR-0023 lets your company lock the source to `depot`, per agent or for all; a lock may only
name `depot`, never `host` (`AGENT_010`). While locked, `humanitl agents source`, `humanitl config
set`, the settings in the app and every other way of writing the source refuse `host` alike, app
and CLI show the setting as fixed by the company, and the host install locations are covered in
every session. The resolver and every write path already take the lock as an input. **The policy
file itself does not exist yet** (BACKLOG section 9, item 21): until it does, no lock is active,
and installing in isolation is only what you choose.

## Current limits

- **Claude Code login.** The vendor does not document the keys of `.credentials.json` or which
  fields of `.claude.json` a session needs to start logged in, and Humanitl never guesses a format,
  so no login file goes back from any session. The sign-in is the token of `claude setup-token`
  instead (GitHub #191). Everything about it is taken from the vendor's documentation and tried
  only with a stand-in program: whether `setup-token` shows the address as text without a browser,
  the exact form of the token and what a real Claude Code asks at its first start with the token
  and an empty configuration directory are measured in the owner walkthrough (HUM-553, item 7).
- **Codex.** `humanitl agents install codex [--version V]` takes the vendor's package
  (`codex-package-<target>.tar.gz`) whole: `bin/codex` beside its helpers, started through the
  link `codex -> bin/codex`, as the vendor's installer does (HUM-566). The maintenance run checks the archive
  against the list before `tar` unpacks it, and the background service checks the chain again on its own copy;
  the binding between the archive and the unpacked tree rests on the maintenance run, which executes nothing
  it downloaded. Whether the real `codex` runs from there, and the device login, are measured in
  the owner walkthrough (HUM-553, item 4). A session with Codex installed in isolation reads
  the `config.toml` you stored with `humanitl agents config codex`, with Humanitl's settings laid over it:
  your own settings apply, and where both set the same key, Humanitl's wins. Humanitl sets the model server
  (`model_provider`, its own provider and, with `llm.models`, `model`), `sandbox_mode = "danger-full-access"`,
  because Codex's own sandbox cannot start inside Humanitl's, the trust of the project, the file store for the
  sign-in, no background server, whose Unix socket the sandbox refuses, and no update check, analytics or
  feedback. The settings of a selected `profile` count as your own;
  `default_permissions` is left out, because it would replace `sandbox_mode`. The result is read-only
  in the session, and your stored file never changes: Codex's own "save as default" (`/model`) reports that it
  cannot write, so save your settings with `humanitl agents config codex`. A stored file that is no valid
  TOML stops the agent's start with `AGENT_013` (GitHub #303); another command, such as `bash`, starts with
  a warning and without your stored settings. With a model server configured, Codex uses it even
  when a cloud sign-in is stored.
  On macOS, where the briefing takes the place of `AGENTS.md` (Codex) and `CLAUDE.md` (Claude Code), the one
  you stored stands below it in the same file. Codex reads an `AGENTS.override.md` instead of `AGENTS.md`: if
  you stored one, the briefing does not reach Codex there.
- **Antigravity CLI.** The adapter exists (HUM-517). `agy` keeps its login in the system keyring,
  and the host's keyring never reaches a sandbox, so installed in isolation it runs with a Gemini API key only
  (`humanitl llm key set`); `humanitl agents login agy` answers `AGENT_014`. There is no verified
  recipe (decided in HUM-566): the vendor's manifest names the current version and nothing fetches a
  chosen one, it points at the program on `storage.googleapis.com`, a host of every Cloud Storage
  bucket, and the only check is a SHA-512 in that same unsigned manifest. Since GitHub #202
  `humanitl agents install agy` runs the vendor's install script inside the maintenance run instead,
  trusted over TLS like the vendor's own instructions; `--version` is refused, since the script
  installs only the vendor's current version. A
  configuration run answers `AGENT_015` as well: no variable moves `agy`'s `~/.gemini`, so the isolated installation
  carries only the program, and each session writes its settings afresh.
- **OpenCode.** `humanitl agents install opencode [--version V]` takes the release archive
  (`opencode-<target>.tar.gz`, on macOS `.zip`) from `github.com/anomalyco/opencode/releases`
  and keeps the one program `opencode` from its top (#110). OpenCode 1.x and 2.x are installed;
  without `--version` the maintenance run takes the latest release, never a prerelease. A version
  from 3 on ends the maintenance run before any download, with a message that names the version and the
  supported range; pin a 1.x or 2.x release with `--version` then (#266). On x86_64 it takes the `baseline` build, which runs on every x86_64 CPU. The check is
  GitHub's digest of an immutable release, a weaker anchor than a signature or a vendor's list
  ([What installing in isolation protects](#what-installing-in-isolation-protects)). OpenCode keeps its logins in `auth.json`
  under its data directory, so the isolated installation's copy is its `XDG_DATA_HOME` and the credential file is
  `opencode/auth.json`; the adapter's own configuration (`XDG_CONFIG_HOME/opencode`,
  `OPENCODE_CONFIG`) is written as for a host install. **Logins:** `humanitl agents login
  opencode` runs `opencode auth login` in the login run's terminal; choose a provider and paste its key
  (a provider's own browser login reaches hosts the recipe does not name, and they wait for a decision like any
  request). Only this login run stores `auth.json` and adds a provider. A session renews what is stored
  (a refreshed OAuth token goes back through the guard), but it never adds or drops a provider: a
  `/connect` inside a session works for that session only, and when it ends the guard refuses the
  file (`AGENT_012`, "the file holds other entries than the stored one … a new provider comes only
  through a login run") and the stored logins stay as they were. Add the provider with `humanitl
  agents login opencode` instead. The guard checks `auth.json` against OpenCode's schema: each
  entry a provider with `type` `oauth`, `api` or `wellknown` and exactly that kind's keys; any
  other kind or key is refused. **OpenCode 2** (#266) keeps its logins in its database
  `opencode.db`, not in `auth.json`, and reads `auth.json` only once, when it creates a new
  database. So a login run of version 2 or later runs `opencode auth login`, then `opencode auth
  export` with its output into a file of the copy (mode `0600`, never shown in the terminal);
  Humanitl reads that file once, removes it, and writes `auth.json` in the form above, which the
  guard checks as usual. Of several credentials for one provider the active one is kept, so a
  second login with a new key replaces the stored one. A credential `auth.json` cannot carry (one
  managed outside OpenCode, an OAuth login with a sign-in method or metadata of its own) keeps the
  stored entry of its provider unchanged when there is one; otherwise it fails the login with
  `AGENT_014` that names the provider, and nothing is stored. Each session starts with
  a fresh database, which imports the stored `auth.json`. With a model server configured, OpenCode 1.x offers
  that server's models only: a stored provider login stays stored and brings no models of its own (#304).
  The exception is GitLab: with its login stored, OpenCode asks GitLab for its models at the start, and that
  request waits for your decision. Humanitl reads the names of the stored logins only at the start, so a preview
  (`humanitl sandbox argv`) does not show the file that carries them.
  Without a model server a session stops with `LLM_012` before OpenCode starts; `humanitl config set
  agents.opencode.inference own` lets OpenCode use its own providers, and a request to one other than OpenCode
  Zen waits for your decision. A token OpenCode 2 refreshes or a provider
  it adds inside a session stays in that session's database and is not written back. **No configuration run:** `humanitl agents config opencode`
  answers `AGENT_015`, because the copy is OpenCode's data directory (sessions, logs, the model
  catalog's cache), not its configuration. Sources, read 2026-11-27: the vendor's
  `install` and `packages/core/src/global.ts`, `packages/opencode/src/auth/index.ts`,
  `packages/core/src/flag/flag.ts`, `packages/opencode/src/cli/cmd/providers.ts` at tag `v1.19.6`
  (`github.com/anomalyco/opencode`, commit `f4e363c`), and GitHub's REST documentation of
  releases (`immutable`, `assets[].digest`).
- **pi** installs through its npm package inside the maintenance run (GitHub #202), checked by
  nothing of Humanitl's own; the version is the one in the package's `package.json`.
- **The vendor's install script for the others.** `agents.<id>.install = "vendor-script"`
  (`humanitl config set`, closed to the profile in the repository) makes Claude Code, Codex or
  OpenCode install through the vendor's own installer instead of the verified recipe. It runs only
  in the maintenance run, with an empty home of its own; the shell profile files it changes are never
  taken over, and `humanitl agents status` names the anchor of every install ("signature checked",
  "checksums checked", "release digest checked" or "vendor's install script, trusted over TLS like
  the vendor's own instructions").
- **Backends.** The isolation level "Own kernel" refuses a session with an agent installed in isolation; Seatbelt (macOS) and the isolation level "Own kernel"
  refuse install, update, login and configuration runs (`AGENT_015`).
- **One maintenance run at a time**, and only while no session runs in the background service (`CLI_005`).

## What CI proves

`daemon/crates/ipc/tests/depot_maintenance.rs` runs the chain in a real sandbox behind the real
proxy, with nothing leaving the machine: the source switched through the RPC,
`install claude --version 2.1.90` with Humanitl's own Claude Code recipe against a stand-in of
`downloads.claude.ai` (a stand-in program and a manifest signed with a test key, verified by the
host's `gpg`; only the fingerprint differs from the real recipe), two sessions in a row that reach a stand-in endpoint through `ANTHROPIC_BASE_URL`
with the stored key and never reach the stand-in's login prompt, each on a fresh copy of the
configuration, then `remove claude`, after which no file named `claude` is left under the test's
home, and the directories of its `PATH` hold the same as before. The subscription sign-in runs there
with a stand-in for `claude setup-token` that shows an address, waits for a pasted line and prints a
token: two different tokens store nothing, one is stored and named by `agents status`, and the next
session finds `CLAUDE_CODE_OAUTH_TOKEN` set while the token stands in no command line of the machine,
no other variable, no file of its configuration directory, no log line and no audit record; after
`agents logout claude` the next session starts without it. A real release, its real signature and a
real subscription sign-in are not part of CI.

### Every agent, and a fresh machine

`daemon/crates/ipc/tests/agent_contract.rs` walks every agent the registry of adapters knows, never
a list by hand, with a stand-in shaped like it (`tests/agent-contract/stand-ins/<id>.sh`): the
install in isolation through the vendor's installer at the address of the real recipe, the sign-in
in the declared form (a pasted code with a token for Claude Code, a device code for Codex, provider
and key typed into the sign-in's terminal for OpenCode), two sessions in a row without a new sign-in that each
find the briefing, the credential or key, the directory of the copy and the switches against
self-updates, then a session with the agent's own key, one with its own providers where it
declares them, and one after `humanitl agents logout` that finds no sign-in. Each stand-in reports
what it read at the real agent's place as a checksum; keys, sign-in code, the marker in the copy and
the decision deadline the briefing names are random each time, so a stand-in that only claims
fails. An agent in the registry without a stand-in, or with a declared capability its stand-in does
not cover, fails the test.

The job `clean-machine` installs the package of the same commit on a fresh Debian stable and a
fresh Ubuntu LTS, runs `humanitl doctor` as a normal user and walks the same contract through the
package's own background service and CLI, with real `npm` for the agents their vendor ships as an
npm package (`tests/agent-contract/clean-machine/`). It runs in containers whose seccomp, AppArmor
and `/proc` masks of Docker are lifted, because they forbid the user namespaces the sandbox needs;
the kernel is the CI runner's.

### What the contract test proves and what the walkthrough measures

The stand-ins answer the way the vendors' documentation says the real agents do; none of them is a
real agent, and nothing is downloaded at test time. What a real agent asks on its first start,
whether a second session starts without those questions, and whether its real sign-in ends the way
its stand-in's does, is measured in the owner walkthrough (HUM-553, item 8): one walk per agent
with the real program. Its results are added here with date and version; where a real agent
answers differently, its stand-in and the test change with it. Until then nothing here claims more
than the stand-ins show.
