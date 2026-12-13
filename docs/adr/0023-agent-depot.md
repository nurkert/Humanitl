# ADR-0023 · Agent depot: an agent installed and logged in once, inside Humanitl only

Applies to: Humanitl 0.1

Status: Proposed
Date: 2026-11-16

## Context

Today the agent program comes from the host. The adapter finds it on the
daemon's `PATH` or in the user's bin directories, and the daemon binds that
one native file read-only at `/run/humanitl/agent/<name>` (HUM-278,
`daemon/crates/sandbox/src/agent/locate.rs`); scripts and npm entry points are
not bound. The agent's home in the sandbox is a tmpfs, the adapter's own files
come in read-only (`/etc/humanitl`, `$XDG_CONFIG_HOME/<agent>`), and the
host's login of the agent (`~/.claude`, `~/.codex`, the keyring) never reaches
the sandbox (HUM-514, HUM-515, HUM-517).

That has two consequences the owner does not want (2026-11-16):

- To run Claude Code, Codex or `agy` in Humanitl, the user first installs it
  on the host, where it can run outside any sandbox, update itself and read
  the whole home directory. The owner does not want such agents on the host
  at all.
- A login made inside a sandbox is lost with the sandbox. Every disposable
  session asks for the login again, and every project for its settings.

Hard constraints:

- The three sandbox guarantees and `tests/escape/` stay as they are; the
  depot adds no door and no mount the agent can write through to the host.
- The default stays today's behaviour. Nothing changes for a user who does
  not choose the depot.
- Every capability is an RPC first; app and CLI are thin clients (ADR-0018).
- No own cryptography; no new port (ADR-0015).
- The main new threat is persistence: whatever one session writes into the
  depot runs in every later session of every project.

## Decision

We add an optional **agent depot**: a store per agent, owned by the daemon,
under its data directory (`$XDG_DATA_HOME/humanitl/agents/<id>/`, mode
`0700`), never under a path the host's shell or the agent's host install
uses. The agent is installed and logged in there once; every Humanitl sandbox
of that agent then takes program, configuration and login from the depot.

**Nothing of this is on by default.** `agents.source = "host"` stays the
default for every agent, and the adapter finds the program on the host as
today.

1. **Configuration** (all `x-project-scope = denied`):
   - `agents.source`: `"host"` (default) or `"depot"`, the default for every
     agent.
   - `agents.<id>.source`: the same per agent (`opencode`, `pi`, `claude`,
     `codex`, `agy`); unset, `agents.source` applies. Switching back to
     `"host"` keeps the depot data until `humanitl agents remove <id>`.
   - `agents.<id>.credential_writeback`: `true` (default) or `false`; see
     point 4.
   - The company policy file (BACKLOG section 9, item 21) may lock the source
     to `"depot"`, per agent or for all. A lock may only name `"depot"`.
     While locked, a host agent is refused with a `Diagnostic` that names the
     policy as the source, and app and CLI show the setting as fixed by the
     company. Until item 21 exists, the resolver takes the lock as an input
     and the tests supply it. The lock binds every way of writing the
     setting: `humanitl agents source`, `humanitl config set
     agents.<id>.source`, the generic settings row and `ChangeSetting` are
     refused alike.
   - **Every launch path follows the source.** With `"depot"`, and always
     under the lock, the program comes from the depot, whichever way the
     session was started: `humanitl go`, `humanitl run`, the app, or a
     command given in `agent.command` or after `humanitl run --`. Such a
     command may add arguments and may name the depot program by its name;
     a host path, or a program on the host that the adapter recognises as
     its agent (`claude`, `codex`, `agy`, also through a wrapper path), is
     refused with `AGENT_017`. Under the lock this holds for every adapter
     and without exception; without it, `"host"` keeps today's behaviour.
     There is one guard, on the final command the sandbox receives
     (`PlanRequest`), in the sandbox crate before any backend plans, so the
     configured agent, `agent.command`, a caller's `run --` command and the
     app all pass it; no start path resolves or binds a program after it.
   - **Known host installs are masked.** A launch check cannot stop a shell:
     the default profile binds the host's `/usr` read-only, so `humanitl run
     -- /bin/sh -c /usr/bin/claude` would reach a host install there. With
     `"depot"`, and always under the lock, the launcher therefore covers the
     host install locations the adapter's recipe lists (for Claude Code
     `/usr/bin/claude`, `/usr/local/bin/claude`, the npm global directory
     `/usr/lib/node_modules/@anthropic-ai/claude-code`; the host's home is
     not mounted) with an empty read-only mount, so a recognised host agent
     is not reachable inside the sandbox. Only locations that exist on the
     host are masked; an absent one is skipped, because there is nothing to
     reach and bwrap cannot create a mount point under the read-only
     `/usr` (`EROFS`). Seatbelt on macOS has no mounts: there the masks are
     explicit deny rules (`file-read*` and `process-exec`) for the same
     paths, placed after the rule that allows reads outside the private
     trees, because in SBPL the last matching rule wins.
   - **Limit.** The lock keeps Humanitl from starting or exposing a host
     agent. It is no defence against a user who deliberately copies an
     agent binary to a path no recipe lists: on their own machine the user
     controls that, and the company policy file does not claim otherwise.

2. **Layout of a depot**, decided by the daemon, never by the agent:
   - `program/<version>/`: the agent's files as the install left them, plus
     `manifest.json` written by the daemon (version, source URL, SHA-256 of
     every file, signature result where the vendor signs, time). Only
     regular files, directories and relative symlinks that stay inside the
     tree are accepted; sockets, FIFOs, devices, hard links out of the tree
     and set-uid or set-gid bits make the install fail.
   - `config/`: the agent's configuration (`CLAUDE_CONFIG_DIR`,
     `CODEX_HOME`, `~/.gemini/antigravity-cli` and the like), changed only
     through a deliberate maintenance run (point 5).
   - `credentials/`: the one credential file the adapter declares, `0600`,
     optionally encrypted at rest with a key from the keyring (point 6).
   The daemon never executes anything from the depot on the host, not even
   `--version`; versions come from `manifest.json`.

3. **In a session** the depot is mounted through the backend-neutral
   `LaunchPlan`, so bwrap, Podman, the kernel level and Seatbelt carry it the
   same way:
   - `program/<version>/` read-only at `/run/humanitl/agent/`. The plan binds
     the resolved version directory, never the `current` link, so an update
     never changes a running session. This is a new mount kind of the
     daemon, next to today's `AgentProgram` (one regular file, HUM-278): a
     directory, checked before every bind with the trust rules of
     `locate.rs` (owner, no write for others, no symlink out of the tree)
     applied to every entry of the version directory. Adapters cannot add
     it.
   - `config/` and the credential file are **copied** into a per-session
     scratch directory on the host, which is bound writable as the agent's
     configuration directory. Agents write their configuration directory
     all the time (Claude Code its `.claude.json`), so a read-only mount
     would break them. The agent writes its state into the copy as it does
     today in its tmpfs home; at the end of the session the copy is
     deleted. The guarantee is: **nothing a session writes persists into
     the depot, except the guarded credential file (point 4).** A
     compromised agent can change its own configuration for the rest of its
     own session, and only there. That is no new risk: the same agent can
     already run any command in that session, and with a host source today
     its tmpfs home behaves the same; what the depot must prevent, and does,
     is that such a change reaches a later session.
   - Self-update in the session is off through the adapter's documented
     switch (Claude Code `DISABLE_UPDATES`, Codex
     `check_for_update_on_startup = false`, `agy` to be verified); the
     read-only program directory makes it fail even if the switch is missed.

4. **Credential write-back guard.** Access tokens expire and some providers
   rotate the refresh token on every use, so a credential discarded with the
   scratch would force a new login. The daemon therefore takes back exactly
   one file, the adapter's declared credential file, and only after checking
   it:
   - opened with `O_NOFOLLOW` relative to the scratch, a regular file, at
     most 64 KiB;
   - parsed with the adapter's format: known keys only, values of the
     expected type and shape. On the **first login** no stored file exists;
     then the file is checked against the adapter's schema alone (required
     keys present, types, value shapes, size cap). Every later write-back
     is checked against the schema **and** against the stored file: no key
     added or dropped compared with it, same shape per value;
   - not older than the stored one where the format carries an expiry, and,
     where the format names the account (a `chatgpt_account_id` claim, an
     email), the same account as at login; a different account is refused,
     not swapped in;
   - written atomically (`0600`, temporary file and `rename`) under a lock
     per agent; an audit entry records agent, session and the SHA-256 of old
     and new file, never their content.
   A refused file leaves the stored credential unchanged and yields an
   `AGENT_*` finding on the session. With `credential_writeback = false`
   nothing is taken back; the login then lasts as long as the stored token.
   The daemon takes the file back when it changes (polled) and at the end of
   the session, so a token refreshed in a long session is not lost to a
   crash.

5. **Install, update, login and configuration are maintenance runs** inside
   a normal Humanitl sandbox, never on the host:
   - no project directory, no host data; `HOME` is a scratch seeded from the
     depot;
   - network only through Humanitl, with session rules from the adapter that
     allow its package or download hosts (install, update) or its login
     hosts (login); everything else is held as in any session;
   - the version is pinned: `install` takes the version the user names or
     the vendor's current one, records it, and `update` is the only way to
     change it; where the vendor publishes a signature (Claude Code: a
     manifest signed with the key
     `31DD DE24 DDFA B679 F42D 7BD2 BAA9 29FF 1A7E CACE`), the run verifies it
     with the host's `gpg` inside the sandbox and the result goes into
     `manifest.json`. Where the adapter declares a signature, a missing or
     failing `gpg` fails the run closed with `AGENT_011`; nothing is
     committed unsigned;
   - after a successful run the daemon commits: the install moves the
     program tree into `program/<version>/` and switches `current`; the login
     takes **only the authentication data** through the guard of point 4:
     the adapter's credential file, and where an agent keeps account data
     in a file that also holds configuration (Claude Code's `.claude.json`
     mixes account state with `mcpServers` commands), only named fields the
     daemon extracts and writes into the depot's copy itself, never the
     file as written by the agent. Everything else the login run wrote is
     discarded; a change of configuration goes only through the confirmed
     configuration run. A configuration run shows the
     changed files as a list, with keys that execute commands (Claude Code
     `hooks`, `apiKeyHelper`, `statusLine`, `mcpServers`, `env`; the
     equivalents of the other agents) marked, and commits only after the
     person confirms in app or CLI.

6. **Credentials at rest** are `0600` files in a `0700` directory. With
   `agents.encrypt_credentials = true` they are encrypted with an AEAD from
   an established crate, the key in the system keyring like `llm.api_key_ref`
   (`config/src/secret.rs`); without a keyring the setting is refused, never
   silently stored next to the data.

7. **Login.** The browser opens on the host with the login URL; the agent in
   the sandbox cannot reach the host and the host browser cannot reach the
   sandbox's loopback. Per agent, from the vendor's documentation
   (2026-11-16):
   - **Claude Code** prints the URL and offers `Paste code here if
     prompted`: the browser shows a code that the person pastes into the
     terminal (code.claude.com/docs/en/authentication). Credentials live in
     `$CLAUDE_CONFIG_DIR/.credentials.json`, mode `0600`.
   - **Codex** returns the token through a callback on `localhost:1455`,
     which a sandbox cannot receive. Its device flow `codex login
     --device-auth` needs no callback but must be enabled in the ChatGPT
     security settings (learn.chatgpt.com/docs/auth). Codex keeps the login
     in `$CODEX_HOME/auth.json` with `cli_auth_credentials_store = "file"`.
     Fallback when the device flow is off: the person pastes the callback
     URL from the browser's address bar into Humanitl, and the daemon
     replays it to `127.0.0.1:1455` inside the login sandbox, after checking
     that it is exactly that callback. The replay exists only on backends
     where the sandbox has a loopback of its own that the agent may bind
     (bwrap, Podman, the kernel level). Under Seatbelt on macOS the profile
     lets the agent bind only the session's two ports and shares the host's
     loopback, so there the device flow is the only supported way; with
     the device flow switched off, the login ends with `AGENT_014`, whose
     `fix` names the ChatGPT setting.
   - **`agy`** offers a headless flow with a pasted code
     (antigravity.google/docs/install, tab CLI), but stores its tokens in the
     operating system's keyring (Secret Service over D-Bus). The host's
     session bus is never passed into a sandbox. Whether `agy` falls back to
     a file is open; until verified, the depot supports `agy` with an API
     key (`modelProvider = "gemini"`, `GEMINI_API_KEY` from Humanitl's
     keyring) and not with a stored login.
   App and CLI open the URL on the host only on the person's click, and only
   for the hosts the adapter declares for login; a URL to any other host from
   the agent's output is shown, not opened.

8. **Control.** One RPC per capability (ADR-0018): status of all agents
   (effective source with origin and lock, installed version, signature,
   logged in, last write-back, size), set source, install, update, login,
   configure, remove. Maintenance runs are sessions with a terminal, so app
   and CLI attach to them as to any session. CLI `humanitl agents
   status|source|install|update|login|config|remove`; app section "Agents"
   with one card per agent.

## Rationale

- Storing is not running. The depot is files on the host; every byte of it
  that executes, executes inside a Humanitl sandbox. No kernel isolation is
  needed for the depot itself, and the sandbox around install and login is
  the same one that already holds the agent in a session.
- A read-only program and a configuration copy that is discarded with the
  session turn "a compromised session writes a hook into the depot" from a
  persistence into a change that ends with that session. The one file that must flow back is narrow enough to check:
  a token file has a known shape, a settings file does not.
- Copying `config/` into a scratch instead of an overlay works on every
  backend through the existing plan (bind mounts on bwrap and Podman,
  virtiofs on the kernel level, path rules on Seatbelt); configuration
  directories are small.
- Maintenance runs as sessions reuse what exists: the terminal stream, the
  hold, the rules and the recording. The person sees every request of an
  install or a login like any other.
- Pinning the version and turning off self-update makes an update a
  decision with a record, and keeps the program the same for every session.

## Rejected alternatives

- **Write the whole configuration back after each session.** Comfortable,
  and exactly the persistence this decision is about: a prompt-injected
  session would add a `hooks` entry or an MCP server that runs in every
  later session of every project.
- **Mount the host's login (`~/.claude`, `~/.codex`) into the sandbox.**
  Needs the agent on the host, gives the sandbox the host's live
  credentials and lets a session change them for the host too. HUM-514
  keeps this as a separate switch with a warning, outside this decision.
- **Run install and login on the host and only store the result.** Runs an
  untrusted installer and program on the host, the thing the owner wants
  to avoid.
- **A container image per agent.** Ties the depot to the Podman backend and
  leaves bwrap, the kernel level and Seatbelt out; an image also mixes
  program and login.
- **Forward the host's `localhost:1455` into the login sandbox.** An inbound
  connection into the sandbox is a second door; the paste of the callback
  URL replayed inside the sandbox needs none.
- **Pass the host's D-Bus session bus for `agy`'s keyring.** Opens the whole
  host keyring and every service on that bus to the agent.

## Consequences

- One new configuration section `agents` (next to `agent`, which picks the
  adapter), a depot directory, one RPC group, a CLI command group and an app
  section; the core does not change. New mount kind: a depot version
  directory, daemon-only, next to the single-file `AgentProgram`. The adapter trait grows by optional
  declarations (install recipe, update switch, credential file and format,
  login hosts and flow, keys that execute commands); an adapter without them
  supports only `"host"`.
- A new declared side channel: the credential file carries a few kilobytes
  from one session to every later one, across projects. The guard limits it
  to the format and to the same account; it cannot tell a token the
  provider issued from one a session made up in the same shape.
  `docs/SECURITY.md` (section 5), `docs/THREAT-MODEL.md` (new entry K-36) and
  the side-channel table in `README.md` say so in the same commit as the
  write-back.
- Every session of that agent holds the same login. A compromised session
  can use or send the token as today with a login inside the sandbox; it can
  no longer make the login outlive a `remove`, and no longer plant code for
  later sessions.
- Two parallel sessions of an agent with rotating refresh tokens can
  invalidate each other's token; the guard never writes an older token over
  a newer one, and the person may have to log in again. The doctor and the
  status say which session wrote last.
- The depot protects against the agent and against accidental execution,
  not against other processes of the same user on the host, which can read
  and change files under the user's data directory as they can today.
- `agy` starts with API-key support only, until its storage without a
  keyring is verified.

## Adding an agent to the depot

Every part of the depot (the core, the guard `AGENT_017`, the masks, the `Agents` RPC, the CLI
and later the app section) iterates over the registered agents and names none itself (HUM-518).
An agent joins in two places:

1. one `KnownAgent` in `daemon/crates/sandbox/src/agent/depot/recipe.rs` (`KNOWN`): identifier,
   display name, program name, its host install locations to mask (always, recipe or not), and,
   once every value is sourced from the vendor's documentation, its `DepotRecipe` (program inside
   the version directory, configuration variable, self-update switch, credential file, install
   hosts for HUM-519, login flow for HUM-520); without a recipe `depot` answers `AGENT_015`;
2. one line in the macro `known_agents!` in `daemon/crates/config/src/agents.rs`, which gives the
   identifier, the field `agents.<id>` and its branch of `AgentsConfig::settings`.

The schema snapshot, `docs/CONFIG.md` and the reader register then name the new keys, and their
tests say so. A test walks every registered entry and holds the invariants (install locations
named and absolute, a plain program name, a credential file inside the configuration copy, the
same identifiers in both places; a credential file may lie one directory deep, see the amendment
of 2026-11-27), so a new entry is checked without a new test. What cannot be
data stays in the agent's adapter (`AgentAdapter::depot_recipe` may override the table).

### Amendment 2026-12-12: the descriptor is the one place (GitHub #197)

The two places above are replaced by one. An agent is described by the
`AgentDescriptor` next to its adapter (`daemon/crates/sandbox/src/agent/<id>.rs`); its
`KnownAgent` part carries identifier, display name, program, host install locations and the
`DepotRecipe`, whose sourced constants may stay in `recipe.rs`. `KNOWN` is gone:
`recipe::known_agents()` derives the list from `AdapterRegistry::builtin`, and the registry is
the only list. Besides the adapter module the agent gets one line in `AdapterRegistry::builtin`
and its identifier one line in the table of `humanitl_core::agents` (the macro
`with_agent_ids!`), from which `humanitl-config` generates the field `agents.<id>`; a test pins
that table against the registry. `catalog/hidden.toml` names the per-agent leaves once as
`agents.*.<leaf>`. `tools/check_agent_names.py` keeps every other place free of agent names.

## Addendum 2026-11-23: The source as part of the project choice (#15)

Point 1 makes the source a setting per agent, and a start never falls back
to the other source. On the first-start screen (ADR-0024 point 3) that left
an agent that lies only in the depot with the default `host`, not
available, and the screen could not change it; the person had to know
`humanitl agents source`. That contradicts "everything preset, nothing
required". The source therefore also becomes a key of the project choice:

1. **Allow-list.** `PROJECT_CHOICE_KEYS` carries `agents.<id>.source` for
   every registered agent (`SOURCE_KEYS`, from the same `known_agents!`
   line, so a new agent needs no third place). The project choice
   overrides `agents.<id>.source` and `agents.source` per project; the
   project profile from the repository stays closed to both
   (`x-project-scope = denied`). The source picks only where the program
   comes from; both sources run in the same sandbox, so the choice touches
   none of the three guarantees.
2. **Proposal.** `Projects.proposal` (HUM-536) decides, never a client
   (ADR-0018). The option of every agent carries `agents.<id>.source` in
   its pairs, and a field `agent_source` after `agent` offers `host` and
   `depot` for the chosen agent, each with its pairs, its availability and
   its reason. The preselected source is, in this order: `depot` under a
   lock; the effective source when it is set anywhere (`agents.<id>.source`
   or `agents.source` in `config.toml`, the environment, the project choice,
   the company policy) or when the project already has a stored choice,
   also one from before this addendum without a source, because that is
   the source its start takes; only an unset source of a project without a
   stored choice is preselected by readiness, `host` where the agent is
   ready there, else the depot where it is ready there. So the default is
   always the start that the saved choice would make, and nothing the
   person set is switched silently. The defaults line names it ("Claude
   Code from the depot"). With `Proposal.cli_overrides` (`humanitl go
   claude`) the choice to save comes without the session values but keeps
   the shown agent's `agents.<id>.source`. The contract stays at 1.62: the field and its pairs
   are values of the existing generic messages, and a client that does not
   know `agent_source` shows it under its id.
3. **Start.** A start without a screen and with a stored project choice
   takes its source. Without a project choice point 1 applies unchanged:
   the effective source, and never a fallback to the other one. The
   preselection never reaches a start that nobody saved; the line of
   `humanitl go --yes` saves the defaults before it starts.
4. **Lock.** A company lock of the source wins: the field `agent_source` is
   read only with the policy as its origin (`SettingLock`), `host` is not
   available and names the policy (`AGENT_010`), no pair carries the
   source, and a choice that names it is `CONFIG_024` when it is saved and
   when a start loads it, whatever its value, like any locked key of the
   choice (HUM-534).

## Amendment 2026-11-27: GitHub release digest (#110)

**Context.** Point 5 admits an install whose download the daemon can check:
a vendor's signed manifest (Claude Code) or, since HUM-566, a vendor's list
of checksums whose SHA-256 its release metadata names (Codex). OpenCode
publishes neither. Its releases on GitHub carry no list and no signature of
the CLI archives (its release workflow signs only the macOS and Windows
binaries with the platforms' code signing), and its own installer verifies
nothing (`install` at tag `v1.19.6`, read 2026-11-27). What exists is
GitHub's own metadata: for every asset the SHA-256 GitHub computed at upload
(`assets[].digest`, `sha256:<hex>`), and for the release the flag
`immutable`, which says that its assets and its tag can no longer change
(docs.github.com, "Get a release" and "Immutable releases", read
2026-11-27). OpenCode's releases are immutable (`v1.19.6`: `"immutable":
true`).

**Decision** (owner, 2026-11-27). A third way of checking, `ReleaseDigest`
beside `SignedManifest` and `ChecksumList`, one per recipe:

1. The run downloads the release metadata from `api.github.com`
   (`releases/tags/v<version>`), refuses a release that is not immutable,
   downloads the archive from `github.com` (redirected to
   `release-assets.githubusercontent.com`), compares its SHA-256 with the
   digest before `tar` sees it, and unpacks it. The recipe names exactly
   these three hosts with their evidence.
2. The daemon reads its own copy of metadata and archive after the run and
   checks: the metadata names the release of the version the run
   installed; `immutable` is `true` itself (missing, `false` or any other
   value is refused); exactly one asset carries the archive's name, with a
   SHA-256, and the archive has it. Hashing is `sha2`, as for a list; no
   cryptography of Humanitl's own.
3. `manifest.json` records such an install as `unsigned`, as one checked
   against a list.

**Consequence.** The trust rests on GitHub, not on a statement of the
vendor's. A list of checksums is at least the vendor's own file; GitHub's
digest only says what was uploaded. Whoever can publish a release in the
vendor's repository (a maintainer's stolen token, a compromised release
workflow) publishes an archive whose digest matches, and only TLS to GitHub
vouches for the metadata. Immutability closes the narrower gap of an asset
swapped after publication, so a version once checked stays the same bytes.
`docs/SECURITY.md` and `docs/THREAT-MODEL.md` name this anchor as weaker than
a signature and a list. A vendor that later signs or publishes a list moves
to that kind of check.

**Credential file one directory deep.** OpenCode keeps its logins in
`auth.json` under its data directory (`$XDG_DATA_HOME/opencode`), which
`OPENCODE_CONFIG_DIR` does not move. Its recipe therefore names
`XDG_DATA_HOME` as the variable that points at the depot's copy, and the
credential file `opencode/auth.json`. A credential path is a relative path
inside the copy of at most a directory and a file, never absolute and never
with `..`; the guard opens every directory on the way relative to the one
before with `O_NOFOLLOW`, and the depot keeps the file under its name in
`credentials/`.

**Login and format** (lead's decision, 2026-11-27). `OpenCode`'s `auth.json`
maps a provider's identifier, any string, to an entry whose `type` is
`oauth`, `api` or `wellknown`. The guard gets a map form (`EntryMap`): every
top-level key an entry name, every value an object of a declared kind with
exactly that kind's keys; an unknown kind is refused. The login run is
`opencode auth login` in the run's terminal (`LoginFlow::TerminalPrompt`),
and as for every agent only a login run stores the first file and changes
which providers it holds: a session's write-back must hold exactly the
stored entries, each of the same kind with the same keys (values such as a
refreshed token may change). A configuration run is refused for `OpenCode`
(`DepotRecipe::config_refused`): its copy is the data directory, not
configuration.

## Amendment 2026-12-13: a key per agent and the agent's own options (GitHub #199)

Point 1 left one key for every agent, `llm.api_key_ref`, delivered to whichever agent starts. A
person who uses Claude Code with an Anthropic key and Codex with an OpenAI key had to swap it
before each start. Decided:

1. **A key per agent.** `agents.<id>.api_key_ref` references the agent's own key in the keyring
   (`secret-service:humanitl/agent-<id>`, `keychain:` on macOS, `file:agent-<id>` without a
   keyring), never the key itself. It is stored through `LlmKey` with `agent`, from `humanitl
   agents key set <agent>` (stdin only) or the sign-in step of the guided setup. Only an agent
   that speaks to its own provider takes one (`AgentCapabilities.own_key`, the inverse of
   `uses_model_server`); an agent that reaches a model only through the model server keeps the
   server's key.
2. **Precedence.** The start resolves the agent first, then its key: `agents.<id>.api_key_ref`
   before `llm.api_key_ref`. With an own key the model server drops out of that session
   (endpoint, models, saved servers), so the key only goes to the agent's own provider, and
   passthrough, cloud notice and the recording's mask read the same resolved configuration
   (`humanitl_config::apply_own_key`). `llm.api_key_ref` stays the fallback for every agent
   without its own key and the key of the model server. `humanitl agents status`, the RPC
   `Agents` (`AgentDepot.key_origin`, `key_ref`) and the settings name the origin.
3. **The agent's own options.** `agents.<id>.options.<name>` is an open group of the schema:
   every name a leaf of its own with its own origin, merged per name across levels, and closed
   to the profile in the repository as a whole. Which names exist, with type, default, project
   lock and one sentence in both languages, the agent's descriptor declares
   (`AgentDescriptor.options`); the start, `SetConfig` and `humanitl config set` refuse an
   undeclared name or value with `CONFIG_003`. The catalog draws a row per declared option. The
   first one is pi's `web_access`, before `agent.pi.web_access`; the old name keeps working as an
   alias of `agents.<id>.options.<name>` and loading says so (`CONFIG_005`).
4. **Own inference through the descriptor.** The settings row `agents.<id>.inference` is no
   longer one const row per agent but drawn by the background service for every agent whose
   adapter declares its own providers, from one template with the product name filled in.

Rejected: options typed per agent in `humanitl-config` (the crate cannot know the adapters,
and a second table of option types next to the id table would be a second place of an agent);
a free table for the options (a higher level would replace the whole table and could reset
an option it does not name).

## Amendment 2026-12-13: the vendor's install script as a second install path (GitHub #202)

Point 5 admitted only recipes the background service can check: a signed manifest, a list of checksums, or
GitHub's digest of an immutable release. pi had no recipe, the Antigravity CLI was refused
(HUM-566), and every change of a vendor's release layout broke a recipe. Every vendor publishes an
install script that installs its agent cleanly. The owner decided on 2026-12-12 that it may run as a
second path, inside the maintenance run. Decided:

1. **A second recipe kind, `VendorInstaller`, as data in the descriptor**
   (`DepotRecipe::vendor`): the address of the vendor's script with its shell and words (or the
   name of an npm package), where the program lands relative to the run's home, the files that
   must exist, where the version comes from (a version file of the vendor's, or the program's
   answer to its version words), and the hosts it needs with evidence. No agent brings code of
   its own; one generic run script runs every one.
2. **Only in the maintenance run.** The same sandbox as every install (three guarantees, no
   project, the host's `/usr` read-only, only the declared hosts without a hold as rules of this
   run). The script gets an empty home of its own inside the maintenance run's directory; whatever it
   writes there is the tree the background service takes over, the shell profile files it changed
   excepted. A `sudo` on its `PATH` fails and marks the cause; a `sudo` called by an absolute path fails without privileges and leaves only its own output as the cause. It never runs on the host, not even
   `--version`: the version probe runs inside the same maintenance run.
3. **Takeover as for every recipe.** The tree checks of `adopt` (owner, modes, links only inside,
   size and entry caps); an absolute link to a place inside the script's home becomes the
   relative link to the same place, any other is refused. The program must exist and be
   executable, reached through links inside the tree if need be, and the background service names it with
   its own link at the top. The manifest records the anchor `vendor-script`. A failed run
   changes nothing and names its cause.
4. **Which agent takes which path.** The verified recipes stay the default where the vendor
   offers a check (Claude Code: signed manifest; Codex: list of checksums; OpenCode: GitHub's
   release digest). `VendorInstaller` is the recipe of pi (its npm package) and of the
   Antigravity CLI (its install script), and the path a person may choose for the others with
   `agents.<id>.install = "vendor-script"`. A dedicated key, not an option of the agent
   (`agents.<id>.options`): the choice is the depot's and the same for every agent, the
   configuration validates it as an enumeration with the default `verified`, and it is closed
   to the profile in the repository so a cloned project cannot lower an install's anchor.
5. **Said where it is chosen.** `humanitl agents status`, its `--json` and the guided setup
   name the anchor of each install (`AgentDepot.install_anchor`, contract 1.67): "signature
   checked", "checksums checked", "release digest checked" or "vendor's install script, trusted
   over TLS like the vendor's own instructions".

What this path does not check: nothing of the download. TLS to the declared hosts binds the
program to its vendor, the same trust the vendor's own instructions ask for, and the version is
the maintenance run's word. What it bounds: where the script can reach and write, and what of it
reaches the isolated installation. `docs/SECURITY.md` and threat K-36 say the same.

Rejected: running the vendor's script on the host (the point of the depot is that nothing of an
agent's install runs there); a per-agent installer in code (every vendor change would need a
release of Humanitl, and the depot core would name agents); taking over the whole home with
the profile files (they would carry the script's `PATH` changes into nothing that reads them,
and a profile is the classic place to persist).

The contract test of every agent (GitHub #201, `daemon/crates/ipc/tests/agent_contract.rs`) runs
this path for every registered agent with a stand-in installer at the address of the real recipe; an
npm package is replaced there by a script that writes the same files, and the job `clean-machine`
runs the real `npm` against a stand-in registry.

## Amendment 2026-12-13: a sign-in may be a token the background service keeps (GitHub #191)

Point 4 made a login a file inside the isolated installation, written back from sessions through a
guard. For Claude Code that never worked: the vendor does not document the keys of its credential
file, Humanitl never guesses a format, and a login typed inside a session was lost with the
session's copy. Whoever uses Claude Code with a subscription could not use it under Humanitl
without signing in again in every session. The vendor documents a credential made for this case:
`claude setup-token` prints a token valid for one year, saved nowhere, which Claude Code reads from
`CLAUDE_CODE_OAUTH_TOKEN`. Decided:

1. **A sign-in may be a secret the background service keeps and hands out**, not only a file in the
   isolated installation. The login recipe declares it as data (`LoginRecipe::token`, a
   `TokenSignIn`: the prefix of the token, the bounds of its length, the variable it goes into, its
   validity in days and the evidence). Such an adapter declares no write-back: no credential file
   goes back from any of its sessions.
2. **Taken from the run's output.** The login run is a maintenance run like every other (point 4,
   point 5). Its output passes the background service before every other reader; it takes exactly
   one token of the declared form and passes the output on masked from the first character after
   the prefix. None, two different ones or one out of the form store nothing (`AGENT_014`).
3. **Kept like an access key**: in the system keyring under an entry of its own, or the `0600`
   file where there is none, through the same store as `llm.api_key_ref`; beside the isolated
   installations only a record with the reference and the day it was stored. Never in a
   configuration file, a log line, a finding or the audit log.
4. **Handed out like an access key**: a sandbox file from a memfd, moved into the declared
   variable by the adapter's launcher, never into `argv`, the plan's environment or the session's
   configuration directory. Which credential a session gets is one rule of the adapter
   (`AgentAdapter::takes_sign_in`): a gateway or a stored key the person chose wins; only without
   either the token.
5. **Counted and removed.** The status counts the validity from the day of storing and names the
   end 30 days before; `humanitl agents logout <id>` (`Agents.logout`, contract 1.69) removes the
   stored sign-in of any agent, token or credential file.

What this does not bound: the token is valid for a year and in the agent's hands in every session;
a compromised session can copy it and use it outside Humanitl until it expires, and `logout` does
not revoke it at the vendor. `docs/SECURITY.md` section 5.7 and threat K-36 say the same. Everything
about the real `claude setup-token` is taken from the vendor's documentation until the owner
walkthrough (HUM-553, item 7) has measured it.

Rejected: measuring and declaring the format of `.credentials.json` first (the format belongs to
the vendor and changes without notice; a token the vendor documents for this purpose does not);
copying the host's login (the host's home never reaches a sandbox); a session's `/login` going back
(it would need the write-back this adapter cannot declare).

## Affected issues

`HUM-518` (depot core, configuration, policy lock, RPC, CLI status, source
and remove), `HUM-519` (install and update in a maintenance run, pinned
version, signature), `HUM-520` (login, credential write-back guard, security
statement and threat model), `HUM-521` (app section "Agents"), `HUM-522`
(end-to-end run and guide), `HUM-523` (credentials encrypted at rest); the
adapters `HUM-514`, `HUM-515` and `HUM-517` use the depot when it is chosen. GitHub #197 makes the
adapter's descriptor the one place of an agent (amendment); GitHub #199 adds a key and options per
agent (amendment); GitHub #202 adds the vendor's install script as a second install path
(amendment); GitHub #191 adds a sign-in that is a token the background service keeps (amendment).
See `backlog/sprint-7.md`.
