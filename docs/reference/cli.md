# CLI reference

Applies to: Humanitl 0.1

<!-- Generated from `daemon/bin/humanitl/src/cli.rs` by `cargo xtask docs`.
     Do not edit by hand: change the clap definitions and rerun the task. -->

`humanitl` is a thin client of the background service (ADR-018): every subcommand calls an RPC of
`humanitld` or reads a local file, and formats the answer. This page is the `--help` text
of every command, generated from the code. What the commands do in detail, step by
step, is described in [`docs/cli.md`](../cli.md); which RPC each subcommand serves is in
[`parity.md`](parity.md).

## Commands

- [`humanitl run`](#humanitl-run) Start a session here, or show what a profile resolves to
- [`humanitl go`](#humanitl-go) Start an agent in a project folder and land in its terminal
- [`humanitl sandbox`](#humanitl-sandbox) Start, plan and check the sandbox
- [`humanitl sandbox run`](#humanitl-sandbox-run) Start a sandbox with CMD as the agent and exit with its exit code
- [`humanitl sandbox argv`](#humanitl-sandbox-argv) Print the command line of the sandbox without starting it
- [`humanitl sandbox check`](#humanitl-sandbox-check) Start a short-lived sandbox and show the three isolation guarantees
- [`humanitl sandbox backends`](#humanitl-sandbox-backends) List the sandbox backends of this system
- [`humanitl sandbox plan`](#humanitl-sandbox-plan) Show what a start in this project would get, without starting
- [`humanitl sandbox attach`](#humanitl-sandbox-attach) Open the running session again in this terminal
- [`humanitl sandbox exec`](#humanitl-sandbox-exec) Open a further shell in the running sandbox, next to the agent
- [`humanitl sandbox changes`](#humanitl-sandbox-changes) Show what a session with a working copy changed
- [`humanitl sandbox apply`](#humanitl-sandbox-apply) Write the changes of a working copy to the project folder
- [`humanitl sandbox discard`](#humanitl-sandbox-discard) Drop all changes of a session with a working copy. Asks first
- [`humanitl sandbox image`](#humanitl-sandbox-image) The image a container sandbox starts from, when its root is an image
- [`humanitl sandbox image pull`](#humanitl-sandbox-image-pull) Pull an image into the local storage of the container engine
- [`humanitl rules`](#humanitl-rules) List, add, change, reorder, dry-run and reload rules
- [`humanitl rules list`](#humanitl-rules-list) List the rules in the order in which they are evaluated
- [`humanitl rules add`](#humanitl-rules-add) Add a rule; the background service checks it first
- [`humanitl rules update`](#humanitl-rules-update) Change one rule. What is not given stays as it is
- [`humanitl rules remove`](#humanitl-rules-remove) Remove one rule
- [`humanitl rules reorder`](#humanitl-rules-reorder) Move one rule to another place inside its own group
- [`humanitl rules dry-run`](#humanitl-rules-dry-run) Show which of the last recorded requests a rule would have matched
- [`humanitl rules disable`](#humanitl-rules-disable) Switch a bundled rule off. It stays in the list and decides nothing
- [`humanitl rules enable`](#humanitl-rules-enable) Switch a bundled rule back on
- [`humanitl rules reload`](#humanitl-rules-reload) Read rules.yaml again and report what changed
- [`humanitl rules test`](#humanitl-rules-test) Evaluate one URL against the rule set; exit 10 block, 11 ask
- [`humanitl flows`](#humanitl-flows) List and show recorded flows
- [`humanitl flows list`](#humanitl-flows-list) List flows, newest first; --asc turns the order around
- [`humanitl flows show`](#humanitl-flows-show) Show one flow, or one of its bodies
- [`humanitl flows decide`](#humanitl-flows-decide) Decide one waiting flow: allow it or block it
- [`humanitl sessions`](#humanitl-sessions) Show what every session is doing
- [`humanitl sessions summary`](#humanitl-sessions-summary) Show what a session in a sandbox changed in the project
- [`humanitl sessions watch`](#humanitl-sessions-watch) Follow the status line of every session as it changes
- [`humanitl audit`](#humanitl-audit) Verify and export the tamper-evident log
- [`humanitl audit verify`](#humanitl-audit-verify) Check the tamper-evident log
- [`humanitl audit export`](#humanitl-audit-export) Write the records to a file, as JSON lines or as CSV
- [`humanitl config`](#humanitl-config) Show, set and edit the configuration
- [`humanitl config get`](#humanitl-config-get) Print the resolved value of one key, or of every key without one
- [`humanitl config set`](#humanitl-config-set) Write one key into config.toml, after checking it against the schema
- [`humanitl config schema`](#humanitl-config-schema) Print the JSON schema of the configuration, or the list of profiles
- [`humanitl config edit`](#humanitl-config-edit) Open config.toml in $VISUAL or $EDITOR and check it afterwards
- [`humanitl config catalog`](#humanitl-config-catalog) Print the settings catalog of the running background service
- [`humanitl config paths`](#humanitl-config-paths) Print where Humanitl keeps your data
- [`humanitl daemon`](#humanitl-daemon) Install, check and restart the background service
- [`humanitl daemon status`](#humanitl-daemon-status) Ask the background service who it is
- [`humanitl daemon install`](#humanitl-daemon-install) Write the user unit that starts the background service
- [`humanitl daemon logs`](#humanitl-daemon-logs) Show the journal of the background service
- [`humanitl daemon restart`](#humanitl-daemon-restart) Restart the background service
- [`humanitl daemon uninstall`](#humanitl-daemon-uninstall) Stop the background service and remove its unit
- [`humanitl daemon retire-if-idle`](#humanitl-daemon-retire-if-idle) End the background service if no session runs
- [`humanitl doctor`](#humanitl-doctor) Check this machine: one line per precondition, with a fix
- [`humanitl update`](#humanitl-update) Check for a newer Humanitl and install it
- [`humanitl update check`](#humanitl-update-check) Ask GitHub now whether a newer release exists
- [`humanitl update apply`](#humanitl-update-apply) Install the newer release this installation can take
- [`humanitl llm`](#humanitl-llm) Find, test and choose model servers and their keys
- [`humanitl llm discover`](#humanitl-llm-discover) Search the local /24 for OpenAI-compatible servers and Ollama
- [`humanitl llm test`](#humanitl-llm-test) Ask one endpoint what it is
- [`humanitl llm key`](#humanitl-llm-key) The access key of the LLM endpoint, kept in the system keyring
- [`humanitl llm key status`](#humanitl-llm-key-status) Whether a key is stored, and where: system keyring or 0600 file
- [`humanitl llm key set`](#humanitl-llm-key-set) Store the key. It is read from stdin, never from the command line
- [`humanitl llm key remove`](#humanitl-llm-key-remove) Remove the key and its reference from the configuration file
- [`humanitl llm server`](#humanitl-llm-server) Saved model servers: endpoint, models and access key per entry
- [`humanitl llm server ls`](#humanitl-llm-server-ls) List the saved servers; the active one is marked
- [`humanitl llm server add`](#humanitl-llm-server-add) Save a server; its key follows with `humanitl llm key set`
- [`humanitl llm server use`](#humanitl-llm-server-use) Make a server the active one, from the next session on
- [`humanitl llm server rename`](#humanitl-llm-server-rename) Rename a server. Its key stays where it is
- [`humanitl llm server rm`](#humanitl-llm-server-rm) Remove a server and, unless --keep-key, its key from the keyring
- [`humanitl llm server edit`](#humanitl-llm-server-edit) Change the address or models of a saved server
- [`humanitl llm server assign`](#humanitl-llm-server-assign) Let a profile or a project use a saved server
- [`humanitl llm server unassign`](#humanitl-llm-server-unassign) Remove the server a profile or a project uses
- [`humanitl llm server confirm`](#humanitl-llm-server-confirm) Confirm the saved server the project in a folder chooses
- [`humanitl intercept`](#humanitl-intercept) Pause holding requests, resume it, or show whether it is paused
- [`humanitl intercept status`](#humanitl-intercept-status) Show whether holding is on or paused, and since when
- [`humanitl intercept pause`](#humanitl-intercept-pause) Pause holding until you resume it
- [`humanitl intercept resume`](#humanitl-intercept-resume) Resume holding: every request no rule decides waits again
- [`humanitl egress`](#humanitl-egress) Show and check the decision proxy behind Humanitl
- [`humanitl egress status`](#humanitl-egress-status) Show the decision proxy as config.toml names it
- [`humanitl egress check`](#humanitl-egress-check) Open a tunnel through `egress.proxy` to a fixed target
- [`humanitl egress auth`](#humanitl-egress-auth) Store or remove the credentials of the decision proxy
- [`humanitl egress auth set`](#humanitl-egress-auth-set) Store the proxy credentials in the system keyring
- [`humanitl egress auth remove`](#humanitl-egress-auth-remove) Remove the credentials and `egress.proxy_auth_ref`
- [`humanitl agents`](#humanitl-agents) Show and manage agents installed in isolation
- [`humanitl agents status`](#humanitl-agents-status) Show every agent, or one
- [`humanitl agents key`](#humanitl-agents-key) An agent's own access key: status, set from stdin, remove
- [`humanitl agents key status`](#humanitl-agents-key-status) Whether the agent has its own key, and where it lies
- [`humanitl agents key set`](#humanitl-agents-key-set) Store the agent's own key
- [`humanitl agents key remove`](#humanitl-agents-key-remove) Remove the agent's own key and its reference
- [`humanitl agents source`](#humanitl-agents-source) Set where an agent comes from
- [`humanitl agents remove`](#humanitl-agents-remove) Remove the isolated installation of an agent with its program
- [`humanitl agents install`](#humanitl-agents-install) Install an agent in isolation, in a maintenance sandbox
- [`humanitl agents update`](#humanitl-agents-update) Update an agent installed in isolation, in a maintenance sandbox
- [`humanitl agents login`](#humanitl-agents-login) Log an agent installed in isolation in
- [`humanitl agents callback`](#humanitl-agents-callback) Pass the login callback URL from the browser to the agent
- [`humanitl agents logout`](#humanitl-agents-logout) Remove an agent's stored sign-in
- [`humanitl agents cancel`](#humanitl-agents-cancel) Cancel the running install, update
- [`humanitl agents config`](#humanitl-agents-config) Change an agent's configuration
- [`humanitl projects`](#humanitl-projects) List, show and clean up known projects
- [`humanitl projects ls`](#humanitl-projects-ls) List the known projects, the latest start first
- [`humanitl projects show`](#humanitl-projects-show) Show one project by its folder
- [`humanitl projects clean`](#humanitl-projects-clean) Delete recorded data of projects, after a plan
- [`humanitl projects forget`](#humanitl-projects-forget) Forget a project: its stored project settings and its register entry
- [`humanitl projects proposal`](#humanitl-projects-proposal) Show the start proposal for a folder
- [`humanitl app`](#humanitl-app) Open the start window of the desktop app, with a folder preselected
- [`humanitl settings`](#humanitl-settings) Show and change every setting in a full-screen view
- [`humanitl setup`](#humanitl-setup) Set up Humanitl: isolation level, agents, install and sign-in

## Configuration flags

Every leaf key of the configuration schema is also a flag of every command: `hold.timeout_secs`
becomes `--hold-timeout-secs`, and the environment variable `HUMANITL_HOLD__TIMEOUT_SECS`.
A flag wins over the environment, which wins over profiles and `config.toml`. `--help` does
not list these flags; the manual page `humanitl(1)` lists each of them with its description
in the section CONFIGURATION OVERRIDES (`man humanitl`, or `humanitl --man` without a man
database), and `humanitl config schema` prints the schema.

## humanitl

```text
Human-in-the-loop network moderation for AI agents

Usage: humanitl [OPTIONS] <COMMAND>

Start:
  go         Start an agent in a project folder and land in its terminal
  <agent>    Same as humanitl go <agent>, such as humanitl claude
  run        Start a session here, or show what a profile resolves to
  app        Open the start window of the desktop app, with a folder preselected
  sandbox    Start, plan and check the sandbox
Decide:
  intercept  Pause holding requests, resume it, or show whether it is paused
  rules      List, add, change, reorder, dry-run and reload rules
  egress     Show and check the decision proxy behind Humanitl
Inspect:
  sessions   Show what every session is doing
  flows      List and show recorded flows
  audit      Verify and export the tamper-evident log
  projects   List, show and clean up known projects
  doctor     Check this machine: one line per precondition, with a fix
Set up and maintain:
  setup      Set up Humanitl: isolation level, agents, install and sign-in
  settings   Show and change every setting in a full-screen view
  config     Show, set and edit the configuration
  llm        Find, test and choose model servers and their keys
  agents     Show and manage agents installed in isolation
  daemon     Install, check and restart the background service
  update     Check for a newer Humanitl and install it

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help

  -V, --version
          Print version

More: man humanitl (without a man database: humanitl --man),
      humanitl help <command>, humanitl config schema
```

## humanitl run

```text
Start a session here, or show what a profile resolves to.

The session starts in the current directory.

Usage: humanitl run [OPTIONS] [-- <CMD>...]

Arguments:
  [CMD]...
          The command to run in the sandbox, after `--`; without it the agent from the configuration

Options:
      --disposable
          Keep the project folder untouched: the agent writes into a working copy (in RAM on Linux, an APFS clone on macOS), and after the session `humanitl sandbox changes` shows what the agent changed, `apply` writes it and `discard` drops it. The same as sandbox.mode = "disposable" for this session: where the system cannot do it, the start refuses instead of writing to the folder. Without this flag and without --direct the session follows sandbox.mode, by default "auto": a working copy where the system allows it, otherwise direct with a notice

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

      --direct
          Let the agent write to the project folder directly, without a working copy. The same as sandbox.mode = "direct" for this session

  -v, --verbose...
          Explain what is happening; repeat for more

      --yes
          Confirm cloud inference without asking.

          Do not ask before the first start of an agent whose model provider lies outside this machine (cloud inference); the notice still goes to stderr, and this counts as confirmed for that agent and provider. Without a terminal or with --json nobody is asked either: the notice is one line on stderr and the next start shows it again.

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl go

```text
Start an agent in a project folder and land in its terminal.

When the agent ends, you choose which changes to keep. `humanitl go claude` starts Claude Code in the current folder; `humanitl claude` is the same command, with every switch of go, for every agent id that is not also the name of a command. At a terminal, an agent that is not installed or not signed in yet is offered first, with one question ([Y/n]): yes installs it in isolation, runs its sign-in and, on a computer that is not set up yet, finishes the setup with today's isolation level; then the agent starts. When the agent misses nothing, there is no question, and a computer that is not set up yet stays so until `humanitl setup` finishes it. Without a terminal or with --json nothing is offered or installed. A known project starts with the settings of this project. The first start in a new project shows one screen with the defaults of the start proposal: Enter starts with them, `a` customizes, Esc or q cancels (nothing is saved or started, exit 130); the choice is kept for the project, and the next start shows no screen. With --yes, --json or without a terminal there is no screen: one line on stderr names the defaults, they are saved, and the agent starts. The agent word and the switches hold for this start only and never change the stored settings of the project. This terminal is handed to the agent as soon as the session runs. While the session starts, a rotating fist is shown for at least one second (off with `terminal.splash = false`, without colour with `NO_COLOR`, never with --json or without a terminal). When the agent ends and changes wait in the working copy, the command lists them and asks whether to apply, discard or keep them for later.

Usage: humanitl go [OPTIONS] [AGENT] [-- <CMD>...]

Arguments:
  [AGENT]
          The agent to start, by the id of its adapter as `humanitl agents status` lists them (opencode, pi, claude, codex, agy); its program comes from this computer or is installed in isolation, as `agents.source` says. Without it, the agent chosen for this project, for a new project the default. Always the agent: a folder of the same name is chosen with --dir

  [CMD]...
          The command to run in the sandbox, after `--`. With an AGENT these are arguments for the agent (`humanitl go claude -- --resume`); without one, the command replaces the agent

Options:
      --dir <PATH>
          The project folder; relative to the current directory. Without it, the current directory. Not together with --work

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

      --disposable
          Keep the project folder untouched for this start: the agent writes into a working copy, and afterwards you choose what to keep

      --rw
          Let the agent write to the project folder directly.

          Let the agent write to the project folder directly for this start.

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --ro
          Let the agent only read the project folder.

          Let the agent only read the project folder for this start.

      --kernel
          Start at the isolation level "Own kernel" (a guest kernel of its own) for this start: raises `sandbox.min_isolation` to "kernel" like --sandbox-min-isolation kernel. Where that level is not available the start is refused with its finding; it never falls back to a weaker level

      --profile <NAME>
          Use this profile (or that sandbox profile)

      --yes
          Start a new project without the first-start screen: one line on stderr names the defaults of the start proposal, they are saved as the settings of this project, and the agent starts. Do not ask before the first start of an agent whose model provider lies outside this machine (cloud inference) either; the notice still goes to stderr, and this counts as confirmed for that agent and provider. Without a terminal or with --json nobody is asked: the notice is one line on stderr and the next start shows it again

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sandbox

```text
Start, plan and check the sandbox

Usage: humanitl sandbox [OPTIONS] <COMMAND>

Commands:
  run       Start a sandbox with CMD as the agent and exit with its exit code
  argv      Print the command line of the sandbox without starting it
  check     Start a short-lived sandbox and show the three isolation guarantees
  backends  List the sandbox backends of this system
  plan      Show what a start in this project would get, without starting
  attach    Open the running session again in this terminal
  exec      Open a further shell in the running sandbox, next to the agent
  changes   Show what a session with a working copy changed
  apply     Write the changes of a working copy to the project folder
  discard   Drop all changes of a session with a working copy. Asks first
  image     The image a container sandbox starts from, when its root is an image
  help      Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl sandbox run

```text
Start a sandbox with CMD as the agent and exit with its exit code

Usage: humanitl sandbox run [OPTIONS] -- <CMD>...

Arguments:
  <CMD>...
          The command to run in the sandbox, after `--`

Options:
      --json
          Machine-readable output, one JSON value

      --tests-dir <DIR>
          Host directory for the escape tests.

          Host directory mounted at /tests/escape of the `test` profile.

      --config <PATH>
          Read this config file instead of the usual one

      --disposable
          Run with a working copy of the project folder (in RAM on Linux, an APFS clone on macOS); at the end the changes are listed and discarded (this command keeps no working copy; `humanitl run --disposable` keeps them for apply). Without this flag the session is direct unless `sandbox.mode` is `disposable`: the default "auto" means direct here, because nothing could apply the changes afterwards

      --direct
          Run direct even if `sandbox.mode` is `disposable`

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --yes
          Confirm cloud inference without asking.

          Do not ask before the first start of an agent whose model provider lies outside this machine (cloud inference); the notice still goes to stderr, and this counts as confirmed for that agent and provider. Without a terminal or with --json the notice is one line on stderr and nobody is asked.

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sandbox argv

```text
Print the command line of the sandbox without starting it.

Print the bwrap command line for the current profile without starting it.

Environment values the sandbox screen withholds (anything written by hand in sandbox.env or a profile of your own, and any name not on the list of visible variables) are printed as `<withheld>`.

Usage: humanitl sandbox argv [OPTIONS] [-- <CMD>...]

Arguments:
  [CMD]...
          The command the line ends with; without it the agent from the configuration, otherwise `/bin/sh`

Options:
      --json
          Machine-readable output, one JSON value

      --show-values
          Print withheld environment values in clear text. The line may then carry credentials; do not paste it into a ticket

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sandbox check

```text
Start a short-lived sandbox and show the three isolation guarantees

Usage: humanitl sandbox check [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl sandbox backends

```text
List the sandbox backends of this system: the isolation level each offers, whether a start with it would pass, which one sandbox.backend chooses, and what is missing.

Asks the background service (`SandboxBackends`) and starts nothing; `humanitl doctor` makes the probe start. A backend that is not available is never replaced by another one: choose it with `--backend NAME` on `humanitl run` or `humanitl sandbox run`, and the start fails with the reason shown here.

Usage: humanitl sandbox backends [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sandbox plan

```text
Show what a start in this project would get, without starting: profile, project folder, mode, and the saved model server with the place its choice comes from (this session, the project, a profile or llm.active).

Takes the flags of `humanitl run`: `--profile NAME` is the profile of the session here (not the profile of the sandbox backend; that is `--sandbox-profile`), and `--llm NAME` shows the server a `humanitl run --llm NAME` would get. Asks the background service (Sandbox Plan); while a session runs, it shows that session's server.

Usage: humanitl sandbox plan [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sandbox attach

```text
Open the running session again in this terminal.

One client writes, any number watch. Ctrl+C goes to the session's terminal as byte 0x03, which interrupts its foreground program, as in any terminal; this terminal itself never reaches the sandbox. Ctrl+B d keeps the session running in the background, and humanitl sandbox attach opens it again.

The prefix key (terminal.prefix, default Ctrl+B as in tmux, --prefix for one call) is followed by a fixed table. The same table works in humanitl run -- CMD at a terminal and in humanitl go:

  Ctrl+B d  keep the session running in the background
  Ctrl+B ,  settings over the agent; Esc returns to it
  Ctrl+B i  Decisions: decide requests that wait for a decision; Esc returns
  Ctrl+B ?  this help
  Ctrl+B Ctrl+B or Ctrl+B b  send Ctrl+B once to the agent
            (a tmux in the sandbox, readline's one character back)
  Ctrl+B and any other key  both go to the agent
  Ctrl+,    settings directly while the agent uses the kitty keyboard
            protocol (terminal.direct_keys)
  Ctrl+L    in the agent redraws it if a view left a remnant on the
            screen (most agents redraw by themselves after a view)

Usage: humanitl sandbox attach [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --read-only
          Watch without sending anything. Ctrl+B d leaves the view here too, and so does Ctrl+C

      --config <PATH>
          Read this config file instead of the usual one

      --prefix <SPEC>
          The prefix key: ctrl-a to ctrl-z (not ctrl-h, ctrl-i, ctrl-j, ctrl-m: Backspace, Tab and Enter send them), ctrl-\, ctrl-], ctrl-^, ctrl-_, or none for no prefix key, so that every byte goes to the agent. Default from `terminal.prefix`, which is ctrl-b. The old name `--detach-keys` still works

          [alias: --detach-keys]

      --shell <ID>
          Open a shell from `humanitl sandbox exec` again.

          Open a further shell from `humanitl sandbox exec` again instead of the agent's terminal.

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sandbox exec

```text
Open a further shell in the running sandbox, next to the agent.

Like docker exec: the shell gets a terminal of its own, the agent keeps running and keeps its terminal. The shell carries the same limits as the agent (filter, mounts, network through the proxy, rules) and sees the same project folder. It ends when its process exits or when the sandbox stops; at most four live at a time. Ctrl+B d keeps it running in the background, `humanitl sandbox attach --shell ID` opens it again. Without a terminal on stdin the command only watches the output.

Usage: humanitl sandbox exec [OPTIONS] [-- <CMD>...]

Arguments:
  [CMD]...
          The command to run, after `--`; without it an interactive bash, or sh when the sandbox has no bash

Options:
      --json
          Machine-readable output, one JSON value

      --prefix <SPEC>
          The prefix key, as for `humanitl sandbox attach`; the old name `--detach-keys` still works

          [alias: --detach-keys]

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sandbox changes

```text
Show what a session with a working copy changed: files changed, created and deleted, with a diff for text files and size and hash for others.

Each row starts with the id that `humanitl sandbox apply` takes. A conflict means the file changed in the project since the start; a change marked "never applied" (a symbolic link out of the project, a device, FIFO or socket) is not written to the host.

Usage: humanitl sandbox changes [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --stat
          Only the list, without the diffs

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sandbox apply

```text
Write the changes of a working copy to the project folder.

Write the changes of a session with a working copy to the project folder and discard the rest.

Without IDs all changes; with IDs only those. Asks before it writes. Nothing is written when one of the chosen changes cannot be applied as it is; the changes keep waiting then.

Usage: humanitl sandbox apply [OPTIONS] [ID]...

Arguments:
  [ID]...
          The ids from `humanitl sandbox changes`

Options:
      --json
          Machine-readable output, one JSON value

      --overwrite
          Also overwrite files changed in the project meanwhile.

          Also write files that changed in the project since the start.

      --config <PATH>
          Read this config file instead of the usual one

      --yes
          Do not ask; for scripts

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sandbox discard

```text
Drop all changes of a session with a working copy. Asks first

Usage: humanitl sandbox discard [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --yes
          Do not ask; for scripts

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl sandbox image

```text
The image a container sandbox starts from, when its root is an image

Usage: humanitl sandbox image [OPTIONS] <COMMAND>

Commands:
  pull  Pull an image into the local storage of the container engine
  help  Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl sandbox image pull

```text
Pull an image into the local storage of the container engine, pinned by its digest.

Pulling uses the network directly: the container engine downloads the image from the registry its name names, not through the Humanitl proxy, without its rules and without the proxy variables of this shell. No start ever pulls; a start whose image is missing or holds another digest stops with `SANDBOX_043` and names this command. Says so and asks first.

The pull goes to the backend a start would take: `--backend NAME` or `HUMANITL_SANDBOX__BACKEND` as with `humanitl run`, otherwise sandbox.backend of the background service.

Usage: humanitl sandbox image pull [OPTIONS] [REFERENCE]

Arguments:
  [REFERENCE]
          NAME@sha256:<64 hex digits>, with the registry in the name (docker.io/library/debian@sha256:...). Without it the image from the configuration

Options:
      --json
          Machine-readable output, one JSON value

      --yes
          Do not ask; for scripts. The note on the network still goes to stderr

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl rules

```text
List, add, change, reorder, dry-run and reload rules

Usage: humanitl rules [OPTIONS] <COMMAND>

Commands:
  list     List the rules in the order in which they are evaluated
  add      Add a rule; the background service checks it first
  update   Change one rule. What is not given stays as it is
  remove   Remove one rule
  reorder  Move one rule to another place inside its own group
  dry-run  Show which of the last recorded requests a rule would have matched
  disable  Switch a bundled rule off. It stays in the list and decides nothing
  enable   Switch a bundled rule back on
  reload   Read rules.yaml again and report what changed
  test     Evaluate one URL against the rule set; exit 10 block, 11 ask
  help     Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl rules list

```text
List the rules in the order in which they are evaluated

Usage: humanitl rules list [OPTIONS]

Options:
      --all
          Show bundled and expired rules as well

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl rules add

```text
Add a rule; the background service checks it first.

Add a rule. The background service checks it and answers with the whole set.

Usage: humanitl rules add [OPTIONS]

Options:
      --action <ACTION>
          What happens to a matching request

          Possible values: allow, block, ask, redact.

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

      --host <PATTERN>
          Host pattern: a label glob, `ip:ADDRESS` or `cidr:ADDRESS/LEN`

      --method <M>
          One HTTP method; repeat the flag for more. Without it, every method matches

          Possible values: GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS, CONNECT, TRACE.

  -v, --verbose...
          Explain what is happening; repeat for more

      --path <P>
          Path glob, or a regular expression after `~`.

          Path glob, or a regular expression when it starts with `~`.

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

      --scheme <S>
          Only requests with this scheme

          Possible values: http, https, ws, wss.

      --port <N>
          Only requests to this port

      --upgrade <UPGRADE>
          Only requests that carry this upgrade

          Possible values: none, websocket.

      --expires <WHEN>
          never, session, or a point in time in RFC 3339

      --note <TEXT>
          Why the rule exists. It ends up in rules.yaml and in the window

      --position <N>
          Place inside the group of the rule, 1-based; without it at the end

      --allow-private[=<BOOL>]
          Allow private destinations.

          Allow private destinations (RFC 1918, loopback, link-local, CGNAT).

          Possible values: true, false.

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl rules update

```text
Change one rule. What is not given stays as it is

Usage: humanitl rules update [OPTIONS] <ID>

Arguments:
  <ID>
          The id of the rule

Options:
      --action <ACTION>
          What happens to a matching request

          Possible values: allow, block, ask, redact.

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

      --host <PATTERN>
          Host pattern: a label glob, `ip:ADDRESS` or `cidr:ADDRESS/LEN`

      --method <M>
          One HTTP method; repeat the flag for more. Without it, every method matches

          Possible values: GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS, CONNECT, TRACE.

  -v, --verbose...
          Explain what is happening; repeat for more

      --path <P>
          Path glob, or a regular expression after `~`.

          Path glob, or a regular expression when it starts with `~`.

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

      --scheme <S>
          Only requests with this scheme

          Possible values: http, https, ws, wss.

      --port <N>
          Only requests to this port

      --upgrade <UPGRADE>
          Only requests that carry this upgrade

          Possible values: none, websocket.

      --expires <WHEN>
          never, session, or a point in time in RFC 3339

      --note <TEXT>
          Why the rule exists. It ends up in rules.yaml and in the window

      --position <N>
          Place inside the group of the rule, 1-based; without it at the end

      --allow-private[=<BOOL>]
          Allow private destinations.

          Allow private destinations (RFC 1918, loopback, link-local, CGNAT).

          Possible values: true, false.

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl rules remove

```text
Remove one rule

Usage: humanitl rules remove [OPTIONS] <ID>

Arguments:
  <ID>
          The id of the rule

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl rules reorder

```text
Move one rule to another place inside its own group

Usage: humanitl rules reorder [OPTIONS] <ID> <POSITION>

Arguments:
  <ID>
          The id of the rule

  <POSITION>
          The new place, 1-based, inside the group of the rule

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl rules dry-run

```text
Show which of the last recorded requests a rule would have matched

Usage: humanitl rules dry-run [OPTIONS]

Options:
      --action <ACTION>
          What happens to a matching request

          Possible values: allow, block, ask, redact.

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

      --host <PATTERN>
          Host pattern: a label glob, `ip:ADDRESS` or `cidr:ADDRESS/LEN`

      --method <M>
          One HTTP method; repeat the flag for more. Without it, every method matches

          Possible values: GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS, CONNECT, TRACE.

  -v, --verbose...
          Explain what is happening; repeat for more

      --path <P>
          Path glob, or a regular expression after `~`.

          Path glob, or a regular expression when it starts with `~`.

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

      --scheme <S>
          Only requests with this scheme

          Possible values: http, https, ws, wss.

      --port <N>
          Only requests to this port

      --upgrade <UPGRADE>
          Only requests that carry this upgrade

          Possible values: none, websocket.

      --expires <WHEN>
          never, session, or a point in time in RFC 3339

      --note <TEXT>
          Why the rule exists. It ends up in rules.yaml and in the window

      --position <N>
          Place inside the group of the rule, 1-based; without it at the end

      --allow-private[=<BOOL>]
          Allow private destinations.

          Allow private destinations (RFC 1918, loopback, link-local, CGNAT).

          Possible values: true, false.

      --scan <N>
          How many recent requests to check.

          How many of the most recently recorded requests to check; 0 means the background service's default.

          [default: 0]

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl rules disable

```text
Switch a bundled rule off. It stays in the list and decides nothing

Usage: humanitl rules disable [OPTIONS] <ID>

Arguments:
  <ID>
          The id of the bundled rule

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl rules enable

```text
Switch a bundled rule back on

Usage: humanitl rules enable [OPTIONS] <ID>

Arguments:
  <ID>
          The id of the bundled rule

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl rules reload

```text
Read rules.yaml again and report what changed

Usage: humanitl rules reload [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl rules test

```text
Evaluate one URL against the rule set; exit 10 block, 11 ask

Usage: humanitl rules test [OPTIONS] <URL>

Arguments:
  <URL>
          The full URL.

          The full URL, for example `https://api.github.com/repos/x`.

Options:
      --json
          Machine-readable output, one JSON value

      --method <M>
          The method of the imagined request

          Possible values: GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS, CONNECT, TRACE.

      --config <PATH>
          Read this config file instead of the usual one

      --upgrade <UPGRADE>
          Whether the imagined request carries an upgrade

          Possible values: websocket.

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl flows

```text
List and show recorded flows.

The flows of this and earlier sessions.

Usage: humanitl flows [OPTIONS] <COMMAND>

Commands:
  list    List flows, newest first; --asc turns the order around
  show    Show one flow, or one of its bodies
  decide  Decide one waiting flow: allow it or block it
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl flows list

```text
List flows, newest first; --asc turns the order around.

SIZE is request plus response in bytes, MS the duration in milliseconds, PATH shortened in the middle to 40 characters. What the background service does not know stays a dash.

ID is the end of the flow id, as many characters as it takes to tell the rows of this page apart and at least eight; `flows show` takes it as it stands. DECISION reads `aborted` where the client gave up its TLS connection to the proxy before there was anything to decide (nobody blocked it; `flows show` names the cause), `passthrough` for the requests to the model endpoint, which only --passthrough lists, and `forward` for a request the decision proxy decided (`hold.ask_mode = "upstream"`); STATUS is its answer.

Usage: humanitl flows list [OPTIONS] [FILTER]...

Arguments:
  [FILTER]...
          The filter, for example `host:github.com state:blocked`. Several words are joined with one space and passed to the background service unchanged

Options:
      --json
          Machine-readable output, one JSON value

      --limit <N>
          At most this many rows; 0 means the background service's default

          [default: 0]

      --config <PATH>
          Read this config file instead of the usual one

      --sort <KEY>
          The column to sort by

          Possible values: ts, host, duration, size.

          [default: ts]

      --asc
          Ascending instead of descending: the oldest row first

  -v, --verbose...
          Explain what is happening; repeat for more

      --passthrough
          Include the requests to the model (passthrough).

          Include the requests the passthrough let through to the model endpoint; DECISION reads `passthrough` for them.

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl flows show

```text
Show one flow, or one of its bodies

Usage: humanitl flows show [OPTIONS] <ID>

Arguments:
  <ID>
          The id of the flow: the whole id, or its end as `flows list` prints it (at least eight characters), looked up among the last 1000 flows

Options:
      --body <WHICH>
          Print one of the two bodies instead of the fields

          Possible values: request, response.

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

      --raw
          Write the body byte for byte instead of as text

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl flows decide

```text
Decide one waiting flow: allow it or block it.

The human decision the window sends, from the terminal. It came before `--ask terminal` (HUM-021) and stays, because a script or a remote session has no window.

Usage: humanitl flows decide [OPTIONS] <ID> <VERDICT>

Arguments:
  <ID>
          The id of the flow

  <VERDICT>
          What happens to it

          Possible values: allow, block.

Options:
      --json
          Machine-readable output, one JSON value

      --note <TEXT>
          A reason for the agent; it stands in the block body under `note:`

      --config <PATH>
          Read this config file instead of the usual one

      --remember <PATTERN>
          Host pattern of the rule to remember. Without it nothing is remembered

      --remember-method <M>
          One HTTP method for the rule; repeat the flag for more

          Possible values: GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS, CONNECT, TRACE.

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --remember-path <P>
          Path glob of the rule, or a regular expression when it starts with `~`

      --profile <NAME>
          Use this profile (or that sandbox profile)

      --remember-expires <WHEN>
          never, session, or a point in time in RFC 3339. Without it: session

      --remember-note <TEXT>
          Why the rule exists. It ends up in rules.yaml and in the window

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sessions

```text
Show what every session is doing.

Without a subcommand: one block per session with every field of its status (requests that wait for a decision, the last block, isolation level, folder mode, network mode, model server, agent, changes and passed deadlines), the line of the background service, and below it the mode line: who decides a request without a rule, with `hold.ask_mode = "upstream"` the decision proxy as `HOST:PORT` and who resolves names. Without a running session, the state and mode line of the one a start here would get. `watch` follows the status; `summary` shows what the agent left in the project during a session.

Usage: humanitl sessions [OPTIONS] [COMMAND]

Commands:
  summary  Show what a session in a sandbox changed in the project
  watch    Follow the status line of every session as it changes
  help     Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sessions summary

```text
Show what a session in a sandbox changed in the project.

Changed files, possible secrets and symlinks that leave the project. ID is the sandbox id from the log line of the session or from `humanitl sandbox` in the window; it is the only value this command needs.

Every path comes from the agent and is shown, never reopened: two different names can look the same, so each row carries the first 16 hex characters of the sha256 of the real name.

Usage: humanitl sessions summary [OPTIONS] <ID>

Arguments:
  <ID>
          The id of the sandbox run

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl sessions watch

```text
Follow the status line of every session as it changes.

At a terminal, one line per session at the terminal's width, rewritten in place on every change and once a second for the time left until the nearest decision deadline. Fields that do not fit switch to a short form first, then leave in a fixed order; the requests that wait for a decision and a problem of the background service always stay. `ui.status_fields` removes fields. With more than one session and no SESSION, each line starts with the name of the project folder. Colour only repeats what a word says; `NO_COLOR` or `TERM=dumb` turn it off.

--plain (also `terminal.status_line = "plain"`, or when the output is no terminal): one line per change in long form, without colour and without moving the cursor, for screen readers and logs. --json: one JSON object per line, with the key `snapshot`, `daemon` or `ended_session_id`. Ends when the background service closes the stream; `DAEMON_001` when it goes away.

Usage: humanitl sessions watch [OPTIONS] [SESSION]

Arguments:
  [SESSION]
          Only this session; without it every session of the background service

Options:
      --json
          Machine-readable output, one JSON value

      --plain
          One line per change, no colour, no cursor movement, no countdown

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl audit

```text
Verify and export the tamper-evident log

Usage: humanitl audit [OPTIONS] <COMMAND>

Commands:
  verify  Check the tamper-evident log
  export  Write the records to a file, as JSON lines or as CSV
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl audit verify

```text
Check the tamper-evident log: every record, its predecessor and the anchors

Usage: humanitl audit verify [OPTIONS]

Options:
      --file <PATH>
          Verify this file without the background service.

          Verify this file instead of asking the background service; without key and anchors, so the answer is weaker and says so.

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl audit export

```text
Write the records to a file, as JSON lines or as CSV

Usage: humanitl audit export [OPTIONS] --format <FORMAT> --out <FILE>

Options:
      --format <FORMAT>
          `jsonl` or `csv`.

          `jsonl` keeps every record as it stands, `csv` is one row per record.

          [possible values: jsonl, csv]

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

      --out <FILE>
          Where the export is written. An existing file is not overwritten

      --since <TS>
          Only records at or after this point in time (RFC 3339)

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --until <TS>
          Only records before this point in time (RFC 3339)

      --file <PATH>
          Export this file without the background service.

          Export this file instead of asking the background service.

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl config

```text
Show, set and edit the configuration.

The resolved configuration and its schema.

Usage: humanitl config [OPTIONS] <COMMAND>

Commands:
  get      Print the resolved value of one key, or of every key without one
  set      Write one key into config.toml, after checking it against the schema
  schema   Print the JSON schema of the configuration, or the list of profiles
  edit     Open config.toml in $VISUAL or $EDITOR and check it afterwards
  catalog  Print the settings catalog of the running background service
  paths    Print where Humanitl keeps your data
  help     Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl config get

```text
Print the resolved value of one key, or of every key without one

Usage: humanitl config get [OPTIONS] [KEY]

Arguments:
  [KEY]
          The path of the key, separated by dots; without it every leaf value

Options:
      --json
          Machine-readable output, one JSON value

      --origin
          Add the layer that set each value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl config set

```text
Write one key into config.toml, after checking it against the schema

Usage: humanitl config set [OPTIONS] <KEY> <VALUE>

Arguments:
  <KEY>
          The path of the key, separated by dots

  <VALUE>
          The value, read by the type of the key: `5m` for a duration, `32MiB` for a size, `true`/`false`, JSON for a list, `null` or `-` to remove the key. A value that starts with `-` is a value, not a flag

Options:
      --json
          Machine-readable output, one JSON value

      --project
          Write into the profile of this project (level This project) instead of your own `config.toml` for all projects (level Mine)

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl config schema

```text
Print the JSON schema of the configuration, or the list of profiles

Usage: humanitl config schema [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --profiles
          List the profiles --profile can choose.

          List the profiles --profile can choose instead of the schema.

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl config edit

```text
Open config.toml in $VISUAL or $EDITOR and check it afterwards

Usage: humanitl config edit [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl config catalog

```text
Print the settings catalog of the running background service: categories, titles, controls, origin and lock of every setting, the source the app and the settings TUI draw from

Usage: humanitl config catalog [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --project <PATH>
          Resolve as a start in this project folder would, with the settings of this project

      --config <PATH>
          Read this config file instead of the usual one

      --language <LANG>
          The language of the texts, `en` or `de`; without it `ui.language`

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl config paths

```text
Print where Humanitl keeps your data: configuration, recordings, the project register, the agents installed in isolation and the tamper-evident log.

One line per directory, NAME and PATH: `config` and `data`, on macOS also `support` (Application Support) and `logs`. --json gives the same as a list. A project folder is never among them. This is the list `uninstall.sh --purge` deletes from; the command itself opens and creates no file.

Usage: humanitl config paths [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl daemon

```text
Install, check and restart the background service

Usage: humanitl daemon [OPTIONS] <COMMAND>

Commands:
  status          Ask the background service who it is
  install         Write the user unit that starts the background service
  logs            Show the journal of the background service
  restart         Restart the background service
  uninstall       Stop the background service and remove its unit
  retire-if-idle  End the background service if no session runs
  help            Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl daemon status

```text
Ask the background service who it is

Usage: humanitl daemon status [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl daemon install

```text
Write the user unit that starts the background service.

Write the systemd user unit that starts the background service at login.

Usage: humanitl daemon install [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --print
          Show the unit and the commands, write nothing and start nothing

      --config <PATH>
          Read this config file instead of the usual one

      --no-start
          Write the unit, but do not tell systemd about it.

          Without this, the command runs `systemctl --user daemon-reload` and `systemctl --user enable --now humanitld.service` after writing. Never with sudo: the background service is a user service.

      --bin-dir <DIR>
          Take the programs from this directory.

          Take humanitld and humanitl-shim from this directory instead of from the directory of the running humanitl.

          From an `AppImage` (`$APPIMAGE` set), DIR/.. must also hold share/humanitl/catalog/domains.yaml and profiles/sandbox/default.toml, as in the image; they are copied with the binaries.

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --refresh
          Only from an `AppImage`: refresh an installed copy.

          Only from an `AppImage`, and only when `humanitl daemon install` ran before: if the installed copy is another version, copy this one and restart the service. Otherwise do nothing.

          The `AppImage` runs this at every start (`AppRun`, HUM-077); the first install stays a click in the setup or `--cli daemon install`.

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl daemon logs

```text
Show the journal of the background service: journalctl --user -u humanitld

Usage: humanitl daemon logs [OPTIONS]

Options:
  -f, --follow
          Keep the journal open and show new lines as they arrive

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -n, --lines <N>
          How many lines to show; the default of journalctl without it

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl daemon restart

```text
Restart the background service: launchctl kickstart on macOS, systemctl --user restart on Linux

Usage: humanitl daemon restart [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl daemon uninstall

```text
Stop the background service and remove its unit.

Stop and disable the service and remove the unit `humanitl daemon install` wrote.

Usage: humanitl daemon uninstall [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --purge-binaries
          Also remove the programs an `AppImage` copied.

          Also remove the copies an `AppImage` placed under `~/.local/lib/humanitl`.

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl daemon retire-if-idle

```text
End the background service if no session runs.

Ask the background service to end now if no agent session holds it (after an upgrade).

Usage: humanitl daemon retire-if-idle [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl doctor

```text
Check this machine: one line per precondition, with a fix

Usage: humanitl doctor [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --probe-llm
          Contact llm.endpoint as part of the report; without this, doctor opens no connection at all.

          The endpoint is named on stderr before it is contacted. The probe runs in the background service (ProbeLlm): GET requests for the model list of the endpoint (and /api/tags first on a plain Ollama server without a path prefix), no credentials, no redirects.

      --config <PATH>
          Read this config file instead of the usual one

      --probe
          Also start an empty sandbox under each backend.

          Start an empty sandbox with the shim and `true` under every admitted, available sandbox backend and check its five CHECK lines; without this, doctor starts nothing.

          A passed probe is remembered until the version of the backend's program or of Humanitl changes. A backend that is not admitted yet is never started; its probe line says `SANDBOX_048`.

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl update

```text
Check for a newer Humanitl and install it

Usage: humanitl update [OPTIONS] <COMMAND>

Commands:
  check  Ask GitHub now whether a newer release exists
  apply  Install the newer release this installation can take
  help   Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl update check

```text
Ask GitHub now whether a newer release exists.

The background service fetches the release's update manifest and checks its Ed25519 signature against the key built into Humanitl before it believes the version. It asks even when update.check is off.

Usage: humanitl update check [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl update apply

```text
Install the newer release this installation can take.

macOS app, unpacked archive or `AppImage`: the background service downloads the file the signed manifest names, checks size and SHA-256, unpacks, checks and swaps it, keeping the previous version until the swap succeeded. A package from the apt or dnf repository: runs `pkexec apt-get install --only-upgrade -y humanitl` or `pkexec dnf upgrade -y humanitl`. Anything else (AUR, a package without repository) prints the command to run.

Usage: humanitl update apply [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm

```text
Find, test and choose model servers and their keys.

Find LLM servers in the local network, test one, store its access key and keep a list of saved servers.

Usage: humanitl llm [OPTIONS] <COMMAND>

Commands:
  discover  Search the local /24 for OpenAI-compatible servers and Ollama
  test      Ask one endpoint what it is
  key       The access key of the LLM endpoint, kept in the system keyring
  server    Saved model servers: endpoint, models and access key per entry
  help      Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm discover

```text
Search the local /24 for OpenAI-compatible servers and Ollama.

Connection attempts only, to four ports, and only when you ask for it. Nothing is written and no credentials are sent.

Usage: humanitl llm discover [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --subnet <CIDR>
          The network to search, as CIDR; without it, the local /24 of the default route. Never wider than a /24

      --config <PATH>
          Read this config file instead of the usual one

      --port <PORT>
          A port to ask, repeatable; without it 11434, 1234, 8000 and 8080

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm test

```text
Ask one endpoint what it is: which API answered, its models, how long.

GET requests in the background service for the model list of the endpoint (and /api/tags first on a plain Ollama server without a path prefix), no credentials and no redirects. Nothing goes through the sandbox.

Usage: humanitl llm test [OPTIONS] <URL>

Arguments:
  <URL>
          The address as it would stand in `llm.endpoint`

Options:
      --json
          Machine-readable output, one JSON value

      --timeout-ms <N>
          Deadline for the whole probe; without it the background service's default

      --config <PATH>
          Read this config file instead of the usual one

      --with-key
          Send the stored access key along, if URL has the origin of llm.endpoint; the background service never gives it to another address

      --server <NAME>
          With --with-key: use the key of this saved server.

          With --with-key: the key of this saved server instead of the active one, sent only if URL has the origin of that server.

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm key

```text
The access key of the LLM endpoint, kept in the system keyring.

The key never stands in config.toml, on a command line, in a log or in the recording; the configuration file carries only a reference to it.

Usage: humanitl llm key [OPTIONS] <COMMAND>

Commands:
  status  Whether a key is stored, and where: system keyring or 0600 file
  set     Store the key. It is read from stdin, never from the command line
  remove  Remove the key and its reference from the configuration file
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --server <NAME>
          The saved server whose key is meant; without it, the active one

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm key status

```text
Whether a key is stored, and where: system keyring or 0600 file

Usage: humanitl llm key status [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --server <NAME>
          The saved server whose key is meant; without it, the active one

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm key set

```text
Store the key. It is read from stdin, never from the command line; at a terminal the input is hidden

Usage: humanitl llm key set [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --server <NAME>
          The saved server whose key is meant; without it, the active one

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm key remove

```text
Remove the key and its reference from the configuration file

Usage: humanitl llm key remove [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --server <NAME>
          The saved server whose key is meant; without it, the active one

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm server

```text
Saved model servers: endpoint, models and access key per entry.

The active server is what `llm.endpoint`, `llm.models` and `llm.api_key_ref` show; only its address gets the stored key. A switch applies to the next session, a running session keeps its server.

Usage: humanitl llm server [OPTIONS] <COMMAND>

Commands:
  ls        List the saved servers; the active one is marked
  add       Save a server; its key follows with `humanitl llm key set`
  use       Make a server the active one, from the next session on
  rename    Rename a server. Its key stays where it is
  rm        Remove a server and, unless --keep-key, its key from the keyring
  edit      Change the address or models of a saved server
  assign    Let a profile or a project use a saved server
  unassign  Remove the server a profile or a project uses
  confirm   Confirm the saved server the project in a folder chooses
  help      Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm server ls

```text
List the saved servers; the active one is marked

Usage: humanitl llm server ls [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl llm server add

```text
Save a server; its key follows with `humanitl llm key set`.

Save a server. Its key follows with `humanitl llm key set --server NAME`.

Usage: humanitl llm server add [OPTIONS] <NAME> <URL>

Arguments:
  <NAME>
          1 to 32 characters a-z, 0-9, - and _

  <URL>
          The address as it would stand in `llm.endpoint`

Options:
      --json
          Machine-readable output, one JSON value

      --model <MODEL>
          A model of this server, repeatable; the first is the default

      --config <PATH>
          Read this config file instead of the usual one

      --use
          Make it the active server right away

      --local[=<BOOL>]
          Count it as local, though its name looks public.

          Mark it as a server in your own network whose name looks public: it counts as local, also under `llm.cloud = block`.

          [possible values: true, false]

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm server use

```text
Make a server the active one, from the next session on

Usage: humanitl llm server use [OPTIONS] <NAME>

Arguments:
  <NAME>
          The saved server

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl llm server rename

```text
Rename a server. Its key stays where it is

Usage: humanitl llm server rename [OPTIONS] <NAME> <NEW>

Arguments:
  <NAME>
          The saved server

  <NEW>
          The new name

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl llm server rm

```text
Remove a server and, unless --keep-key, its key from the keyring

Usage: humanitl llm server rm [OPTIONS] <NAME>

Arguments:
  <NAME>
          The saved server

Options:
      --json
          Machine-readable output, one JSON value

      --use <NEXT>
          The server to use afterwards; required for the active server while there are others

      --config <PATH>
          Read this config file instead of the usual one

      --keep-key
          Leave the key of the server in the keyring

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm server edit

```text
Change the address or models of a saved server.

Change the address or the models of a saved server without making it the default. Its key stays and goes only to its own address.

Usage: humanitl llm server edit [OPTIONS] <NAME>

Arguments:
  <NAME>
          The saved server

Options:
      --json
          Machine-readable output, one JSON value

      --url <URL>
          The new address, as it would stand in `llm.endpoint`

      --config <PATH>
          Read this config file instead of the usual one

      --model <MODEL>
          The models, repeatable; the first is the default. Replaces the list; without it the models stay

      --no-models
          Remove every model of the server

  -v, --verbose...
          Explain what is happening; repeat for more

      --local[=<BOOL>]
          Count it as local, though its name looks public.

          Mark it as a server in your own network (`--local`) or remove the mark (`--local=false`); without it the mark stays while the address keeps its origin.

          [possible values: true, false]

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm server assign

```text
Let a profile or a project use a saved server. A project's choice made here counts as confirmed for that folder

Usage: humanitl llm server assign [OPTIONS] --profile <PROFILE> <NAME>
       humanitl llm server assign [OPTIONS] --project [<DIR>] <NAME>

Arguments:
  <NAME>
          The saved server

Options:
      --json
          Machine-readable output, one JSON value

      --profile <PROFILE>
          A profile (`profiles/<name>.toml`)

      --config <PATH>
          Read this config file instead of the usual one

      --project [<DIR>]
          A project folder; the current directory when given without a value

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm server unassign

```text
Remove the server a profile or a project uses; it then uses the default

Usage: humanitl llm server unassign [OPTIONS] --profile <PROFILE>
       humanitl llm server unassign [OPTIONS] --project [<DIR>]

Options:
      --json
          Machine-readable output, one JSON value

      --profile <PROFILE>
          A profile (`profiles/<name>.toml`)

      --config <PATH>
          Read this config file instead of the usual one

      --project [<DIR>]
          A project folder; the current directory when given without a value

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl llm server confirm

```text
Confirm the saved server the project in a folder chooses, so that a session there starts with it

Usage: humanitl llm server confirm [OPTIONS] <NAME>

Arguments:
  <NAME>
          The saved server the project chooses

Options:
      --json
          Machine-readable output, one JSON value

      --project <DIR>
          The project folder; the current directory without it

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl intercept

```text
Pause holding requests, resume it, or show whether it is paused

Usage: humanitl intercept [OPTIONS] <COMMAND>

Commands:
  status  Show whether holding is on or paused, and since when
  pause   Pause holding until you resume it
  resume  Resume holding: every request no rule decides waits again
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl intercept status

```text
Show whether holding is on or paused, and since when

Usage: humanitl intercept status [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl intercept pause

```text
Pause holding until you resume it, the next session starts or the background service stops.

While paused, a request that would wait for your decision goes out at once instead of waiting, and is recorded with the reason "paused". When nobody is asked (--ask none) nothing waits, and the pause changes nothing. Block rules, the hard block on verified secrets, the sandbox and the recording stay. The agent in the sandbox is not told. No setting makes the pause permanent.

Usage: humanitl intercept pause [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl intercept resume

```text
Resume holding: every request no rule decides waits again

Usage: humanitl intercept resume [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl egress

```text
Show and check the decision proxy behind Humanitl.

The decision proxy behind Humanitl (`egress.proxy`): show it, check the connection, store its credentials.

Usage: humanitl egress [OPTIONS] <COMMAND>

Commands:
  status  Show the decision proxy as config.toml names it
  check   Open a tunnel through `egress.proxy` to a fixed target
  auth    Store or remove the credentials of the decision proxy
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl egress status

```text
Show the decision proxy as config.toml names it, the way out the running background service takes, and whether credentials are stored

Usage: humanitl egress status [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl egress check

```text
Open a tunnel through `egress.proxy` to a fixed target (example.com:443) and the TLS handshake in it, as config.toml says now. Sends no request, so nobody has to decide anything at the proxy

Usage: humanitl egress check [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl egress auth

```text
Store or remove the credentials of the decision proxy

Usage: humanitl egress auth [OPTIONS] <COMMAND>

Commands:
  set     Store the proxy credentials in the system keyring
  remove  Remove the credentials and `egress.proxy_auth_ref`
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl egress auth set

```text
Store the proxy credentials in the system keyring.

Store USER:PASSWORD in the system keyring and set `egress.proxy_auth_ref`. Read from stdin, never from the command line; at a terminal the input is hidden.

Usage: humanitl egress auth set [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl egress auth remove

```text
Remove the credentials and `egress.proxy_auth_ref`

Usage: humanitl egress auth remove [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl agents

```text
Show and manage agents installed in isolation.

Where each agent comes from (this computer or installed in isolation), its installed version and login; set the source, install or update an agent in a maintenance sandbox, remove the isolated installation of an agent.

Usage: humanitl agents [OPTIONS] <COMMAND>

Commands:
  status    Show every agent, or one
  key       An agent's own access key: status, set from stdin, remove
  source    Set where an agent comes from
  remove    Remove the isolated installation of an agent with its program
  install   Install an agent in isolation, in a maintenance sandbox
  update    Update an agent installed in isolation, in a maintenance sandbox
  login     Log an agent installed in isolation in
  callback  Pass the login callback URL from the browser to the agent
  logout    Remove an agent's stored sign-in
  cancel    Cancel the running install, update
  config    Change an agent's configuration
  help      Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents status

```text
Show every agent, or one: its source with origin or company lock, the installed version and signature, whether it is logged in, its size. No agent installed in isolation is started for this

Usage: humanitl agents status [OPTIONS] [AGENT]

Arguments:
  [AGENT]
          Only this agent, such as `claude`

Options:
      --check
          Ask each installed agent's vendor for its current version first, only for the version, no download (GitHub #203). Without it, a request leaves only when `agents.auto_update` is `notify` or `install`, at most once a day

      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents key

```text
An agent's own access key: status, set from stdin, remove.

The agent's own access key, `agents.<id>.api_key_ref`: a session of this agent gets it instead of `llm.api_key_ref` and speaks to the agent's own provider. The key is read from stdin, never from the command line; at a terminal the input is hidden. Only for an agent that does not reach a model through the model server alone.

Usage: humanitl agents key [OPTIONS] <COMMAND>

Commands:
  status  Whether the agent has its own key, and where it lies
  set     Store the agent's own key
  remove  Remove the agent's own key and its reference
  help    Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents key status

```text
Whether the agent has its own key, and where it lies

Usage: humanitl agents key status [OPTIONS] <AGENT>

Arguments:
  <AGENT>
          The agent, such as `claude`

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help
```

## humanitl agents key set

```text
Store the agent's own key. It is read from stdin, never from the command line; at a terminal the input is hidden

Usage: humanitl agents key set [OPTIONS] <AGENT>

Arguments:
  <AGENT>
          The agent, such as `claude`

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents key remove

```text
Remove the agent's own key and its reference; the agent falls back to `llm.api_key_ref`

Usage: humanitl agents key remove [OPTIONS] <AGENT>

Arguments:
  <AGENT>
          The agent, such as `claude`

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents source

```text
Set where an agent comes from: `host` (on this computer) or `depot` (installed in isolation), the key `agents.<id>.source`. Switching back to `host` keeps the isolated installation

Usage: humanitl agents source [OPTIONS] <AGENT> <SOURCE>

Arguments:
  <AGENT>
          The agent, such as `claude`

  <SOURCE>
          `host` or `depot`

          [possible values: host, depot]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents remove

```text
Remove the isolated installation of an agent with its program, configuration and login; refused while a session uses it. The source stays as it is

Usage: humanitl agents remove [OPTIONS] <AGENT>

Arguments:
  <AGENT>
          The agent, such as `claude`

Options:
      --json
          Machine-readable output, one JSON value

      --yes
          Do not ask

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents install

```text
Install an agent in isolation, in a maintenance sandbox: no project, only the vendor's hosts without a hold, nothing downloaded runs on the host. Shows the terminal of the installation. The version is pinned; only `update` changes it

Usage: humanitl agents install [OPTIONS] <AGENT>

Arguments:
  <AGENT>
          The agent, such as `claude`

Options:
      --json
          Machine-readable output, one JSON value

      --version <VERSION>
          The version; without it the vendor's current one

      --config <PATH>
          Read this config file instead of the usual one

      --yes
          Do not ask

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents update

```text
Update an agent installed in isolation, in a maintenance sandbox, or switch back to a version its isolated installation still holds (`--version`). Running sessions keep their version; the next one starts the new

Usage: humanitl agents update [OPTIONS] <AGENT>

Arguments:
  <AGENT>
          The agent, such as `claude`

Options:
      --json
          Machine-readable output, one JSON value

      --version <VERSION>
          The version; without it the vendor's current one

      --config <PATH>
          Read this config file instead of the usual one

      --yes
          Do not ask

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents login

```text
Log an agent installed in isolation in, in a maintenance sandbox with that program and no project: only its login hosts pass without a hold, and only the credential file, checked by the guard, goes back into the isolated installation. Shows the terminal of the login; every session after it starts logged in. Claude Code signs in with a subscription: the login run starts `claude setup-token`, and the background service keeps the token it prints in the keyring, masked in the terminal

Usage: humanitl agents login [OPTIONS] <AGENT>

Arguments:
  <AGENT>
          The agent, such as `claude`

Options:
      --json
          Machine-readable output, one JSON value

      --open
          Open the login URL in a browser on this computer.

          Open the login URL in the browser of this machine once the agent prints it. Only a URL to one of the adapter's login hosts is ever opened; any other is shown, never opened.

      --config <PATH>
          Read this config file instead of the usual one

      --yes
          Do not ask

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents callback

```text
Pass the login callback URL from the browser to the agent.

Deliver the callback URL from the browser's address bar into the running login, where the agent waits for it on its own loopback. Only exactly the agent's callback (`http://localhost:<port><path>?...`) is delivered, inside the sandbox; no port is forwarded. Not under Seatbelt (macOS): there only the device flow works.

Usage: humanitl agents callback [OPTIONS] <AGENT> <URL>

Arguments:
  <AGENT>
          The agent, such as `codex`

  <URL>
          The URL from the browser's address bar

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents logout

```text
Remove an agent's stored sign-in: the token of a subscription sign-in from the keyring and the credential file of its isolated installation. The next session starts without it; a running one keeps what it has

Usage: humanitl agents logout [OPTIONS] <AGENT>

Arguments:
  <AGENT>
          The agent, such as `claude`

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents cancel

```text
Cancel the running install, update, sign-in or configuration run of an agent: its sandbox ends and nothing is taken over; the isolated installation stays as it was. Without a running run nothing changes

Usage: humanitl agents cancel [OPTIONS] <AGENT>

Arguments:
  <AGENT>
          The agent, such as `claude`

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl agents config

```text
Change an agent's configuration: the agent runs on a writable copy of its configuration without a project; afterwards the changed files are listed, keys that run commands highlighted, and taken over only after confirmation

Usage: humanitl agents config [OPTIONS] <AGENT>

Arguments:
  <AGENT>
          The agent, such as `claude`

Options:
      --json
          Machine-readable output, one JSON value

      --show
          Only list the configuration as it is, with its keys that run commands

      --accept
          Take over the waiting changes of a configuration run.

          Take over the changes of a configuration run that waits for a confirmation.

      --config <PATH>
          Read this config file instead of the usual one

      --discard
          Discard the waiting changes of a configuration run.

          Discard the changes of a configuration run that waits for a confirmation.

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --yes
          Do not ask before the configuration run, and take its changes over without asking

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl projects

```text
List, show and clean up known projects.

The project register: the projects the background service knows with their last start, agent and sessions, and what was chosen for one of them.

Usage: humanitl projects [OPTIONS] <COMMAND>

Commands:
  ls        List the known projects, the latest start first
  show      Show one project by its folder
  clean     Delete recorded data of projects, after a plan
  forget    Forget a project: its stored project settings and its register entry
  proposal  Show the start proposal for a folder
  help      Print this message or the help of the given subcommand(s)

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl projects ls

```text
List the known projects, the latest start first: name, folder, agent, last start, sessions, and whether a session runs or changes wait

Usage: humanitl projects ls [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl projects show

```text
Show one project by its folder: its entry and every key set for this project with the chosen value, the value that applies and its origin

Usage: humanitl projects show [OPTIONS] <PATH>

Arguments:
  <PATH>
          The project folder; relative to the current directory

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl projects clean

```text
Delete recorded data of projects, after a plan.

Clean up: the background service lists every item it would delete (recorded requests with their bodies, waiting changes of a session with a working copy, project settings, register entries) with size, and asks. Without a folder every project except what is in use. The project folder and the audit log are never deleted. Without a terminal it deletes only with --yes and otherwise ends with exit 1 and the plan.

Usage: humanitl projects clean [OPTIONS] [PATHS]...

Arguments:
  [PATHS]...
          The project folders; relative to the current directory. None means every project

Options:
      --json
          Machine-readable output, one JSON value

      --older-than <DAYS>
          Only requests older than this many days, and the choice and entry of projects not started for so long

      --config <PATH>
          Read this config file instead of the usual one

      --include-waiting-changes
          Also discard changes not yet applied.

          Also discard changes of a session with a working copy that wait for apply or discard. Changes not applied are lost for good.

      --unassigned
          Only the sessions that belong to no project

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --yes
          Delete without asking

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl projects forget

```text
Forget a project: its stored project settings and its register entry, shown as a plan and asked first. Recorded requests stay

Usage: humanitl projects forget [OPTIONS] <PATH>

Arguments:
  <PATH>
          The project folder; relative to the current directory

Options:
      --json
          Machine-readable output, one JSON value

      --yes
          Forget without asking

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl projects proposal

```text
Show the start proposal for a folder: every field of the first-start screen (agent and its source, folder mode, isolation, ask mode, model server, profile) with its options, the default, and why an option is not available. The defaults are the start that would happen without a screen. Nothing is saved

Usage: humanitl projects proposal [OPTIONS] [PATH]

Arguments:
  [PATH]
          The project folder; relative to the current directory. Without it, the current directory

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl app

```text
Open the start window of the desktop app, with a folder preselected.

When an app is connected to the background service, the service hands it the folder and the app brings its window forward; otherwise this starts the app (`humanitl-app --project PATH` next to this program or on PATH, on macOS `open -a Humanitl`). A known project is marked under "Recent", a new folder gets the first-start screen. Nothing starts before "Start" in the window.

Limits: on macOS an app that already runs without a connection to the background service only comes forward, without the folder preselected; on Linux such an app is not seen, and a second one starts.

Usage: humanitl app [OPTIONS] [PATH]

Arguments:
  [PATH]
          The folder to preselect; `.` is the current directory. Without it, the start window without a preselection

Options:
      --json
          Machine-readable output, one JSON value

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl settings

```text
Show and change every setting in a full-screen view.

It shows categories, search with `/`, the origin of each value, and values locked by your company read only. The view is rendered from the background service's settings catalog and writes through the same calls as the app. With --project, the values a start in that folder would get; there only the keys of the level This project can be changed. Secrets (access key, proxy credentials) are typed without echo and sent once. Without a terminal, or with --json, there is no view: use `humanitl config get` and `humanitl config set`.

Usage: humanitl settings [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --project <PATH>
          Show and change the settings of this project (level This project) instead of your own for all projects (level Mine); relative to the current directory

      --config <PATH>
          Read this config file instead of the usual one

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

## humanitl setup

```text
Set up Humanitl: isolation level, agents, install and sign-in.

The same walk as the first start of the desktop app, on a full-screen view when stdin and stdout are a terminal: welcome, isolation level (the recommended one preselected), agents (the ones found on this computer marked, each from this computer or installed in isolation), install and sign-in, then the ready line with `humanitl go <agent>`. The level only ever raises the settings, never lowers them. An access key is typed without echo; a sign-in with a code runs in the agent's own login, where its page is printed, never opened. Esc, q and Ctrl+C end the walk: nothing is finished, and a running install keeps running in the background service (`humanitl agents status`). Without a terminal, or with --json, nothing is asked: the flags carry the choice, without --level the recommended level is taken, without --agent no agent is installed, and sign-in is left to `humanitl agents login <agent>`. On a machine already set up the command shows the state and asks whether to walk again; --again does it without asking. A bare `humanitl` on a terminal of a machine not set up offers this walk.

Usage: humanitl setup [OPTIONS]

Options:
      --json
          Machine-readable output, one JSON value

      --level <LEVEL>
          The isolation level; without it the recommended one

          Possible values: policy, namespaces, kernel.

      --agent <AGENT>
          An agent to set up, such as `claude`; repeat for more

      --config <PATH>
          Read this config file instead of the usual one

      --source <SOURCE>
          `host` or `depot` for the --agent before it; before any --agent, for all.

          `host` (the program on this computer) or `depot` (installed in isolation), for the --agent right before it; given before every --agent, for all of them. Without it an agent found on this computer stays there, any other is installed in isolation.

          Possible values: host, depot.

  -v, --verbose...
          Explain what is happening; repeat for more

  -q, --quiet
          Only the result, no notes

      --skip
          Finish with the level of today and set up no agent

      --again
          Walk again on a machine already set up, without asking first

      --profile <NAME>
          Use this profile (or that sandbox profile)

  -h, --help
          Print help (see a summary with '-h')
```

