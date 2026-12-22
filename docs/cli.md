# The command line

Applies to: Humanitl 0.1

`humanitl` is a thin client of the background service (ADR-018). Every capability is a RPC
first; the command line calls it and formats the answer. It contains no
domain logic, and it makes nothing up.

This document describes `humanitl run`, `humanitl go`, `humanitl doctor`, `humanitl config`,
`humanitl audit` and the three `humanitl daemon` commands in full, `humanitl projects`,
`humanitl app` and `humanitl settings` in short, and the
remaining subcommands only as far as they concern `run`. Every flag of every
command, the configuration flags included, is on the manual page
`humanitl(1)` and the pages of the commands (see below); the
[CLI reference](reference/cli.md) collects the help texts. The canonical list of
all subcommands is in `backlog/CONVENTIONS.md` 3.8.

`humanitl --help` shows only the commands and the few switches of every
command; `humanitl help COMMAND` shows the help of one command. The full
reference is the manual: `man humanitl` describes sessions and decisions,
lists every configuration flag (`--hold-timeout-secs` and the others, which
`--help` does not show) with its description, the environment, the files and
the exit codes, and `man humanitl-sandbox-check` and the other pages describe
one command each. The pages are generated from the same definitions as
`--help` into `docs/man/` (`make man`) and installed with every
package. Without a man database, as from the AppImage or on macOS,
`humanitl --man [COMMAND ...]` prints a page: `humanitl --man | man -l -` on
Linux, `humanitl --man | mandoc -a` on macOS. `humanitl config schema` prints
the configuration schema.

## `humanitl run`

```
humanitl run [--profile NAME] [--work DIR] [--work-mode ro|rw]
             [--ask ui|terminal|none] [--llm URL|NAME] [-- CMD...]
```

Starts a session in the project folder: the background service builds the sandbox, the
agent runs inside it, and `humanitl run` ends with the agent's exit code.

### What the command does, in order

1. **Resolve the profile of the session.** This is the first step, before the
   connection to the background service and before anything else. A `.humanitl/profile.toml`
   in the project comes from a cloned repository and is therefore foreign text;
   whoever sets a locked key or wants to mount host paths gets `CONFIG_003`
   here, and the session does not start
   (`backlog/CONVENTIONS.md` 4.23).
2. **Connect to the background service** and check the contract version. Without a background service
   there is no proxy, no recording and no sandbox.
3. **Send `Sandbox(Start)`** — with the profile of this session, the
   project folder, the work mode, the ask mode and the configuration values
   from the command line. The background service then resolves again for exactly this
   session and rebuilds the rule store, the hold deadline and the passthrough
   to the language model from them.
4. **Show the three guarantees** as soon as the background service has measured them on the
   running sandbox — one line each, `[ok  ]` or `[FAIL]`. A red guarantee ends
   the session with exit 3; the sandbox is shut down in the process.
5. **Pass the agent's output through** and end with its exit code.

### The flags

| Flag | Acts on | Meaning |
|---|---|---|
| `--profile NAME` | — | The profile of the session (`profiles/*.toml`), for example `llm-only`. A name that does not exist is `CONFIG_001`. Under `humanitl sandbox` the same flag names something else, namely the bwrap profile; which meaning applies is decided by the subcommand. |
| `--work DIR` | `sandbox.work_dir` | The project folder that sits in the sandbox as `/work`, for this one call; it is not stored. Without it the folder stored in `sandbox.work_dir` applies (the one chosen in Setup or Settings, or set with `humanitl config set sandbox.work_dir DIR`), and only when nothing is stored the current directory. It must be absolute, without `..`, a directory, and lie below the home directory or be exactly what `config.toml` says, under the path it really has (no symbolic link in it). Anything else is `SANDBOX_006`. |
| `--work-mode ro\|rw` | `sandbox.work_mode` | Whether the agent may write in the project. |
| `--ask ui\|terminal\|none` | `hold.ask_mode` | Where a request that waits for a decision is decided. See below. |
| `--llm URL` | `llm.endpoint` | The language model of this session. From it comes the declared passthrough: a rule in rank 1 that never waits for a decision and overtakes your own block rules, for the inference paths of this one host. It stands as a rule of its own in the list, under `http://humanitl.internal/` and in the recording. If the address is not in your own network according to its name, the start reports `LLM_006`; the session starts anyway. Nothing is resolved for this. |
| `--llm NAME` | `llm.server` | One of the saved model servers for this session (HUM-400): a value without `://` is a name, not an address, and is the same as `--llm-server NAME`. It beats the server the profile in the repository, a profile or `llm.active` chooses, and only this server is the passthrough and gets its stored key. A name that is not saved refuses the start with `CONFIG_021`; there is no fallback to the active server. A background service before contract 1.28 cannot take the choice and gets `CLI_004` instead of a start with another server. At the start `humanitl run` prints the server of the session and where the choice comes from (`[humanitl] llm server: work (chosen by the project profile …)`). |
| `--backend auto\|bwrap\|podman\|seatbelt\|qemu` | `sandbox.backend` | The sandbox backend of this session (HUM-432), the short name of `--sandbox-backend`. `auto` is bubblewrap on Linux and Seatbelt on macOS; `qemu` is the isolation level "Own kernel", a micro-VM with a guest kernel of its own, on Linux on x86-64. A chosen backend never falls back to another one. See "Choosing the sandbox backend". |
| `--podman-runtime crun` | `sandbox.podman.runtime` | The OCI runtime under Podman for this session, the short name of `--sandbox-podman-runtime`. It needs Podman as the backend; with any other backend the start ends with `SANDBOX_034` instead of running at another isolation level than the one asked for. The isolation level "Own kernel" is no runtime of Podman any more but the backend `qemu`; the earlier value `krun` is refused when the configuration loads (`CONFIG_023`). |
| `-- CMD...` | `agent.command` | The command in the sandbox, instead of the agent from the configuration. `-- bash` is the way to look at the sandbox from the inside, and to start the agent by hand there (see "A shell for the agent"). |

**Where the project folder comes from (HUM-293).** `humanitl run`,
`humanitl sandbox run` and the app take the same folder: `--work` for one
call, else `sandbox.work_dir` from `HUMANITL_SANDBOX__WORK_DIR`, a profile or
`config.toml`, else the current directory. A refused folder says which of these
it came from, so the sentence never sends you to a `config.toml` that holds
nothing:

```text
$ cd ~ && humanitl sandbox run
error[SANDBOX_006]: Mount not allowed
  why: the project folder from the current directory names /home/u: /home/u contains /home/u/.config/humanitl, Humanitl's own configuration directory …; choose the folder of a single project instead, such as ~/projects/xyz
  fix: choose a project folder: humanitl config set sandbox.work_dir <dir>
  docs: https://github.com/nurkert/Humanitl/blob/main/docs/DIAGNOSTICS.md#sandbox_006
```

With a stored folder the source reads `sandbox.work_dir in
~/.config/humanitl/config.toml`, with the flag `--work`, with the variable
`the environment variable HUMANITL_SANDBOX__WORK_DIR`. A session that runs
keeps its folder; a newly chosen one applies to the next start.

**The stored folder is checked again at every start (HUM-294).** Setup,
Settings and `humanitl config set sandbox.work_dir` store the resolved path,
with every symbolic link followed. At every plan and start the background service resolves
the stored folder once more and applies the same three checks as to `--work`:
a directory, allowed by the mount policy, and below the home directory or
exactly the declared folder. A folder outside the home directory counts as
declared only while its stored text is still the path it resolves to. If a
parent directory is later replaced by a link that leads out of the home
directory, the start ends with `SANDBOX_006` from `sandbox.work_dir in
~/.config/humanitl/config.toml`, and the sentence names where the path now
leads. A folder outside the home directory written by hand through a link is
refused the same way; `humanitl config set sandbox.work_dir <dir>` writes its
real path. A stored folder that no longer exists is `SANDBOX_006` already in
the plan, so Setup shows it red before any start. The start then mounts the
folder only if the directory it opens still lies at the path it checked.

**Only the background service's config file declares a folder outside the home directory
(HUM-296).** `humanitl run --config other.toml` sends the folder from
`other.toml` to the background service, and the background service does not read that file. Below the
home directory the folder starts as usual. Outside it the start ends with
`SANDBOX_006` from `sandbox.work_dir in other.toml`; the sentence names the
background service's file, and the fix is the command that declares the folder there:
`humanitl --config ~/.config/humanitl/config.toml config set sandbox.work_dir
<dir>`. `humanitl sandbox run --config other.toml` starts without the background service
and keeps reading the declaration from the file it names.

Every other configuration flag (`--hold-timeout-secs`, `--findings-enabled`
and so on) belongs to the configuration and not to a session. The background service
accepts only five paths from the client — `llm.endpoint`, `hold.timeout_secs`,
`sandbox.backend`, `sandbox.podman.runtime` and `sandbox.min_isolation` — and
answers every other one with `CONFIG_003`; for the two backend paths it still
applies `sandbox.min_isolation` and the admission, and the floor itself only
rises. The reason is in
`backlog/CONVENTIONS.md` 4.26: a client that could set any key would thereby
decide the mount surface of the sandbox and the process inside it. Whoever
wants to change another value writes it into `config.toml` or into a profile of
their own, where a human wrote it and the background service reads it.

### The three ask modes

- **`ui`** — requests without a rule stay in the queue, and the human decides
  in the application. `humanitl run` says so in one line before the start and
  writes nothing more about it afterwards; the application shows the card.
  If no application is running, the deadline expires and the request is
  blocked. A line per request that waits for a decision (planned, not printed yet) comes with
  HUM-042: it needs the event stream of the flows and the sanitising of the
  values that come from the agent's request.
- **`none`** — nobody is asked. The deadline is zero, every request without a
  rule runs straight into the timeout, and the agent gets `504` with
  `reason: timeout`. This is the mode of the profile `llm-only`: there a rule
  (`block host "**"`) decides beforehand anyway, and the agent gets `403`.
- **`terminal`** — the human decides in the same terminal. As soon as a
  request waits for a decision, a box appears on `stderr` while the agent's output keeps
  running on `stdout`:

  ```
  ┌─ humanitl · request waits for a decision (1 of 2) ─────── 04:52 left ─┐
  │ POST https://api.github.com/graphql                                   │
  │ from: opencode · webfetch                                             │
  │ size: 2.1 KB                                                          │
  │ findings: 1 · api_key.github in header Authorization                  │
  │ catalog: github.api · rank #37                                        │
  │                                                                       │
  │ [a] allow once   [s] allow this session   [b] block   [r] rule…       │
  │ [v] view body    [n] next                                             │
  └───────────────────────────────────────────────────────────────────────┘
  ```

  The keys:

  | Key | What it does |
  |---|---|
  | `a` | Allows this one request. |
  | `s` | Allows it and creates a rule for this host, valid for this session. |
  | `b` | Blocks it. The agent gets `403`. |
  | `r` | Asks for the target (URL, host, apex, host and method) and duration (once, session, permanent), shows the rule and creates it after `Enter`. Two targets can fail and say so: an apex the service does not know (an address, an unknown suffix), and a method the contract does not name — a rule that would then be broader than what was on the screen is not created. |
  | `e` | Writes the request including its full body to `$XDG_RUNTIME_DIR/humanitl/edit-<id>.http` (0600, newly created, without following a symlink), opens `$VISUAL` or `$EDITOR` (otherwise `vi`) and sends the result as `allow_edited`. The file is deleted after reading. Without `$XDG_RUNTIME_DIR` this path refuses service instead of writing into a directory anyone can write to. A body that is not UTF-8 is not edited: what an editor made of it would go out as something other than what the agent sent. |
  | `v` | Shows the first 4 KiB of the body; whatever is not printable is shown as hex. |
  | `n` | Goes to the next request that waits for a decision, without deciding. |
  | `Esc`, `Ctrl+C` | Closes the box. The request keeps waiting for a decision. |

  The box is redrawn every second so that the clock at the top right is
  correct, and it disappears as soon as the request is decided — even when
  someone else decided it in the window. If the deadline expires,
  `[humanitl] timed out -> blocked` appears, and the next flow that waits for a decision
  comes up.

  It needs a terminal on the input and at least 40 columns. Without a
  terminal — in a pipe, in a script — the command refuses service with
  `CLI_002`: nobody meant bytes from a pipe as an answer. The box is also
  ASCII; a width in characters is not the same as a width in columns, and a
  double-width character would make every line wrap.
  A path in another script is therefore not readable in the box; whoever wants
  to read it uses `humanitl flows show`. While the box is up, the agent's
  output is kept back (at most 256 KiB); afterwards it goes out and the box is
  redrawn above it.

  Every field runs through `sanitize_note` and is clamped to the window width:
  what the agent sends is text and not a control sequence, and no address
  pushes the key line off the screen.

  For **full-screen TUI agents such as OpenCode** `CLI_002` remains the answer
  (`backlog/CONVENTIONS.md` 4.10): a TUI redraws the whole screen, and the box
  would be gone after the first frame. The decision is made on the effective
  command — `humanitl run --ask terminal -- bash` starts no TUI and gets the
  prompt.

### A shell for the agent

`humanitl run -- bash` with a terminal on `stdin` connects this terminal to
the session, like `humanitl sandbox attach`: raw mode once the background service reports
`running`, the window size, every key to the shell, and the prefix key with
its table (`Ctrl+B d` keeps the session running in the background, `terminal.prefix`). The session's terminal is the background service's
own pseudo-terminal, never this one; the bytes come back filtered as for
`attach` (HUM-280).

In that shell the configured agent is on `PATH`: when it lies outside the
sandbox's mounts (`~/.opencode/bin`, `~/.local/bin`, `~/bin`), the background service
binds that one file read-only at `/run/humanitl/agent/<name>` by the rules of
HUM-278 and puts `/run/humanitl/agent` first on `PATH`. The adapter's files
and environment are the same as for an agent the background service starts itself:
model, key file, CA and configuration. So `opencode` (or `pi`) starts with the
configured model and key, `Ctrl+C` stops it and returns to the shell, `exit`
ends the session, and `Ctrl+B d` leaves it running for a later
`humanitl sandbox attach`. The command after `--` itself is never bound; it
must be startable inside the sandbox. pi is a script and is never bound; it
must lie under a mount such as `/usr/local`. If the key store does not give
out the model's key (`LLM_009`, for example a locked keyring), a command of
your own still starts, without the key, and the start reports `LLM_009` as a
warning; the agent in that shell then has no key. A session without a command
stops with `LLM_009` as before.

Without a terminal on `stdin`, with `--ask terminal` (whose box needs the same
keyboard) or with `--json`, the command keeps reading along as described
below.

### A second shell next to the agent

`humanitl sandbox exec` opens a further shell in the running sandbox, like
`docker exec`: the agent keeps running and keeps its own terminal, and the
shell gets a terminal of its own. Without a command after `--` it is an
interactive `bash`, or `sh` when the sandbox has no `bash`, both without start
files (`--norc --noprofile`, `ENV` unset); `humanitl sandbox exec -- htop`
runs that instead. The shell carries the same limits as the
agent: the seccomp filter, the mounts, the project folder at `/work`, the
network only through the proxy and its rules, the same environment with the
configured agent on `PATH`. It is started from inside the sandbox by the
shim, never by entering its namespaces from outside (HUM-299,
`docs/SECURITY.md` section 4).

```text
$ humanitl sandbox exec
Shell 4f2a91c3-1 in sandbox 0193…
Keep running in the background: Ctrl+B d, help: Ctrl+B ?
agent@sandbox:/work$
```

`Ctrl+B d` leaves the shell running in the background; `humanitl sandbox attach
--shell 4f2a91c3-1` opens it again, with `--read-only` to watch; the id holds
only for this session. A command that ends before a terminal has it open
leaves its output and exit code for the first client, for 30 seconds. The
shell is not private against the agent, which runs as the same user next to
it: do not type secrets there (`docs/SECURITY.md` section 4). One client writes,
any number watch, as for the agent's terminal. The shell ends when its
process exits (the command ends with its exit code) or when the sandbox
stops; it never outlives the session. At most four further shells live at a
time; a fifth is refused with `TERM_002`. Without a terminal on `stdin` the
command only watches the output until the shell ends.

### A session with a working copy

`humanitl run` keeps the project folder untouched while the agent works,
wherever the system allows it: `sandbox.mode` defaults to `auto`, which the
background service resolves to a working copy on Linux with bubblewrap 0.11 or
newer, a runtime directory on tmpfs and the project mounted writable
(HUM-357), and on macOS when the project is writable and an APFS clone of it
succeeds (HUM-374). On Linux the folder lies read-only under a layer in RAM, on
macOS the agent works in the clone; the agent sees and
changes `/work` as usual, and every change goes to that layer (HUM-350,
`docs/SECURITY.md` section 5.2). When the agent ends, `run` says how many
changes wait.

Where one of these conditions is missing, `auto` runs direct, as before
HUM-350: the agent writes to the project folder, and the start says so with
the warning `SANDBOX_033`, which names the cause and its fix, for example:

```text
warning[SANDBOX_033]: Working copy not available, writing directly
  why: /usr/bin/bwrap is bubblewrap 0.9.0; a working copy needs --overlay, which came with bubblewrap 0.11.0; sandbox.mode is auto, so this session writes to the project folder directly. Fix the cause for a working copy, or set sandbox.mode = "direct" to silence this
  fix: …
```

An explicit choice never falls back: `--disposable` or
`sandbox.mode = "disposable"` refuses such a start with `SANDBOX_030` instead of writing to
the folder. `--direct` or `sandbox.mode = "direct"` lets the agent write to
the folder directly without a notice. On macOS there is no working
copy; `auto` runs direct there without a notice, and `disposable` refuses.

```text
$ humanitl run              # a working copy where the system allows it
$ humanitl run --direct     # this session writes to the project folder
$ humanitl run --disposable # a working copy or nothing
```

The changes wait for a decision:

```text
$ humanitl sandbox changes
Changes of sandbox 0193… in /home/me/project (3):
  5c1d0e…  modified src/main.rs
  a03b77…  added    notes.txt
  9e41f2…  symlink  out -> /etc/shadow  [never applied: it is a symbolic link to /etc/shadow, which leaves the project]
--- a/src/main.rs
+++ b/src/main.rs
@@ -1,3 +1,3 @@
…
$ humanitl sandbox apply 5c1d0e…
Apply 1 change(s) to /home/me/project and discard 2 other(s)? [y/N] y
applied: sandbox 0193…
  applied    src/main.rs
  discarded  notes.txt
  discarded  out
```

`apply` without ids takes all changes, `discard` drops them all; both ask
first (`--yes` for scripts). Nothing is written when one chosen change cannot
be applied as it is: a file you changed in the project since the start is a
conflict and needs `--overwrite`, and a symbolic link out of the project, a
device, a FIFO or a socket is never written. setuid and setgid bits are
dropped. A new session with a working copy waits until the changes of the last one are
applied or discarded (`SANDBOX_030`); a session whose layer grows over its cap in
RAM is stopped on Linux (`SANDBOX_032`); this holds for the default `auto` as well, so
a session with changes still waiting asks for `humanitl sandbox changes` first or
for `--direct`. A session with a working copy that changed nothing leaves nothing waiting. `humanitl sandbox run --disposable` keeps no layer after it
ends: it lists the changes and drops them. For that reason `sandbox run`
treats the default `auto` as direct and uses a working copy only with
`--disposable` or an explicit `sandbox.mode = "disposable"` (`--direct`
overrides the latter); its callers, the escape suite and the demos, read
their results from `/work`.

### Choosing the sandbox backend

On Linux there are three sandbox backends, bubblewrap (`bwrap`), rootless
Podman (`podman`) and, on x86-64, the isolation level "Own kernel" in a micro-VM (`qemu`);
on macOS there is Seatbelt (`seatbelt`). Which one starts is
`sandbox.backend`, by default `auto`: bubblewrap on Linux, Seatbelt on
macOS. Podman and `qemu` run only when you choose them, in `config.toml`, in
a profile, with `HUMANITL_SANDBOX__BACKEND` or for one start with
`--backend podman` or `--backend qemu`; a profile in the repository cannot choose the
backend, only require one. `--backend` and
`--podman-runtime` act on `humanitl run`, which sends them to the background service with
the start, and on `humanitl sandbox run`, `sandbox argv` and `sandbox check`,
which plan in the process of the command. A choice from the environment of
the command travels to the background service the same way, so a background service running as a user
unit without these variables does not start its own backend instead.

```text
$ humanitl sandbox backends
Kernel policy
  The macOS kernel limits what the agent may read, write and reach, but the agent runs on your kernel and your real paths.
  no backend of this level on this kind of system

Namespaces (shared kernel)
  The agent gets its own view of the files and no network of its own, but shares your computer's kernel.
  BACKEND  AVAILABLE  SELECTED
  bwrap    yes        *
  podman   yes
    crun   yes        *

Own kernel
  The agent runs on its own kernel in a micro-VM; this costs extra packages, more memory and a longer start.
  BACKEND  AVAILABLE  SELECTED
  qemu     yes
```

`humanitl sandbox backends` asks the background service (`SandboxBackends`) and starts
nothing. The list is grouped by isolation level, from the weakest to the
strongest; each group is headed by the name of its level and the one
sentence of the glossary that says what it protects against and what it
costs (#156). Under it each row names a backend of that level, whether a
start with it would pass, and with `*` the one `sandbox.backend` chooses.
Under Podman the indented rows are its runtimes, with `*` at the one
`sandbox.podman.runtime` chooses. Below the table of a level stands, for every backend
and runtime that is not available, the finding that stops it with its fix:
a missing or too old program (`SANDBOX_034`, `SANDBOX_037`), missing
subordinate IDs (`SANDBOX_039`), the first missing prerequisite of the kernel
level (`SANDBOX_045`), a level below the floor (`SANDBOX_035`). The floor
`sandbox.min_isolation` goes to `stderr` as a note. With `--json` the list is one value with the same fields, and
`levels` names each level with its `name` and its `level_sentence`.

The isolation levels:

- `namespaces`: bubblewrap, and Podman with the runtime `crun`. Linux
  namespaces and the shim's seccomp filter over the shared host kernel; both
  carry the same three guarantees, checked by the same shim
  ([`SECURITY.md` section 13](SECURITY.md#13-linux-podman)).
- `policy`: Seatbelt on macOS, where the kernel holds the process to a
  profile ([`SECURITY.md` section 12](SECURITY.md#12-macos-seatbelt-instead-of-bubblewrap)).
- `kernel`: the backend `qemu`, a guest kernel of its own in a micro-VM,
  on Linux on x86-64 (ADR-0021), admitted since HUM-449. The three
  guarantees are carried on the host, so they hold with root in the guest;
  the escape suite runs against it with root in the guest in the CI job
  `escape-tests-qemu`
  ([`SECURITY.md` section 14](SECURITY.md#14-linux-qemu-micro-vm-own-kernel)).
  It needs `/dev/kvm` readable and writable for you, the programs of the
  packages `qemu-system-x86`, `virtiofsd` and `vhost-device-vsock`,
  bubblewrap with `--bind-fd` and `--size`, and a readable guest kernel with
  virtiofs built in together with its module directory (by default the
  host's own kernel, otherwise `sandbox.qemu.kernel` and
  `sandbox.qemu.modules`).

A chosen backend is never replaced by another one. If it is missing on this
system, the start ends with `SANDBOX_034`; if a prerequisite of the kernel
level is missing, with `SANDBOX_045`; if its level lies below
`sandbox.min_isolation`, with `SANDBOX_035`; if the sandbox profile requires
another backend, with `SANDBOX_036`. `humanitl doctor --probe` starts an
empty sandbox under every admitted, available backend and checks its five
`CHECK` lines.

**The floor.** `sandbox.min_isolation` (`policy`, `namespaces` or `kernel`) is
the weakest level a session may start with. Across all layers the strictest
value applies: a profile in the repository may raise it, and nothing lowers it below what
another layer asks for. `--sandbox-min-isolation kernel` on `humanitl run`,
`humanitl go`, `humanitl sandbox run`, `sandbox argv` or `sandbox check` raises
it for that one call, and so do `HUMANITL_SANDBOX__MIN_ISOLATION` and a file
named by `--config`. `humanitl run` and `humanitl go` send the background service the
strictest of these with the start, never the weaker value of a flag beside a
stricter variable; the background service takes the strictest value of `config.toml`, the
profiles, the project settings, the company lock and the start, so
`--sandbox-min-isolation policy` never lowers a `namespaces` from
`config.toml`. A background service older than contract 1.49 does not know the floor as a
key of the session, and `humanitl run` then ends with `CLI_004` instead of
starting without it. With the floor at `kernel`, only `qemu` starts; any other
backend ends with `SANDBOX_035` instead of running below it. `humanitl sandbox
plan` sends the same values with the preview and the background service resolves them
over the saved project settings of the folder, so preview and start show the
same floor; a background service older than contract 1.55 sees only the backend of these
values (`Plan.backend`), and a preview with any other ends with `CLI_004`
instead of showing a plan the start would not get. `humanitl sessions` sends
none of them.
`humanitl projects proposal` and `humanitl sandbox image pull` send the same
values too (HUM-567): the proposal is then the start with them, and the pull
goes to the backend that start would take. Both, like `Sandbox(Argv)`, resolve
over the saved project settings of the folder; the pull sends the folder in which
`humanitl run` of the same call would start. A folder the start refuses stops
the pull with the same `SANDBOX_006`, unless it is only the current directory
(the home directory itself, for example): then it chooses no project, and the
pull goes to the configured folder as before. The values to save in the
proposal (`StartProposal.choice`) stay those without the session values; they
apply to a run, not to the project. Against a background service older than contract 1.57
the proposal is computed without these values and the command says so in a
warning (`CLI_004`) that names them, and the pull ends with `CLI_004` when the
saved choice of the folder sets a `sandbox.*` key, which such a background service would
not see; it still sends the folder, so its profile in the repository applies, unless the
folder is only a current directory the start refuses; a pull with a floor or a Podman runtime ends with
`CLI_004` against a background service older than 1.55, instead of pulling for another
backend than the start takes.

**What `humanitl doctor` says about the isolation level "Own kernel".** In the group of the
isolation level "Own kernel" the doctor gives one line per prerequisite: `kvm` (`/dev/kvm`),
`emulator`, `file_daemon`, `vsock_device`, `bubblewrap` (with `--bind-fd`
and `--size`),
`kernel` (the guest kernel's image), `virtio_fs` (virtiofs built in) and
`modules` (its module directory). Each missing one carries `SANDBOX_045` with
the fix that names its package or setting, so all that is missing shows at
once. A line that needs another one never repeats that line's finding:
without a kernel image there is no configuration beside it to read, so
`virtio_fs` is then `not measured` (`DOCTOR_012`), names the kernel image it
needs and says to fix the line `kernel` first.
Its lines turn red only when `sandbox.backend` chooses `qemu`;
otherwise what it lacks stops no start and is at most a warning.

### An image as the root of the sandbox

Under the container engine backend the root of the sandbox can be an image
instead of the host's `/usr` and `/etc` (`sandbox.podman.rootfs = "image"`,
HUM-439), for an agent and its tools that come preinstalled. The image is
always named with its digest in `sandbox.podman.image`
(`registry/name@sha256:` and 64 hex digits). No start ever pulls it: before
every start the background service asks the engine for exactly that digest, and a missing
image, or another digest under the same name, refuses the start with
`SANDBOX_043`. Pulling is a step of its own:

```text
$ humanitl sandbox image pull docker.io/library/debian@sha256:7378…
Pulling downloads the image from the registry its name names, directly over the network of the daemon: not through the Humanitl proxy, without its rules and its record, and without the proxy variables of this shell. Only the digest decides which image is accepted.
Pull docker.io/library/debian@sha256:7378…? [y/N] y
pulled docker.io/library/debian@sha256:7378…
  digest  sha256:7378…
  id      …
```

Without a reference the configured image is pulled. The note goes to
`stderr` every time, also with `--yes`. `Ctrl+C` during the pull cancels it
(HUM-457): the command asks the background service to cancel exactly its own pull, the
background service kills the process group of the pull (the container engine and every
process it started for the pull), and the command exits with 130. If
processes of the pull still ran after the kill, a warning says how many.
Nothing is started, and the image is not there yet. If the pull had just
finished on its own, its result stands and is shown. The boundary is the
process group: a process that leaves it with `setsid`, such as the pause
process the engine shares between all its commands without root, is not
part of the pull and is not ended. A name without a registry is refused
(`CONFIG_003`), in the command and in the configuration. The pull uses the
backend of the configuration file (`sandbox.backend`); the `--backend` of a
single start does not apply to it. The project folder, the door, the CA, the shim and the files
of the session still come from the host, never from the image; the mounts of
the sandbox profile under `mounts.ro` do not apply in an image. Under the
isolation level "Own kernel" nothing is pulled: the micro-VM takes no image, and the pull is
refused with `SANDBOX_034` (with `SANDBOX_045` while a prerequisite of the
level is missing).

Registry credentials for a pull come from one file only,
`~/.config/humanitl/podman/auth.json` (under `$XDG_CONFIG_HOME` when it is
set), in the format `podman login` writes (HUM-456). Without that file the
pull is anonymous. The engine's own credential files are never read:
not `$XDG_RUNTIME_DIR/containers/auth.json`, not
`~/.config/containers/auth.json`, not `~/.docker/config.json`, and neither
`REGISTRY_AUTH_FILE` nor `DOCKER_CONFIG` redirects the pull. The background service
checks the file and hands the engine a private copy of it for the length of
the pull, never the file itself. The file must be a regular file, not a
symbolic link, belong to you and be readable and writable by you alone
(otherwise `SANDBOX_043` with the fix `chmod 600`). It must be a JSON object
without `credHelpers` and `credsStore`, since with either the engine would
ask a helper or the keyring first; such a file is refused with
`SANDBOX_043`, naming the key, never a value. The engine still reads the
registry drop-ins in `/etc/containers/registries.conf.d` and
`~/.config/containers/registries.conf.d`; if one of their `*.conf` files sets
`credential-helpers`, or cannot be read or parsed, the pull is refused with
`SANDBOX_043`, naming the file. Move that file aside or remove the key. This
check runs just before the pull: it guards against a helper set up by
accident, not against a program of your own account, which could add a
drop-in in between but could just as well read your keyring and credential
files directly. To set it up for a registry:

```sh
mkdir -p -m 700 ~/.config/humanitl/podman
podman login --authfile ~/.config/humanitl/podman/auth.json registry.example
```

### Terminal, input and signals

Without "A shell for the agent", the agent gets **no** PTY of this terminal. Its output arrives as bytes over the background service's event
stream and goes to `stdout` and `stderr` of this process; it is filtered in the
background service, not here. The filter is an allow list: **of all control sequences
exactly one goes out, `ESC [ … m` for colour and attributes.** This discards
access to the clipboard (OSC 52), links under visible text (OSC 8), setting
the window title, every cursor movement, every erase and scroll, and the
terminal reset — each in all three notations: introduced with `ESC`, as a
single C1 byte and as its UTF-8 encoding.

In practice this means: the agent may write and colour and rewrite the line it
is currently on with `\r` and `\b`. It cannot overwrite a line that is already
there — in particular none of the three lines with which this command reports
the isolation checks. The price: a progress bar that erases to the end of the
line with `\x1b[K` leaves remnants behind. Why the rule is so strict is
explained in `docs/SECURITY.md` 3.3.

For this version that means:

- There is **no input** to the agent. A program that asks a question gets no
  answer. For line-oriented runs that is no problem, for a full-screen TUI it
  is. Whoever wants to type opens the same session again with
  `humanitl sandbox attach`; there every key goes to the agent, except the
  key `Ctrl+B d`, which keeps the session running in the background.
- A **raw mode** exists only with `--ask terminal`, and only for the keys of
  the box: the prompt needs single keys without a line ending. The terminal
  is restored on every exit — on the ordinary end, on every error path, on a
  panic and on `SIGTERM`, `SIGHUP` and `SIGINT` (then with exit `128 + n`).
  Without `--ask terminal` it is not touched at all.
- **`Ctrl+C`** ends the session (`Sandbox(Stop)`); it does not go to the agent
  as a byte. If the box is up, the first `Ctrl+C` closes it, and the request
  keeps waiting for a decision. **Pressed twice, the command itself ends** with `130`: the first
  asks the session to end, and if the agent does not listen, the second should
  not go nowhere. The same applies to `SIGTERM` and `SIGHUP` from outside —
  they end the session and the command with `128 + n`, and the terminal is
  back in normal mode afterwards.
- There is no **`Ctrl+]` menu**. The way to a request that waits for a decision is the box of
  `--ask terminal`, the application or `humanitl flows`.

### Exit codes

| Code | Meaning |
|---|---|
| The agent's | It has ended; its number is passed on. A signal becomes `128 + n`. |
| `1` | An error of the caller: a profile that does not exist, a path that is not one, `--ask terminal` with a full-screen TUI agent. |
| `2` | The background service is not reachable, or it speaks a different major version of the contract. |
| `3` | One of the three isolation guarantees does not hold. The sandbox was shut down. |
| `4` | A security violation, for example an authority mismatch. |

**Known collision:** an agent that itself ends with 2 or 3 cannot be told apart
from a background service or isolation error. Whoever must separate the two cleanly reads
`--json`: there the agent's exit code is a field of its own, and a failure is a
Diagnostic with its code.

### `--json`

With `--json`, `humanitl run` writes exactly one JSON value to `stdout` at the
end: project folder, profile, ask mode, command and `exit_code`. The agent's
output keeps going through the same `stdout`; whoever needs the JSON value
alone reads the last line. A failure is instead a line with the Diagnostic.

### One session per background service

The background service runs exactly one sandbox. A second `humanitl run` while one is
running gets `CLI_005` with the identifier and the folder of the running
session; its fix is `humanitl go --dir FOLDER` with that folder, which opens
it again (GitHub #13). Whoever wants to see it opens it again: `humanitl sandbox attach` connects this terminal to
the running session, `--read-only` only watches. Exactly one client may
write; a second one gets `TERM_001` and the hint at `--read-only`.
`Ctrl+C` goes to the session's pseudo-terminal as the byte `0x03`; the
session's first process holds that terminal as its controlling terminal, so it
interrupts the foreground program there, and a program in raw mode reads the
byte. Whoever leaves it running in the background ends only their own
stream; the session keeps running, and a later `attach` shows the
backlog.

The way out is a prefix key, as in tmux: **`Ctrl+B d`** keeps the session running in the background. The command
sends `close`, gives the terminal back and ends with `0` and the line
`The session keeps running in the background. Open it again: humanitl sandbox attach`.
Before the terminal goes into raw mode, a line on `stderr` names the key
(`Keep running in the background: Ctrl+B d, help: Ctrl+B ?`). After the prefix comes a fixed table,
the same in `humanitl sandbox attach`, `humanitl run -- CMD` at a terminal
and `humanitl go` (GitHub #10). It lives in one place in the code
(`humanitl_config::prefix::TABLE`); the help behind `?`, the `--help` of
`humanitl sandbox attach` and the description of `terminal.prefix` are made
from it:

| Key | Effect |
|---|---|
| `d` | Keep the session running in the background. |
| `,` | Settings over the agent, the screen of `humanitl settings` in the session terminal; `Esc` or `q` returns to the agent (GitHub #11, below). |
| `i` | Decisions over the agent: the requests that wait for a decision, decided with one key; `Esc` or `q` returns (GitHub #12, below). |
| `?` | This table, as a small box over the agent. |
| `Ctrl+B` or `b` | Send one `Ctrl+B` to the agent. |
| anything else | Send `Ctrl+B` and that key unchanged. |

Any key closes a box, and that key does not reach the agent. While a box,
the settings or the Decisions view stand, the agent's output waits in the command and follows
when they close, in whole chunks as the background service filtered them and at most
4 MiB; once a chunk does not fit, everything that waited is dropped, with
every later chunk, nothing is written, and the agent is asked to redraw. Pasted text (between `ESC [200~` and `ESC [201~`) is never a key:
a `Ctrl+B d` inside it reaches the agent. A paste whose end never arrives
ends after half a second without input, so the prefix key works again. Over a shell the box uses the alternate screen, so the
terminal restores the screen by itself; over a full-screen agent the box is
drawn on top and the command then asks the agent to redraw (see below).

**Settings over the agent (GitHub #11).** The prefix and `,` (or `Ctrl+,`
under the kitty keyboard protocol) open the settings screen of
`humanitl settings` in the running session; `Esc` or `q` returns, `Ctrl+C`
as well. While the settings stand, the command reads no key for the agent:
its keyboard reader pauses, and only the settings screen reads the
terminal. Keys typed in the same read after `,`, and up to 64 already
buffered after the `Esc` that returns, are dropped and reach nobody; keys
that keep coming go to the agent again. Under the kitty keyboard protocol
with key release reporting, the release of the key that closed the view
does not reach the agent either. The agent keeps running; its output
waits as above. The footer says so and shows the background service's latest notice on
the session terminal, for example a request that is waiting for
you. Opening `config.toml` in the editor and restarting the background service are not
offered inside a session; the row says to use `humanitl settings` in another
terminal for that.

Over an agent on the ordinary screen (a shell, for example) the settings
use the alternate screen. Over an agent that is itself on the alternate
screen (a full-screen program) they draw on top without switching a second time,
because leaving would otherwise leave the agent's screen too, and clear
what they drew when they close. On return the command leaves its own
screen, writes the waiting output (or, after an overflow, none), restores
bracketed paste and the cursor to what the agent had set, and then asks the
agent to redraw: through the `Terminal` RPC a resize to one row less and,
100 ms later, back to the real size, once per return. A resize to the same
size would not reach the agent, because the kernel raises `SIGWINCH` only
when the size changes, and the background service passes on at most one size per 50 ms.
If the session reads no input at that moment, the request waits until there
is room and never holds up the command, so `Ctrl+B d` keeps working. A
resize of the terminal during the settings reaches the agent at the latest
with the return, at the real size.

An agent that does not redraw on a resize keeps a remnant of the view until
it draws again; `Ctrl+L` in the agent redraws most of them. A `--read-only`
connection may not resize the session, so it cannot ask for a redraw at all.
Over an agent on the alternate screen it therefore does not open the
settings and only rings the bell (`BEL`); use `humanitl settings` in another
terminal there. Over an agent on the ordinary screen the own alternate
screen keeps the picture, so the settings open as usual.

**Decisions over the agent (GitHub #12).** The prefix and `i` open the
requests that wait for a decision in the running session, by the same rules as the settings:
the keyboard reader pauses, no key reaches the agent, its output waits in
whole chunks, and on return the agent is asked to redraw. `Esc` or `q`
returns, `Ctrl+C` as well. The top half lists every request that waits for a decision with
method, time left until its deadline, time waited, size, number of findings
and host with path; the bottom half shows the selected one with the head of
the `--ask terminal` box (request, origin, size, first finding, catalog) and
the start of its body. Host, path, method, findings and body are the agent's
text: they pass through the same sanitising as the box (no control
characters, no line breaks, everything outside ASCII as `?`).

The list comes from the background service alone: `ListFlows` when the view opens and
then the event stream (`Subscribe`). A request decided elsewhere, in the app
or in another terminal, or whose deadline ran out, disappears; one whose
deadline has passed shows `expired` until the background service removes it. Your own
decision also removes a row only once the background service reports it.

Keys: `↑`/`↓` (or `k`/`j`) choose, `a` allows the selected request once,
`b` blocks it, and `r` builds a rule in two steps as in `--ask terminal`
(target `1` to `4`, duration `1` to `3`), shown as one sentence and sent
only after `Enter`; any other key drops it. Nothing more is offered, as in
the app. Every decision goes as `Decide` for exactly the selected request,
never for a position in the list. Nothing is ever selected by itself: not
the first request when the view opens, not one that arrives while nothing
is selected, and after the selected request disappears nothing is selected
until you press an arrow key. An `a` typed in the same instant thus never
hits a request you have not chosen. A refusal of the background service stands in the
footer with its reason.

The targets and the sentence before `Enter` say how far a rule reaches, in
`--ask terminal` too: a rule never names a scheme, a port or an upgrade, so
it holds for `http`, `https`, `ws` and `wss` and every port, but never for a
WebSocket upgrade (the menu says so once below the targets); the path is compared without its query,
so target `1` holds for every query (`/pay?dry_run=1` also allows
`/pay?dry_run=0`); without a method it holds for every method; and an apex
rule (`**.example.com`) includes the apex itself. The sentence reads, for
example, `rule: allow host: h, path: /pay with any query, any method, http,
https, ws or wss, any port, not a WebSocket upgrade - this session`.

A key that decides (`a`, `b`, `r`, and every key of a rule) first compares
the terminal's size with that of the last frame. If the terminal changed
size and the key came before the resize event, the key does nothing, the
footer says so, and the next frame in the new size counts again.

Below 60 × 12 the view shows only `Terminal too small`, and no key but
`Esc`, `q` and `Ctrl+C` does anything. A question of the rule (the menu of
targets or durations, the sentence before `Enter`) is drawn first and
wrapped; its keys work only once all of its lines were on the screen,
otherwise the view asks to enlarge the terminal.

A `--read-only` connection shows the Decisions view for reading: `a`, `b` and `r`
send nothing, and the footer says to decide in the writing terminal, in the
app or with `humanitl run --ask terminal`. Over an agent on the alternate
screen it does not open at all and rings the bell, as with the settings.
`--ask terminal` stays refused in `humanitl go` (`CLI_002`): the Decisions view
is an additional way next to `--ask ui`, not its replacement.

**A new hold rings the bell (GitHub #12).** The command writes no text into
the agent's terminal when a request waits for a decision: the background service's notice line stands
only in the footer of an open view. When the output is a file or a pipe, it
is a transcript and not the agent's screen; there the line still stands
between the bytes, in a line of its own. At a terminal the command rings the terminal bell, one
`BEL` byte, through the same writer as the agent's output and only between
two whole chunks of it, so it never lands inside an escape sequence, and
after a chunk that ended inside a UTF-8 character it waits behind the chunk
that completes it; at most one per second, counted from when the bell
actually rang. While a view stands (help, settings, Decisions), nothing
rings: the Decisions view shows the request itself. The bell rings only when the
output is a terminal; `terminal.bell_on_hold = false` turns it off. The app
and the system notification report the request as before.

**The status line in the last row (GitHub #147, ADR-0026 point 2).** Next to
its subscription for the bell, the command subscribes to `Sessions{follow:
true}` and draws the status line of `humanitl sessions watch` (fields, short
forms and widths as described under [`humanitl sessions`](#humanitl-sessions))
for its own session. `terminal.status_line` chooses how:

| Value | What the terminal shows |
|---|---|
| `row` (default) | The session gets one row less than the terminal has, through the resize of the `Terminal` RPC, once when it opens and again only when the terminal really changes size. A scrolling region over the agent's rows (`CSI 1 ; rows-1 r`) keeps its output out of the last row, and the command writes the line there with the cursor saved and restored. |
| `plain` | No reserved row, no cursor movement, no colour. One status line on `stdout` before the session gets the screen and one after `Ctrl+B d`; a decision deadline that passed in between follows in its own line when the status line does not name it. These lines are the result `plain` asks for, so `-q` keeps them; `--json` drops them. |
| `off` | Nothing but the bell of `terminal.bell_on_hold`. |

A `--read-only` connection may not resize the session and behaves as
`plain`. When the output is a file or a pipe, there is no line at all.

The row is redrawn only between two whole chunks of the agent's output,
through the same writer as the chunk and the bell, never inside an escape
sequence or a UTF-8 character: when a snapshot changes the line, once a
second while the countdown of a decision deadline changes it, and after a
chunk that may have reached the last row. Such a chunk resets or sets the
scrolling region (`CSI r`, also the agent's own region, which is kept when
it lies within the agent's rows and otherwise ends above the row; a
sequence too long to evaluate that ends in `r` counts as a region to the
end of the screen), resets the terminal (`ESC c`, or the soft reset
`CSI ! p`), switches the screen (`CSI ? 1049 h` or `l`), clears it
(`CSI J`, `ESC # 8`) or places the cursor below the agent's last row
(`CSI H`, `CSI f`, `CSI d`); after it the command sets the region again and
redraws the row. The row is written with the cursor saved (`ESC 7`), origin
mode off, the ASCII character set selected, and the cursor restored
(`ESC 8`), which brings back the agent's own origin mode, character set and
colours. While a view of the prefix key stands, the row waits; when the view
closes, region and row come back together with the agent's redraw. After a
resize the command sets the region and draws the row for the new size, and
when the terminal grew it empties the row's old line, which now belongs to
the agent.
Nothing of the row reaches the session, the recording or the output filter:
it is the command's own output to its own terminal, its text comes from the
background service's status with every control character removed, and it
switches none of the terminal modes the agent set.

A terminal narrower than 20 columns or lower than 5 rows gets no row, and
the command says so once when it opens the session: `The terminal is too
small for the status line; humanitl sessions watch shows it elsewhere.` A
background service without the status RPC (`sessions.status` missing in
`Info.capabilities`) gets the behaviour from before, without a row and
without a notice. When the command leaves the terminal (`Ctrl+B d`, the end
of the session, a signal, a panic), it resets the scrolling region to the
whole screen and empties the last row, so the shell gets the full terminal
back. Only when the terminal is gone (a closed window) is nothing written;
a `SIGHUP` sent to a terminal that is still there cleans up like any other
end.

**Known limit: a saved cursor of the agent.** A terminal has one slot for
a saved cursor, and the row needs it (`ESC 7`, `ESC 8`). While the agent
has saved its cursor (`ESC 7` or `CSI s`) and not yet restored it (`ESC 8`,
`CSI u`, a switch through `CSI ? 1049`, a reset), the command neither draws
the row nor repairs the region, for as long as that takes: a row that is a
few seconds old is harmless, a cursor of the agent that lands in the wrong
place is not. An agent that saves its cursor and never restores it keeps
the row at its last state until it does.

Two cases stay visible until the next redraw of the row. An agent that
resets the region and scrolls within the same chunk moves the row up by a
line before the command repairs it after the chunk. An agent that reaches
the last row in another way than by an absolute position (for example a
relative cursor move past its last row) writes into it; the command does
not see this and redraws the row only with the next change of the line. The owner's walkthrough
checks each shipped agent for both (ADR-0026, Consequences).

**Collision with tmux and readline.** A tmux inside the sandbox has the same
prefix, and in shells and readline `Ctrl+B` means one character back. Both
get their key by pressing `Ctrl+B` twice (or `Ctrl+B b`).

The prefix may arrive in one read and the key in the next; it waits for the
next key without a timeout. `--prefix SPEC` (the old name `--detach-keys`
still works) chooses another prefix for one call (`ctrl-a` to `ctrl-z`,
`ctrl-\`, `ctrl-]`, `ctrl-^`, `ctrl-_`), and `--prefix none` turns the prefix
key off, so every byte goes to the agent. `terminal.prefix` in `config.toml`
sets the default (the old name `terminal.detach_prefix` still works, with a
notice when the config is loaded); the profile of a project folder may not
set it. `ctrl-[` is refused because every arrow key starts with that byte,
and `ctrl-h`, `ctrl-i`, `ctrl-j` and `ctrl-m` because Backspace, Tab and
Enter send the same bytes. `ctrl-c` and `ctrl-d` are allowed, but then that
key reaches the agent only as the prefix pressed twice. With a different
prefix, its own letter takes the place of `b` (`Ctrl+] ]`); a letter that is
a key of the table (`ctrl-d`, `ctrl-i` is refused anyway) acts as the table
says.

**The default changed from `Ctrl+A` to `Ctrl+B`.** Whoever had not set a
value gets one line on `stderr` the first time a session is opened at a terminal after the
change: `The prefix key is now Ctrl+B (was Ctrl+A). Keep the old one:
humanitl config set terminal.prefix ctrl-a`. It is shown once per user and
remembered in the data folder (`prefix-notice-shown`), never in the project.
An explicitly set `ctrl-a`, under either name, stays as it is.

**`Ctrl+,` directly.** Most terminals send nothing of their own for
`Ctrl+,`. When the agent has switched on the kitty keyboard protocol
(`CSI > flags u` in its output, switched off again with `CSI < u`), the
terminal sends it as `CSI 44 ; 5 u`, and the command opens the settings
without the prefix. The command reads this state from the agent's output and
never switches the protocol on itself; `terminal.direct_keys = false` sends
the sequence on to the agent. Under the protocol the prefix itself arrives as
`CSI 98 ; 5 u` and works the same. When the command leaves the terminal, it
takes back the protocol flags the agent left switched on, so the shell after
leaving the session gets ordinary keys again.

If the session does not read its input, at most 1 MiB of typed or pasted
text waits in the command; more is dropped, and `Ctrl+B d` still works.
After the key, the command waits at most two seconds for the background service before
it gives the terminal back.

`--read-only` uses the same prefix key. It reads the keyboard only for that
and sends nothing up; at a terminal it uses raw mode for it, and `Ctrl+C`
leaves the session running as well. With `--prefix none` it leaves the terminal alone.
The terminal of the application is not affected: there, closing the pane
leaves the session running in the background.

## `humanitl go`

```sh
humanitl go [AGENT] [--dir PATH] [--disposable|--rw|--ro] [--kernel] [--yes]
            [--backend NAME] [--profile NAME] [-- CMD...]
```

One command from the shell to the agent's prompt (HUM-496, #8). The ordinary
start is `humanitl go claude`: the agent is a word, an adapter id as
`humanitl agents status` lists them (`opencode`, `pi`, `claude`, `codex`,
`agy`), and its program comes from this computer or is installed in isolation, as the
project settings say (`agents.<id>.source`, #15), otherwise as
`agents.<id>.source` and `agents.source` in the configuration say; a start
never falls back to the other source. The first-start screen offers the
source as its own field. A source set anywhere (configuration, environment,
project settings) stays as it is; only an unset one is preselected where the
agent is ready, installed in isolation for an agent that is installed only that way. A company lock
of the source shows it read-only. An unknown word is `CLI_004` with the list. A folder of
the same name is never the agent's folder; the project folder is the current
directory or `--dir PATH` (`SANDBOX_006` if it is not a folder, `CLI_004`
beside `--work`). The folder stored in `config.toml` does not apply to `go`.

A known project starts with its project settings (`humanitl projects show`), a
new one first shows the first-start screen with the start proposal
(`humanitl projects proposal`; see
[The first start in a new folder](#the-first-start-in-a-new-folder)).
Everything else is a switch for this start only; none of them changes the
stored project settings:

| Switch | For this start |
|---|---|
| `AGENT` | the agent, above the project settings (`agent.adapter`, contract 1.61) |
| `--disposable` | the folder as a working copy (`sandbox.mode = "disposable"`, `rw`) |
| `--rw` | the agent writes the folder directly (`direct`, `rw`) |
| `--ro` | the agent only reads the folder (`direct`, `ro`) |
| `--kernel` | `sandbox.min_isolation = "kernel"`; without the isolation level "Own kernel" its finding, never a weaker level |

At most one of `--disposable`, `--rw` and `--ro`. A configuration flag that
contradicts the word or a folder switch (`--agent-adapter pi go claude`,
`--sandbox-mode disposable go --rw`) is `CLI_004`; nothing starts. With an
agent word the background service starts that adapter with its own start (key, shared
loopback). Whenever a higher layer picks the adapter than the one
`agent.command` comes from (the word of this start, or the project settings
over `config.toml` or a profile), the background service ignores that command, which
belonged to the agent of its own layer, and runs the adapter's default
program; a command from the adapter's own layer stays, and a company lock
that locks `agent.command` always applies. The words after `--` are the agent's
arguments (`humanitl go claude -- --resume`). Without a word,
`-- CMD` replaces the agent. A company lock of `agent.adapter` wins
over the word: the company level is the topmost layer of the resolution, and the
session starts the locked agent. A background service before contract 1.61 does not take
the agent of a start; `go`, `sandbox plan`, `sandbox image pull` and
`projects proposal` then say `CLI_004` with the version before they send
anything. Resolving the profile, the start, the three
guarantees and the signals are the same code as for `run`, and every
capability behind it is the `Sandbox` RPC (ADR-018). What `go` adds:

1. **This terminal goes to the agent** as soon as the session runs, also
   without `-- CMD`, so with the agent from the configuration: you land in its
   terminal as after starting it natively. The prefix key of
   `humanitl sandbox attach` works with its table (`terminal.prefix`,
   `Ctrl+B d` keeps it running in the background, `Ctrl+B ?` shows the table);
   after that the session keeps running and nothing is asked.
2. **A boot animation**: while the session starts, the fist of the logo turns
   in brand yellow, at least one second and never longer than the start
   itself. It is drawn on `stderr` in the alternate screen and leaves the
   scrollback as it was; the lines of the start (the server, the three
   guarantees) follow after it. It appears only when `stdout` and `stderr`
   are a terminal and `--json` is absent, without colour under `NO_COLOR`,
   and `terminal.splash = false` turns it off. A failed start ends it at once,
   and `Ctrl+C` ends it before the session is stopped.
3. **At the end the question** what to do with the changes that wait in the
   working copy: the list as `humanitl sandbox changes --stat` shows it,
   then `[a]pply all`, `[d]iscard all`, `[v]iew the diffs`, or keep them for
   later. Only `a` and `d` touch the project folder; any other answer leaves
   the changes waiting for `humanitl sandbox changes|apply|discard`. A
   refused apply (a conflict, for example) is shown as its diagnostic, and
   the exit code stays the agent's.
4. **Closing the terminal keeps the session running in the background** (GitHub #13). When the terminal of
   `humanitl go` closes (`SIGHUP`: a closed window, a lost SSH connection),
   the command ends and the session keeps running in the background service, as after
   `Ctrl+B d`. `terminal.on_close = "stop"` (closed to profiles in the repository)
   stops it instead, as before, for a session this `go` started; `SIGTERM` always stops it, and
   `humanitl run` always stops its session when its terminal closes. After
   `SIGHUP` the command writes nothing more, since the terminal is gone.
   Requests the session holds meanwhile wait for a decision in the app, in
   the Decisions view of a terminal that opens the session again, or under `humanitl intercept`, or until
   `hold.timeout_secs` blocks them. `humanitl sessions` shows a session that
   runs without a terminal, the start window of the app marks it under
   "Running".
5. **A second `go` in the same folder opens the running session again**
   instead of starting: one line `Opened the running session in NAME again`,
   no animation, then the same terminal, prefix key and signals as the first.
   It opens exactly the sandbox the background service named for the folder; if
   another session runs by then, it refuses with `IPC_006`. The agent word, the
   words after `--`, `--disposable`, `--rw`, `--ro` and `--kernel` do not
   apply to a running session, and a line says so. A second `go` never
   stops the session, because it did not start it: closing its terminal,
   `SIGTERM` and `SIGINT` only leave it running in the background, whatever `terminal.on_close` says.
   The session ends where it was started, in the app through the confirmed
   stop. This needs a background service from contract 1.62; an older one gets the start
   and answers `CLI_005`.
   In another folder the start is refused with `CLI_005`, whose fix is
   `humanitl go --dir FOLDER` of the running session;
   `humanitl sandbox attach` works from anywhere. When changes of a session with a working copy that ended
   without an open terminal still wait in a folder, the next `go` there asks
   about them first, with the question of point 3.

```sh
$ humanitl go                       # the agent of the project settings
$ humanitl go claude                # Claude Code in this folder
$ humanitl go codex --ro --dir ../x # Codex reading another folder
$ humanitl go claude -- --resume    # an argument for the agent
$ humanitl go -- bash               # a shell instead of the agent
```

Without a terminal on `stdin`, or with `--json`, `humanitl go` behaves like
`humanitl run`: it reads along, shows no animation, asks nothing and does
not open a running session again (the background service answers `CLI_005`). With
`--disposable`, where the system cannot keep the project folder untouched, the
start refuses, as with `run --disposable`.

With `--ask terminal`, from the flag or from `hold.ask_mode`, `humanitl go`
refuses with `CLI_002` before it starts anything: in `go` this terminal
belongs to the agent. Decide in the app with `--ask ui`, or answer in the
terminal with `humanitl run --ask terminal`. Ctrl+C at the closing question
keeps the changes waiting and ends with the usual signal code.

### The first start in a new folder

In a folder the background service's project register does not know, `humanitl go`
shows one screen before anything starts (GitHub #9, ADR-0024 point 3). The
screen is the background service's start proposal (`Projects.proposal`), the same one
the app shows under "New project…": the folder's name, one line with the
defaults, and the focus on "Start". Nothing has to be chosen.

| Key | Effect |
|---|---|
| `Enter`, `Space` | On "Start": save the shown choice for this folder and start. On a field: choose the option, nothing more. |
| `a` | Open "Customize…" with every field of the proposal, or close it again. |
| `↑`/`↓` (`k`/`j`, `Tab`) | Move between "Start" and the fields. |
| `←`/`→` (`h`/`l`) | Move between the options of a field. |
| `r` | Ask the background service again after a refresh failed. |
| `Esc`, `q`, `Ctrl+C` | Cancel: nothing is saved, nothing starts, exit 130. |

The fields are the agent with the source of its program (this computer or installed in isolation),
the folder mode, the isolation, the ask mode ("Questions"), the model
server and the profile. An option the background service calls unavailable stays
visible with its reason; a value your company locks is read-only with
the company lock named. Every change asks the background service again, and only its latest
answer counts: "Start" waits for it. A failed refresh shows the finding and
waits for `r`.

"Start" saves the choice through `Projects.save_choice` as the project
settings of this folder, a layer on the host that neither a clone nor the
agent can write (`docs/SECURITY.md`, "The project settings"). The next `go`
here shows no screen and starts with it; `humanitl settings --project .`
changes it, and `humanitl projects forget .` drops it. Keys typed while it
was being saved are discarded before the start, so a second `Enter` neither
answers the question about cloud inference nor reaches the agent.

Without a terminal on `stdin` and `stdout`, with `--yes` or `--json`, or
when the screen cannot be drawn (`TERM_003`, a terminal too small or
without `TERM`), there is no screen: the defaults are saved, and one line on
`stderr` names them, for example `[humanitl] first start in shop, defaults
saved: …. Change them with humanitl settings --project /home/u/shop`. A
proposal the background service cannot make stops the command with its finding; only a
background service before contract 1.59 starts as before, without saving anything.

## `humanitl doctor`

```
humanitl doctor [--json] [--probe-llm]
```

Checks the machine and prints one line per precondition, with `ok`, `warn`
or `fail`. This is the command for the question "why doesn't this run here?". <!-- terms: keep: "run" is the verb here -->

### The eleven lines

| Identifier | What it checks | `fail` if |
|---|---|---|
| `bwrap` | `bwrap` is in the `PATH` and is at least 0.8 | it is missing or older |
| `userns` | `bwrap --unshare-user` opens a namespace | it does not work or hangs longer than two seconds |
| `seccomp` | `/proc/self/status` has a field `Seccomp`, the kernel is at least 5.4 | the field is missing (kernel without `CONFIG_SECCOMP`) |
| `runtime_dir` | `$XDG_RUNTIME_DIR` is set, is a directory, belongs to us and has exactly 0700 | one of these does not hold — including a mode that is too narrow, such as 0500 or 0600, in which the background service can neither change into it nor create the socket |
| `systemd_user` | `systemctl --user is-system-running` ends with 0 and says `running` | never; without systemd you start `humanitld` by hand |
| `daemon` | the background service answers and speaks the same major version of the contract | the major version differs |
| `agent` | the agent's command is in the `PATH` and names its version | never; the path in the sandbox can be a different one |
| `llm` | the endpoint from `llm.endpoint` answers | never |
| `tray` | `libayatana-appindicator3` or `libappindicator3` lies in a directory of the loader; under GNOME also the AppIndicator extension | never |
| `renderer` | Impeller gets along with the driver: a loaded NVIDIA module under Wayland is the known black screen | never |
| `disk_space` | at least 1 GiB is free in the data directory | never |

The first four are the preconditions of the sandbox; without them nothing
starts. The line `daemon` also becomes `fail` when the background service speaks a
different major version of the contract — then neither side understands the
other's messages. Everything else is a warning: it runs, just not as
comfortably.

### The lines on macOS

The identifiers stay the same, so `--json` reads alike on both systems. What is measured differs
(HUM-372):

| Identifier | On macOS it checks | `fail` if |
|---|---|---|
| `bwrap` | `/usr/bin/sandbox-exec` is executable; the sandbox is Seatbelt | it is missing |
| `userns` | nothing: `ok` with "not needed on macOS"; the setup screen hides the line | never |
| `seccomp` | nothing: `ok` with "not needed on macOS", the Seatbelt profile takes its place; the setup screen hides the line | never |
| `runtime_dir` | `~/Library/Application Support/Humanitl/run`, or `$XDG_RUNTIME_DIR` if it is set, belongs to us and has exactly 0700; a missing directory is `ok`, the background service creates it | one of these does not hold |
| `systemd_user` | `~/Library/LaunchAgents/dev.humanitl.humanitld.plist` exists | never; without it you start `humanitld` by hand |
| `tray` | nothing: `ok` with "not needed on macOS", there is no tray there yet (HUM-329) | never |
| `renderer` | nothing: `ok` with "not needed on macOS", Flutter renders with Metal | never |

`daemon`, `agent`, `llm` and `disk_space` are the same as on Linux. The command line lies in the
app and not on `PATH`:
`/Applications/Humanitl.app/Contents/MacOS/bin/humanitl doctor`.

### The line `agent_install`

Beside these, the line `agent_install` says whether the programs of this computer are there that
installing an agent in isolation needs (`humanitl agents install`): `curl`, `tar` with `gzip` or
`unzip`, and `sha256sum`, or `npm` and `node` for an agent its vendor ships as an npm package,
looked up in the search path of the sandbox over the folders of this computer the sandbox sees,
and `gpg` where a vendor signs. A missing one carries `AGENT_021`, names only the agents whose
installation needs it, and, where `/etc/os-release` names the system, carries the install command
of its package manager. The line is `warn` only where a chosen agent needs the program: the default
agent, the last used one or one with its own `agents.<id>.source`, which is to come from the
isolated installation and is not installed there yet. For every other agent it is `ok` with the
finding as a notice. Where
the sandbox starts from an image and not from the folders of this computer, the programs an install
needs are the image's: the line is then `warn` with `DOCTOR_012` and "not measured", and only a
missing `gpg` is named, because the background service starts it on this computer. The line is
never `fail`: no session needs these programs. On macOS it is `ok` with "not needed on macOS",
because agents are not installed in isolation there yet.

### What a line means

Every line that is not `ok` carries a `Diagnostic` with code, reason and
suggestion; the blocks stand below the table, one per line and not just for
the first. The codes are `DOCTOR_001` to `DOCTOR_013`
(`docs/DIAGNOSTICS.md`).

An `ok` line can carry a notice: a `Diagnostic` with severity `info` for
something that needs nothing from you, for example an agent nobody chose that
is not installed in isolation, or the own provider of the default agent in the
line `inference`. The table marks such a line `[info]`, and `--json` shows it
with its `diagnostic`, while the `status` stays `ok` and the exit code does not
change.

**`ok` means looked at and in order, never "I could not look".**
A check that could not be carried out — a file that does not exist on this
kernel, a program that does not answer — is `warn` with `DOCTOR_012`; its
evidence starts with `not measured:`, and its suggestion is the command the
doctor tried, so that a human can look for themselves.

### The language model's endpoint is contacted only on request

`humanitl doctor` does not open a single connection on its own. The line
`llm` therefore carries `DOCTOR_013` without further options — "not
contacted" — and as its suggestion the command that would do it. Without
`llm.endpoint` there is nothing to contact: the line is `ok` when the default
agent sends its inference to its own provider, and `warn` with `DOCTOR_008`
when it needs a model server; `--probe-llm` leaves it as it is.

With `--probe-llm` it is measured. Beforehand a line on `stderr` says where it
goes and what is sent, **before** the connection is opened; it can be switched
off neither with `--json` nor with `-q`, because it belongs to the action and
not to the output. The measurement goes through the RPC `ProbeLlm` in the
background service (`GET` on the endpoint's model list, for an Ollama without a path
prefix first on `/api/tags`; no credentials, no redirects); without a running
background service there is no probe, and the line stays honestly unmeasured. A server
that wants an access key answers this keyless probe with `401` or `403`; the
line then says so, says that the doctor sends no key, and says whether one is
stored (asked through `LlmKey`, never the key itself). The fix is
`humanitl llm key set` only when none is stored; with one stored it is
`humanitl llm test <endpoint> --with-key` (HUM-283). An `llm.endpoint` in
`config.toml` that carries a quote, an angle bracket, a backslash or white
space (an older version accepted it) does not stop the background service: it counts as
not set, and the line `llm` carries the `CONFIG_003` warning with the cleaned
address as its fix. Without a model list the line names the last answer
(`no model list, last answer HTTP 404, text/html`) instead of `0 models`. The switch
is not called `--llm`: that is the alias of `--llm-endpoint` and **sets** the
address instead of checking it.

### Where the report comes from

The doctor is a capability of the background service (RPC `Doctor`, ADR-018); the setup
screen shows the same lines through the same call. If no background service is running,
the command line runs the same checks from the same crate in its own process
— a doctor that needed a running background service would be useless in exactly the case
it exists for. Which of the two sources it was is stated in the output
(`source`), because the background service's `PATH` and `$XDG_RUNTIME_DIR` are those of
its unit and not those of the terminal.

Two lines always come from the client: `daemon`, because only a client knows
whether it reaches the background service, and `llm`, because a connection would stand
behind it.

### Exit codes

| Code | Meaning |
|---|---|
| `0` | every line is `ok` or `warn` |
| `3` | at least one line is `fail`; the sandbox does not start like this |
| `1` | the configuration could not be read |

A missing background service is **not** exit 2: it is a line of the report.

### `--json`

One value on `stdout`, the keys in alphabetical order (that is how
`serde_json` writes a map), the lines in display order:

```json
{
  "checks": [
    { "evidence": "bubblewrap 0.12.0 at /usr/bin/bwrap", "id": "bwrap", "status": "ok" },
    {
      "diagnostic": {
        "code": "DOCTOR_013",
        "docs": "…/docs/DIAGNOSTICS.md#doctor_013",
        "fix": { "command": "humanitl doctor --probe-llm", "kind": "copy_command" },
        "severity": "warning",
        "title": "Language model not contacted",
        "why": "http://192.168.1.50:11434 was not contacted; …"
      },
      "evidence": "http://192.168.1.50:11434 was not contacted",
      "id": "llm",
      "status": "warn"
    }
  ],
  "source": "local",
  "status": "warn"
}
```

`source` is `daemon` or `local`, `status` the worst state in the report,
`checks` the eleven lines in display order. `diagnostic` is present exactly
when the line is not `ok`. Evidence that starts with `not measured:` is a line
without a measurement.

## `humanitl daemon install`

Writes the systemd user unit that starts the background service at every login.
It is the most invasive command of this product outside the sandbox, and
that is why what it does is described here in full.

On macOS it writes the launchd agent
`~/Library/LaunchAgents/dev.humanitl.humanitld.plist` instead; launchd starts the
background service now and at every login, and the rest of this section is about Linux. An
update on macOS replaces the app, then `humanitl daemon restart` starts the new
background service.

```
humanitl daemon install [--print] [--no-start] [--bin-dir DIR]
humanitl daemon install --refresh
```

**At most one file, in a named place.**
`$XDG_CONFIG_HOME/systemd/user/humanitld.service`, otherwise
`~/.config/systemd/user/humanitld.service`, with the permissions `0644`. No
system unit, no `sudo`, no second file, no `humanitld.socket`. Its
`ExecStart` names the `humanitld` **next to the running command line** —
never one from `PATH` and never one from a configuration value, so that at
login the same version starts as the one that wrote the unit.
`--bin-dir DIR` names a different directory instead, such as the bundle of a
package that the command line was reached through via a link. From an
AppImage (`$APPIMAGE` set), `share/humanitl/catalog/domains.yaml` and
`profiles/sandbox/default.toml` must also lie under `DIR/..`
as in the image, otherwise the command ends with `DAEMON_011`.

**With the package, nothing is written.** If
`/usr/lib/systemd/user/humanitld.service` is there, the package has placed the
units, and the command writes no file (HUM-053). It only runs what the
package does not do for you: `systemctl --user daemon-reload` and
`systemctl --user enable --now humanitld.socket` (the package reloads and
restarts what already runs, HUM-284, but never enables a service). Only the socket (HUM-164):
if a client finds no token, it opens the socket once anyway, systemd then
starts the service, and the client waits at most ten seconds for its token.
Packages without a socket unit get `humanitld.service`. The
output names the package's unit as `unit` and the word `packaged` as `action`; under `--json` the
names are in `units`. After activation, `unit` and `exec_start` contain what
systemd really loaded (`systemctl --user show -p FragmentPath,ExecStart`),
not what is in the package's file; `unit_text` is then the text of this
loaded file and `null` if it cannot be read. If under
`~/.config/systemd/user/`
the own unit of an earlier installation is still there (first line is the
marker), it would hide the package's one: the command announces it, sets it
aside together with the activation link as `humanitld.service.bak` (or
`.bak.N` if the name is taken; `set_aside` in the output), restarts the service
and puts both back if that fails (HUM-211). It is set aside only when
activation also happens: under `--print`, `--no-start` or without `systemctl`
it stays where it is and appears as `shadowed_by` in the output. A file there
without the marker stays where it is, and the command aborts with
`DAEMON_005`, even under `--print`.
From an AppImage and with `--bin-dir` this path does not apply:
both explicitly name a different background service than the package's. Without a package
the command never writes a socket unit; the background service then binds its socket
itself.

**From an AppImage, files are copied.** If the command line runs from an
AppImage (`$APPIMAGE` is set), `humanitld` and `humanitl-shim` lie under
`/tmp/.mount_*`, and this path disappears with the process. An
`ExecStart` pointing there would point into nothing at the next login. Both
binaries are therefore copied to `~/.local/lib/humanitl/<version>.<stamp>/bin/`,
and with them the domain catalogue (`share/humanitl/catalog/`) and the
sandbox profile (`profiles/sandbox/default.toml`), in the same layout as in the
image: the background service looks for both relative to its own path and would run
without them with an empty catalogue and without a profile (HUM-165). The link
`~/.local/lib/humanitl/current` points to this copy, and `ExecStart` names
`current/bin/humanitld`: an update places a new copy next to it and repoints
the link without touching the unit. If one of the two binaries is missing,
the command ends with `DAEMON_007`; if catalogue or profile are missing in the
image, with `DAEMON_011`; in both cases nothing has been copied. Next to
`bin/`, every copy holds `humanitld` as a relative link to `bin/humanitld`: a
unit from before HUM-165 names `current/humanitld`, and if a run aborts after
`current` was repointed but before the new unit is written, the unit still
starts the background service of the new copy this way. Copying happens only after the
announcement and after every check that can reject the call; a foreign unit
(`DAEMON_005`) or a missing user session (`DAEMON_010`) therefore leave
`~/.local/lib/humanitl` untouched.

Every copy gets a new directory (`<stamp>` from time and process number),
even when the same version is installed a second time: the directory that
`current` points to at the moment is never touched before `current` points
to a complete new copy. An abort halfway through therefore never leaves a link
pointing into nothing. `current` is repointed via a second link and `rename`,
never deleted and created anew. If `current` pointed to another copy before,
the service may still be running from it; the command therefore restarts it
after `enable --now` with `systemctl --user try-restart
humanitld.service`, and only after that do the previous copy and every older
one that an earlier run had to leave behind go away (HUM-077). The restart
happens for every copy, also on the first run and when `current` was missing:
if a service of this name was already running, for instance from a unit under
`/etc` that hides the new one, `enable --now` would leave it running. A copy
goes away only if afterwards a background service of exactly this version answers and no
process can have its program from it (`/proc/<pid>/exe`, HUM-210): a background service
still running from it would otherwise no longer find its shim, and every
sandbox would fail with `SANDBOX_011`.
When in doubt it stays: if `/proc` or one of its entries cannot be read; if
`systemctl --user show -p MainPID` fails, yields no line `MainPID=` or no
number (only `MainPID=0` means "no main process"); if the main process it
names is not visible; if a process does not let its program be read and its
`status` does not say whom it belongs to and what it is called; or if a
process `humanitld` of the same account does not let its program be read. A
copy that stays behind is cleaned up by a later run. The new copy of a failed
run also stays by the same rules, as long as a process can be running from
it. Without a restart (`--no-start`, no `systemctl`) the previous copy stays
behind. If the restart fails, `current` points to the previous copy again, the
unit gets its old text back, the old background service is started once more, and the
Diagnostic is `DAEMON_008`. If `current` or the unit does not demonstrably go
back, the command starts nothing more, because it would otherwise start the
copy that just failed; the Diagnostic then names what did not go back. The
same applies to a replaced unit on the path without AppImage: whoever calls
`daemon install` from a new archive gets the new archive's background service right away
and not only at the next login. If `~/.local/lib/humanitl` is a link or
belongs to a different account than the home directory, nothing is copied
(`DAEMON_011`). If something else fails after the copy — the unit,
`systemctl` —, `current` points back to where it pointed before, and the new
copy goes away again. `--print` names the same path `…/current/bin/humanitld`
the unit would get, and copies nothing.

**`--refresh`: a newer AppImage renews the service.** `AppRun` calls
`humanitl -q daemon install --refresh` at every start of the application
(HUM-077). The switch does something only if the call comes from an AppImage,
the unit under `~/.config/systemd/user/` carries the marker and names
`ExecStart=~/.local/lib/humanitl/current/bin/humanitld` (or
`current/humanitld`, as before HUM-165; the unit gets the new path in the
process),
and `current` points to
the copy of a different version; then everything runs as described above,
including the restart. Otherwise it ends at once with 0 and writes why not:
`not_appimage`, `not_installed` or `up_to_date` (under `--json` as `action`,
plus `installed` and `version`). It never does the first setup: a unit that
starts a service at every login is not created unasked by a program start;
that remains the button in the setup or
`--cli daemon install`. And whoever removed the service with
`daemon uninstall` does not silently get it back from the next start of the
AppImage, because the unit is missing. `--refresh` does not go together with
`--print`, `--no-start` and `--bin-dir`.

**Without a user session nothing is written.** If `XDG_RUNTIME_DIR` is missing
and the unit is to be started (no `--print`, no `--no-start`), the command
ends before the first write with `DAEMON_010` and the suggestion
`loginctl enable-linger $USER`. The same applies if `systemctl --user` does
not find the session bus ("Failed to connect to bus"); then the unit has
already been taken back when the Diagnostic appears.

**At the end, it waits.** Once systemd has taken the unit, the command asks
`GetInfo` for up to five seconds until the background service answers, and writes the
version it names as the last line. If it does not answer, the line reads
`no answer within 5000 ms`; that is an observation and no reason to take the
installation back — the unit is in place, and `humanitl daemon logs` says
what it is stuck on.

**Visible before it happens.** The whole text of the unit and both
`systemctl` calls go to `stderr` before the first write, bypassing the
output control: `-q` does not switch this off. Under `--json` a program is
reading, and for it the contract of this command line applies — one object on
`stdout`, `stderr` empty —; text and commands then stand in the object as
`unit_text` and `commands`. `--print` shows the same file and writes
nothing.

**Repeatable.** A second call with the same result does not write again; the
output then says `unchanged` instead of `created`.

**Never over someone else's property.** The first line of the unit is the
marker `# humanitl daemon install: written by Humanitl`. If it is missing in an
existing file, the file belongs to someone else, and the command refuses with
`DAEMON_005` instead of overwriting it. There is deliberately no `--force` for
this: whoever runs a unit of their own sets it aside.

**Afterwards `systemctl --user`, never `sudo`.** Without `--no-start`,
`systemctl --user daemon-reload` and `enable --now` run, depending on the
path:

- *Archive and AppImage:* `systemctl --user enable --now humanitld.service`,
  on the unit just written. The background service binds its socket itself.
- *Units of the package:* `systemctl --user enable --now humanitld.socket
  humanitld.service`, on the units under `/usr/lib/systemd/user/`. Nothing is
  written in the process. Both units, because a client reads the token before
  it opens the socket, and only the running background service writes it.

If there is no `systemctl` in `PATH`, nothing starts, and the output names the
two commands.

**A failure leaves nothing behind.** If systemd does not accept the unit, the
previous state is restored — a created file disappears, a replaced one gets
its old content back, the package's units stay as they are — and
`daemon-reload` runs once more so that systemd's picture of it is correct too.
If `enable --now` fails, all named units are stopped first (`stop`,
`reset-failed`). The Diagnostic is `DAEMON_008`.

The activation is taken back as well. `systemctl --user enable --now` is a
call with two steps: it creates the links and then starts. The links lie in
the user's unit directory, also for the package's units:
`default.target.wants/humanitld.service` and for the package instead
`sockets.target.wants/humanitld.socket`. If the start fails, they would remain
in place without this rollback, and the service would start at the next
login, even though the command aborted with `DAEMON_008`. Only the links this
call created are removed: whoever had activated the service before keeps the
activation.

**What counts is the directory of the systemd manager** (HUM-217). The
command line writes the unit under its own `XDG_CONFIG_HOME`; if the variable
is only set in the shell rc, the manager looks elsewhere. That is why, after
`daemon-reload`, the command asks with `systemctl --user show -p FragmentPath
humanitld.service` which file systemd loads the unit from. If it is not the
one written, the unit goes back before `enable` creates a link, and
`DAEMON_008` names both directories; the suggestion `systemctl --user show
-p UnitPath` shows where the manager looks. If systemd says nothing about
`FragmentPath`, these search paths decide (`systemctl --user show -p UnitPath`):
if the unit's directory is not among them, that is the same Diagnostic. Under
`--no-start` the same check over the search paths applies, without systemd
rereading anything. If systemd gives no answer to either, the unit counts as
unchecked and goes back as well; only if `systemctl` does not reach the
session bus at all does it stay under `--no-start`, because this path needs
no session. Before `enable`, the command notes with `systemctl --user
is-enabled` which units were already permanently enabled (an activation
only under `/run` does not count), and after a failure it disables the others
with `systemctl --user disable`, also after a failed restart: systemd removes
the links where the manager created them. The search in the own unit
directory remains as a fallback. If `is-enabled` says nothing about a unit,
the command does not activate and takes the unit back.

The hardening of the unit is measured, not claimed (HUM-044, hardened in
HUM-053). The escape tests run green under exactly its `[Service]` lines with
124 of 124 cases. The lines that must be there for this:
`SystemCallFilter=@system-service @mount @sandbox sethostname` —
`@mount`, because `bubblewrap` mounts and calls `pivot_root`; `@sandbox`,
because the filter of a unit is inherited by every child and `humanitl-shim`
installs its own seccomp filter with `seccomp(2)` (without the call the shim
dies of `SIGSYS` before the third sandbox guarantee is in place; on systemd 262
`@system-service` would contain it via `@default` anyway, but that is not
written in any line of `systemd.exec(5)`); `sethostname`, because `bubblewrap`
names the UTS namespace of the sandbox `sandbox` and otherwise aborts with
"Can't set hostname to sandbox". `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK` —
without `AF_NETLINK` `bubblewrap` does not bring up `lo` in the namespace
("loopback: Failed to create NETLINK_ROUTE socket"), and without `lo` there is
no bridge from the shim to the proxy. In addition `NoNewPrivileges`,
`ProtectSystem=strict`, `PrivateUsers`, `ProtectProc=invisible`,
`CapabilityBoundingSet=CAP_SYS_ADMIN` and more; every line, also every one
deliberately missing, is listed with its reason in
`docs/INSTALL.md#hardening`, and `systemd-analyze security` rates the unit at
3.7. Every path in `ReadWritePaths` carries a `-`, because systemd does not
even start a unit with a non-existent path in it, and on a fresh installation
none of the three exists. Measured on 2026-09-18 on Debian 14 with bubblewrap
0.12.0 and systemd 262.

**`PrivateTmp=yes` has a consequence you need to know: a project folder under
`/tmp` does not work.** The unit gives the background service its own private `/tmp`; it
does not see the `/tmp` of the login session. A folder like `/tmp/repo`
therefore does not exist for it, `bwrap` cannot mount it, and the start ends
with `SANDBOX_006` and the sentence "the project folder from … is
/tmp/repo: it cannot be read as a directory", although the folder is right
there in the terminal. The same applies to everything under `/var/tmp`.
Whoever wants to moderate a project out of `/tmp` puts it in a lasting place —
under `$HOME` or anywhere else outside `/tmp` — or starts the background service by hand
(`humanitld`) instead of through the unit. The line stays in the unit anyway: a
shared `/tmp` is the way another process of the user slips the background service a file,
and a project folder in a directory that disappears at the next start is no
place for work in any case.

## `humanitl daemon uninstall`

The counterpart to `daemon install` (HUM-077): disables the service and
removes what `daemon install` created.

```
humanitl daemon uninstall [--purge-binaries]
```

**Disable first, then remove.** First `systemctl --user disable
--now` runs for the units that exist: `humanitld.service` if the unit with the
marker lies under `~/.config/systemd/user/`, for the package
`humanitld.socket humanitld.service`, even though `daemon install` has
activated only the socket since HUM-164: an earlier run activated the service
as well.
If the call fails, nothing has been
removed yet, and the Diagnostic `DAEMON_014` names exactly this call for
copying; if `systemctl` does not find the session bus, it is `DAEMON_010`.
Then these go:

- every activation link under `~/.config/systemd/user/*.wants/` and
  `*.requires/` for these units (without `systemctl` the command removes them
  itself, otherwise the remnants that `disable` left behind);
- the unit `~/.config/systemd/user/humanitld.service`, only if it carries the
  marker;
- the socket `$XDG_RUNTIME_DIR/humanitl/daemon.sock`, only if it is a socket
  and nobody is listening on it any more. If a background service that someone started by
  hand still answers there, it stays untouched;
- with `--purge-binaries` the copies from an AppImage: the link
  `~/.local/lib/humanitl/current`, leftover intermediate links
  `current.tmp-*` and every own directory of the form
  `<version>.<stamp>`, then `~/.local/lib/humanitl` itself if it is empty.
  Whatever is named differently, is a link or belongs to another account
  stays behind. The copies go only here, because only now does no service run
  from them any more.

If after disabling a background service still answers on the socket, for instance one that
someone started by hand, `--purge-binaries` removes nothing: it may be running
from exactly these copies. The Diagnostic is `DAEMON_014` with the
suggestion `pkill -x humanitld`.

Then `daemon-reload` and `reset-failed`, whose result does not count.
If something remains, the command ends with `DAEMON_014` and names every path
that remained.

**Never over someone else's property.** Humanitl did not write a unit without
the marker; the command disables nothing, removes nothing and ends with
`DAEMON_005`. The package's units under `/usr/lib/systemd/user/` are
disabled but stay in place until the package goes
(`sudo apt remove humanitl`); a note says so. Configuration,
recording and audit log stay in place as well; they belong to the human.

Without a unit and without a copy, the command ends with 0 and
`activation: nothing`. The output names `unit`, `units`, `activation`
(`disabled`, `no systemctl`, `nothing`), `removed`, `binaries` and under
`--json` `package`, the path of the package's service unit or `null`.

Afterwards `humanitl doctor` shows the Diagnostic `DOCTOR_006` in the line
`daemon`, with the suggestion `InstallService`, that is `humanitl daemon install`:
without a reachable background service the doctor suggests the path that sets up the
service permanently, and not `humanitld` in the foreground of a terminal.

## `humanitl daemon status`

Asks the background service who it is.

```
humanitl daemon status [--json]
```

```
FIELD          VALUE
socket         /run/user/1000/humanitl/daemon.sock
unit           active
daemon         0.0.0
proto          1.0
session        7b1c…
agent session  none
capabilities   hold, rules, sandbox
```

`socket` is the path where the client looks; `unit` is the answer of
`systemctl --user is-active humanitld.service` and shows as `-` if there is no
`systemctl` — a background service that someone started by hand is not an error, and an
invented `inactive` would be false information about a unit nobody
installed. `agent session` (under `--json` `agent_session`) comes from
`Sandbox(Status)`: `running` while a sandbox is in use (starting, running,
stopping, or its agent exited and nobody stopped it), `none` when nothing is
in use, and `unknown` when the background service did not answer within five seconds. The
package's `postinst` restarts a background service after an upgrade only on `none`
(HUM-284); `session` is the background service's proxy session and is set whenever a
background service runs. Everything else comes from `GetInfo` and is not supplemented.

If nobody answers, the command ends with **2** and `DAEMON_001`; if the background service
speaks a different major version of the contract, likewise with 2 and
`DAEMON_002`. A script waiting for the service therefore checks only this one
number.

## `humanitl daemon retire-if-idle`

Asks the running background service to end now if no agent session holds it (HUM-284).

```
humanitl daemon retire-if-idle [--json]
```

The background service decides under the same lock under which a start takes its claim
(`SandboxRequest.retire_if_idle`): no start holds a claim and no sandbox is
in use, and from that moment on no start gets one. It then ends with its usual
farewell; `systemctl --user restart humanitld.service`, or the next connection
through the socket, starts the program that is installed now. The package's
`postinst` and the "Update background service" button of the status bar use it after an
upgrade.

The answer is one word, under `--json` the field `outcome`: `retired` (it ends
now), `busy` (a session holds it, it keeps running), `unsupported` (a background service
older than contract 1.19 does not know the request), `none` (no background service runs:
its token or socket is missing; the command does not wake one behind the
socket; any other connection failure is `unknown`) or `unknown` (no readable
answer within five seconds; treat it as `busy`). Every answer ends with **0**.

## `humanitl daemon logs`

Passes the service's journal through.

```
humanitl daemon logs [-f] [-n N]
```

On macOS there is no journal: the command reads
`~/Library/Logs/Humanitl/humanitld.log`, with `-f` like `tail -f`, and a missing
file ends with `DAEMON_008`. The rest of this section is about Linux.

The command starts `journalctl --user -u humanitld.service` as a child and gives
it its own terminal. `-n N` and `-f` are passed on unchanged. If
`journalctl` ends with 0, the command ends with 0, otherwise with 1: a 2 or 4 from
`journalctl` would mean "background service not reachable" or
"security violation" here, and both would be wrong. There is no reader of its own for journal entries: it
would be a second source for the same truth, with its own formats and its own
errors.

Because the child writes, `--json` has no effect here; whoever wants JSON lines
gets them from `journalctl` itself (`humanitl daemon logs -- -o json` does not
exist; for that you call `journalctl --user -u humanitld.service -o json` directly).

If `XDG_RUNTIME_DIR` is missing, the command ends with `DAEMON_010` and the only
sensible suggestion: `loginctl enable-linger $USER`. Over SSH without linger
there is no user session in which a user service could live, and therefore no
journal either. If there is no `journalctl` in the `PATH`, on the other hand, a
program is missing and not a session: `DAEMON_012` with `sudo apt-get install systemd`.

## `humanitl config`

Read the resolved configuration, write a value, print the schema,
open the file by hand.

```
humanitl config get [KEY] [--origin] [--json]
humanitl config set KEY VALUE [--project]
humanitl config schema [--profiles] [--json]
humanitl config edit
humanitl config paths [--json]
```

### `config get`

Without `KEY`, every leaf field is shown as a line:

```
$ humanitl config get --origin
KEY                    VALUE    ORIGIN
hold.ask_mode          ui       Default
hold.timeout_secs      300      Default
llm.endpoint           -        Default
sandbox.work_mode      rw       Mine (all projects), from config.toml
```

Without `--origin` the third column is left out so that the table fits into a
terminal; with `--json` it is always there, since a column costs no width there.

The column names the setting level in the words of the [glossary](GLOSSARY.md#setting-levels),
with where the value comes from: "This project, from the repository PATH",
"overridden by environment variable NAME". The field `origin` of `--json` keeps
its fixed text (`config.toml`, `project profile PATH`, `env NAME`), because
scripts compare it.

With `KEY`, only the value is on `stdout` — `$(humanitl config get
hold.timeout_secs)` is thus the number and not a sentence about it. Which layer
set it goes to `stderr`; it does not end up in a pipe.

Resolution happens locally, over the same seven layers the background service runs through
at start (ADR-011). A running background service can hold values only it knows —
`hold.timeout_secs` from a session, for instance —; what is shown here is the
resolution of this call.

### `config set`

The value is read according to the schema's type:

| Field | Input | stands in the file as |
|---|---|---|
| `hold.timeout_secs` | `5m` | `300` |
| `limits.hold_body_cap_bytes` | `32MiB` | `33554432` |
| `findings.enabled` | `true` | `true` |
| `ui.theme` | `dark` | `"dark"` |
| `llm.passthrough_paths` | `'["/v1/","/api/"]'` | the list |
| `sandbox.env` | `'{"FOO":"bar"}'` | the table |
| `llm.endpoint` | `null` or `-` | nothing: the key goes, the default applies |

A value that starts with `-` is a value and not a flag
(`humanitl config set hold.timeout_secs -5m` is read and rejected, not
treated as an unknown option).

A duration takes `s`, `m`, `h` and `d`, a size `KiB`, `MiB`, `GiB` and the
forms without `i`. Both apply only to fields whose name ends accordingly
(`_secs`, `_ms`, `_bytes`); the schema itself knows no units.

```
$ humanitl config set hold.timeout_secs 5m
hold.timeout_secs = 300 (global)
```

What is written is `$XDG_CONFIG_HOME/humanitl/config.toml` (with `--config` the
file named there), through the same writer the background service uses for
`SetConfig` (`humanitl_config::edit::set_value`). Four promises apply:

- **Only the one value changes.** The document is changed with `toml_edit`
  and not serialised anew; comments, order and notation stay, including a
  comment behind the value, a byte order mark and CRLF line endings. A linked
  file stays linked; its target is changed. Afterwards the result is read
  once more and compared with the old file plus the new value; if it differs,
  nothing is written (`CONFIG_015`).
- **Never half a file.** Writing goes to a side file in the same directory,
  then `rename`.
- **No writer loses a value.** While writing, the file's directory is locked
  with `flock`; a second `config set` or a `SetConfig` of the background service waits
  instead of overwriting a value it never read.
- **Checked before it is in the file.** First against the schema — type,
  enumeration, bounds —, then the finished side file is loaded with all other
  layers, the way the next start loads it: profiles, environment and the
  other values of the file. A value that is correct on its own but does not
  fit together with another (`limits.hold_body_cap_bytes` above
  `limits.hold_max_bytes`) thus never ends up in the file. The sources are
  determined anew with the new file for this: `config set sandbox.work_dir` is
  checked with the profile of the project it names, not with that of the old
  one. If the configuration already does not load without the change —
  another value of the file, an environment variable such as
  `HUMANITL_HOLD__TIMEOUT_SECS=0` —, `config set` counts all Diagnostics before
  and after: loading reports only its first one, so the check takes the key of
  each Diagnostic out of file, profile in the repository and environment and loads again.
  The value is written if the new value brings no Diagnostic that did not
  exist before and none names the key being set; `stderr` then says that the
  configuration still does not load. The same Diagnostic means same code, same
  key and same reason: if the new value moves the bound of an old Diagnostic
  (`limits.hold_max_bytes` newly set while `limits.hold_body_cap_bytes` was
  already above it), that is a new Diagnostic. This way a file with two wrong
  values can be repaired key by key, and an older error does not hide any
  new one. A Diagnostic that names no key (an unknown key in the file, a
  profile that does not load) cannot be counted this way; then nothing is
  written, and the suggestion is `humanitl config edit`, never a value from
  another layer. A value that is already there exactly like this is
  checked as well; if it was wrong, `config set` ends with the Diagnostic. A value that does not fit is `CONFIG_003` and exit 1, and the file
  stays untouched:

```
$ humanitl config set hold.ask_mode banana
error[CONFIG_003]: Value out of range
  why: banana is not a value of hold.ask_mode; it takes one of ui, terminal, none
  fix: humanitl config set hold.ask_mode ui
  docs: https://github.com/nurkert/Humanitl/blob/main/docs/DIAGNOSTICS.md#config_003
```

Every suggestion is a command that succeeds: for an enumeration its first
value, otherwise the field's default (for `-5m` on `hold.timeout_secs` that is
`300`, not the bound `0`, which the check would reject as well), and lists or
tables in it stand in single quotes.

If the value is already there like this, nothing is written; `--json` then says
`"written": "unchanged"`.

Afterwards `stderr` says when the new value takes effect: if a background service is
running, it uses it from the next sandbox start on (settings of the proxy, the
recording and the limits only after `systemctl --user restart humanitld`); if
none is running, it reads it as soon as it starts. Both are correct, and that is why the output says which
case applies.

`--project` writes instead into `<project>/.humanitl/profile.toml` under
`[config]`. That works only for keys the profile in the repository may set: this file
lies in the cloned repository and is foreign text, and a locked key there is
`CONFIG_003` — the same boundary at which the start also rejects such a file
(`backlog/CONVENTIONS.md` 4.11). The boundary is checked before anything else:
whoever wants to write a locked key into the project learns about the boundary
and not that their value is spelled wrong.

### `config schema`

Prints the JSON schema, always as JSON; without `--json` indented. Every leaf
field carries `description`, `x-tier` (the visibility tier of the settings
screen) and `x-project-scope` (the trust boundary above).
`--profiles` instead prints the profiles that `--profile` can choose.

### `config edit`

Opens `config.toml` in `$VISUAL`, otherwise `$EDITOR`, otherwise `nano`,
otherwise `vi`, and checks the file after it is closed: first whether it is
TOML, then whether it can be resolved. If that fails, the Diagnostic is shown,
and at a terminal the only interactive question of this command line follows —
"open it again? [y/N]". Without a terminal and under `--json` there is no
question; then the command ends with the Diagnostic and exit 1. The Diagnostic
is shown exactly once in every case, under `--json` as one object. If no
editor is found, that is `CONFIG_017` with the suggestion `export EDITOR=nano`.

### `config paths`

Prints the directories that hold your data, one per line with a short name:
`config` (configuration, rules, profiles) and `data` (recording, project
register, agents installed in isolation, tamper-evident log, the local CA), on macOS also `support`
(`~/Library/Application Support/Humanitl`) and `logs`
(`~/Library/Logs/Humanitl`). `--json` gives
`{"locations":[{"name":…,"path":…}]}`. The command needs no background service and opens
and creates no file; the list comes from the same place the background service takes its
paths from. Project folders are never among them. `uninstall.sh --purge`
deletes exactly these directories (HUM-550).

## `humanitl audit`

Check the tamper-evident log and export the records.

```
humanitl audit verify [--file PATH] [--json]
humanitl audit export --format jsonl|csv --out FILE [--since TS] [--until TS] [--file PATH]
```

### What `verify` proves and what it does not

The chain shows a change, deletion or reordering before the last anchor, as
long as the attacker does not have the HMAC key (`docs/SECURITY.md`, "What
the chain proves"). This statement depends on three things: the chain
itself, the MACs and the anchors. Only the background service has all three — the key
from the key store, the anchors from the table `audit_anchors`.

That is why the command asks the background service first (HUM-156). It checks every record
with its key and against the anchors and says so:

```
$ humanitl audit verify
audit chain: OK
records:     4213
head:        a3f9…c2e1 (seq 4213, 2026-09-02T10:42:01.000000Z)
hmac key:    checked by the daemon
anchors:     42 (last at 2026-09-02T10:40:00.000000Z), checked by the daemon
warnings:    unanchored tail: 13 records
checked by:  daemon
```

The head is the same hash that the audit screen of the interface shows: both
ask the same background service, and before every answer it flushes to disk everything it
has written up to then.

If **no** background service answers — none reachable, none that accepts the token, or one
that does not know `Audit` yet —, the command line checks the file itself, and
that is the **weaker** check: chain and canonical form, but no MACs and no
anchors. The output says so, in every format:

```
$ humanitl audit verify
audit chain: OK
records:     4213
head:        a3f9…c2e1 (seq 4213, 2026-09-02T10:42:01.000000Z)
hmac key:    not checked
anchors:     not checked
warnings:    the daemon is not reachable (cannot stat the session token /run/user/1000/humanitl/token: No such file or directory (os error 2)), so this is the file-mode check; no HMAC key (file mode); unanchored tail: 4213 records; no anchors (file mode)
checked by:  file:/home/nik/.local/share/humanitl/audit/audit.jsonl
```

The first warning says why the file was checked: "is not reachable" if no
background service is there, "does not answer Audit" if an older background service does not know the
call. The rest of the file check knows no anchors, so every record counts as
unanchored.

A background service that answers and **refuses** — its log or its anchors are not
readable, or it runs without an audit log (`IPC_006`) — does not get a file
check as a substitute. Its Diagnostic is on `stderr`, and the command ends
with its exit code: a weaker answer that covers up a refusal would be the
wrong information.

`--file PATH` explicitly checks this file, likewise without key and
anchors — the way for a log that comes from elsewhere.

If the chain breaks, the command ends with **4** (security violation according
to `backlog/CONVENTIONS.md` 3.8), names the position and writes `AUDIT_001` to
`stderr`:

```
$ humanitl audit verify --file audit.jsonl
audit chain: BROKEN at seq 4012 (hash_mismatch)
records:     4011
hmac key:    not checked
anchors:     not checked
warnings:    no HMAC key (file mode); no anchors (file mode)
checked by:  file:audit.jsonl
error[AUDIT_001]: Tamper-evident log broken
  why: audit.jsonl: hash_mismatch at seq 4012; 4011 records before it hold
  fix: mv audit.jsonl audit.jsonl.broken-$(date -u +%Y%m%dT%H%M%SZ)
  docs: https://github.com/nurkert/Humanitl/blob/main/docs/DIAGNOSTICS.md#audit_001
```

The first seven lines are on `stdout`, the Diagnostic on `stderr`.

With `--json` all of it is in one object on `stdout`, the Diagnostic as the
field `diagnostic`; `stderr` stays empty. `mode` says which check ran:
`full` at the background service with key and anchors, `file` without both; `hmac` and
`anchors` say the same per part (`checked` or `not_checked`). At the background service
`anchor_count` and `last_anchor_at` are added. `head.hash` is the hash the
audit screen shows; `head.ts` is the timestamp of this record's line,
character for character as in the log (HUM-162). Only a background service that does not
know `AuditResponse.head_ts` yet leaves it out; then it reads
`null`.

### `audit export`

```
$ humanitl audit export --format csv --out audit.csv
exported 4213 records to audit.csv
```

The background service writes the export if one answers, otherwise the command line
itself; both use the same code (`humanitl_audit_log::export`) and write the
same file. `jsonl` writes every line of the log verbatim — the export thus
stays verifiable against the file. `csv` writes a header line and one line
per record, with the twelve columns from HUM-050:

```
seq,ts,session,kind,flow,host,method,decision,rule,status,size,hash
```

The eight columns between `kind` and `hash` come from `data` and stay empty
where the record does not carry the field; `flow.decided`, for instance, names
neither host nor method, those are in `flow.received`. `data` as a whole is
only in the JSONL. Until HUM-156 the command line wrote eight columns
(`seq,ts,session,kind,data,prev,hash,mac`); the overview of the interface and
that of the command line have been the same since then.

Fields with a comma or quotation marks are quoted per RFC 4180, double
quotation marks doubled, and every line ends with CRLF. JSON lines end with
LF, as in the log.

A file that already exists is never overwritten (`AUDIT_008`): an export is
evidence, and there is no `--force` for the same reason as with
`daemon install`. Writing goes to a side file, and only the finished export
gets its name; a log with a line that is not a record (`AUDIT_001`) leaves no
half file behind that would turn away the next attempt. A broken chain is
exported unchanged; the break is reported by `humanitl audit verify`
(HUM-214). The side file of an aborted export is cleaned up by the next export
into the same directory, but only if the directory belongs to the own account
and neither group nor others may write into it; in a shared directory it stays
behind. A relative `--out` is resolved against the own directory before the
call to the background service: the background service runs elsewhere. If it runs under systemd with
`PrivateTmp=yes`, it has its own `/tmp`; an export to `/tmp` or `/var/tmp` is
then rejected with `AUDIT_008` instead of landing in a directory only the
background service sees. The background service creates no directory and does not write through a link
on the way to the target; the command line creates the directory itself
beforehand.

`--since` and `--until` take RFC 3339 timestamps and cut half-open
(`since` is included, `until` is not), so that a record never appears in two
consecutive exports. They are passed on to the background service: the contract
(`AuditRequest.Export.from` and `.to`) includes both bounds, and because
the log writes microseconds, the command line sends as the upper bound the
last whole microsecond before `--until`. The result is the same as in the
version that works on the file.

What is in no record and therefore in no export either: bodies,
plain-text values, the originals of pseudonyms — and the note of a
decision. It is in the recording (`flows.decision_note`,
`humanitl flows show`), not in the audit log (HUM-117).

## `humanitl llm discover`

Searches the local network for model servers. After `daemon install` it is the
second command that reaches beyond your own machine, and that is why what it
does is described here in full.

```
humanitl llm discover [--subnet CIDR] [--port PORT]... [--json]
```

**Only when called, and announced beforehand.** Without this command not a
single connection is made; the interface has the same path behind a button
with the same text. Before the first packet a line goes out on `stderr` that
names the network and the ports — bypassing the output control, so that
`--json` does not swallow it either.

**In your own `/24` and nowhere else.** Without `--subnet` the background service derives
the network from the default route: the routing table names interface and
gateway, a connected UDP socket (which sends nothing) names your own address,
and from that comes the `/24` around it. A `--subnet` wider than a `/24` is
rejected with `LLM_008` before anything connects: a `/16` would be 65 534
connection attempts into a network that may not belong to the caller.

**Four ports, two steps.** The ports asked are `11434` (Ollama), `1234`
(LM Studio), `8000` (vLLM and most Python servers) and `8080`
(llama.cpp); `--port` replaces this list. First one connection attempt per
address and port with a 200 ms deadline, 64 at a time; for every open port
then the same probe as with the test button: `GET /api/tags`, otherwise `GET
/v1/models`, without credentials and without redirects. A `/24` without a
single hit is thus done in under four seconds.

**What is in the list, the server said.** Product, models and latency
come from its answer; the model names are capped and sanitised like those of
the test button. A server that says `401` or `403` does not disappear but
carries `(auth required)`. A server that listens on one of the ports but
answers neither of the two APIs is shown as `unknown` — it is named, not
concealed and not passed off as a model server.

**No flow and no queue.** The search runs in the background service in the host network,
never in the sandbox. It appears in no queue and in no history; it changes
nothing and writes nothing.

The command ends with `0` even if nothing answered: "nothing found" is a result
and not an error. With `--json` a value with `servers` and `count` stands at
the end, otherwise a table, and during the search one line per find on
`stderr`.

## `humanitl rules test`

Asks the rule set in force what would happen to a request. Evaluation happens
in the background service, with the same engine as in the proxy path (ADR-018): a second
evaluation in the command line could answer differently than the one that
really decides.

```
humanitl rules test <URL> [--method M] [--upgrade websocket] [--json]

verdict: block
rule: 018f0000-0000-7000-8000-00000000000a (bundled, position 3)
```

Without `--method`, `GET` applies. If no rule matches, it reads
`rule: none (default ask)`. The origin — `session`, `user` or `bundled` —
comes from the same answer as the verdict and not from a second call.

**The exit code carries the verdict**, so that a script can read it without
parsing the line: `allow` ends with `0`, `block` with `10`, `ask` with `11`.
`redact` also ends with `11`, because such a request waits for a decision today. A failure
is not affected by this: a URL without a scheme or with a fragment is
`CLI_004` and exit `1` before anyone is asked, and without a background service this
command too ends with `2`.

With `--json` there is one line on `stdout`, with `verdict`, `matched`,
`rule_id`, `origin`, `position` and `passthrough`; the exit code stays the
same. `origin` and `passthrough` are `null` where the answer does not carry
the rule — the same "unknown" twice, never a `false` that claims more than is
known.

Normalisation happens in the background service: upper and lower case, a trailing dot and
an internationalised name go out raw and are treated there as in a real
request. `tests/escape/esc-4-rules.sh` runs fifteen lines of the host table
from HUM-022 along exactly this path.

## `humanitl llm test`

Asks a single endpoint what it is. The same probe as behind the test button in
the setup and as with `doctor --probe-llm`: GET requests in the background service on the
endpoint's model list (`<base>/models`, for an Ollama without a path prefix
first `/api/tags`), without redirects, none of it through the sandbox.
Credentials are sent only with `--with-key`: then the background service sends the stored
access key as `Authorization: Bearer`, and only if `URL` has the same origin
(scheme, host, port) as `llm.endpoint`; `key_sent` in `--json` says whether
one was sent (HUM-140). With `--server NAME` the key of that saved server is
sent instead, and only if `URL` has the origin of that server's endpoint; a
key never goes to the origin of another server (HUM-289).

```
humanitl llm test <URL> [--timeout-ms N] [--with-key [--server NAME]] [--json]

flavor: ollama
latency: 12 ms
models: 2
  qwen2.5-coder:14b
  llama3.1:8b
```

Before the first packet a line goes out on `stderr` that names the endpoint
and the two requests — bypassing the output control, so that `--json` and
`-q` do not swallow it either. At most six names of at most 40 characters each
are shown, the rest as `+N more`; the same limits as in the interface, because
a name from the network is text from a machine about which nobody has decided
yet. The full list is in `--json`.

An endpoint that does not answer ends with `1` and the background service's Diagnostic
(`LLM_001`; `LLM_007` if the address could not even be read). Diagnostics
that are not a failure stand below the output and the command ends with `0`:
`LLM_006` for an address outside your own network, and `LLM_003` for a server
that answers, but as no known API — then it reads `flavor: unknown`, there
is no model list, and `answer:` (in `--json` the key `answer`) says what came
back instead, status and content type, for instance `HTTP 404, text/html`
(HUM-283). Whoever answered, answered. An address with a quote, an angle
bracket, a backslash or white space in it is refused before any request with
`CONFIG_003`, naming the character and its position and offering the cleaned
address: such a character is almost always left over from copying the address
out of a configuration file.

## `humanitl llm key`

The endpoint's access key, for a model that answers only with a key
(HUM-140). A call of the RPC `LlmKey`; the same one that serves the field
"Access key" of the settings.

```
humanitl llm key status [--server NAME] [--json]
humanitl llm key set [--server NAME] [--json]    # reads the key from stdin
humanitl llm key remove [--server NAME] [--json]

access key: set (secret-service:humanitl/llm, secret-service)
```

`set` reads the key from `stdin`, never from the command line: `argv` is
visible in `/proc/<pid>/cmdline` to every process of the same user and in the
shell's history. At a terminal the input is hidden; from a pipe everything is
read up to the end, without the trailing line break
(`printf '%s' "$KEY" | humanitl llm key set`). The background service stores it in the
system keyring (`secret-tool`, Secret Service; on macOS the login Keychain
through `/usr/bin/security`, reference `keychain:humanitl/<NAME>`), otherwise in
`$XDG_DATA_HOME/humanitl/keys/llm.key` with `0600` and then reports `CONFIG_019`.
Afterwards `config.toml` holds only the reference `llm.api_key_ref`. No output
carries the key, not even `--json`: it names `set`, `store`
(`secret-service`, `keychain`, `file` or `none`), `key_ref` and the Diagnostics.

`status` reports `LLM_009` if `llm.api_key_ref` names a key that the store
does not hand out. `remove` removes key and reference. White space around
the key and one quote at each end are removed before it is stored, so a key
copied with its quotes out of a configuration file works (HUM-283). A key
that is then empty, contains white space inside or is longer than 4096 bytes
is rejected with `CONFIG_020`, without repeating the key, and nothing is
written. As with every setting, a new key applies
to the next session; a running one keeps what it was started with.

`--server NAME` means the key of that saved server (see `humanitl llm server`
below); without it, the active server's. A server without a key of its own
gets the keyring entry `secret-service:humanitl/<NAME>` (or `file:<NAME>` in
the fallback); one that already has a reference keeps it, so the server
`default` taken over from an older configuration keeps
`secret-service:humanitl/llm`. Setting the key of a server that is not
active does not touch the key of the active one.

## `humanitl llm server`

Saved model servers, each with endpoint, models and access key, switchable
with one command (HUM-289). A call of the RPC `LlmServers`; the same one that
serves the server switcher in the settings and on the status bar.

```
humanitl llm server ls [--json]
humanitl llm server add <NAME> <URL> [--model MODEL]... [--use] [--json]
humanitl llm server use <NAME> [--json]
humanitl llm server rename <NAME> <NEW> [--json]
humanitl llm server rm <NAME> [--use NEXT] [--keep-key] [--json]

   NAME   ENDPOINT                    MODEL  KEY
*  home   http://192.168.1.20:11434/  qwen3  secret-service:humanitl/llm
   cloud  https://api.example.com/v1  -      secret-service:humanitl/cloud
```

The entries stand in `config.toml` as `[llm.servers.<NAME>]` with
`endpoint`, `models` and `api_key_ref`; `llm.active` names the active one.
The flat keys `llm.endpoint`, `llm.models` and `llm.api_key_ref` are the
active server's view: `use` writes them together with `llm.active` in one
step, and whoever writes one of them (the settings form, `config set`)
writes the active entry along. Only the active server's origin gets the
stored key and is the LLM passthrough of the next session; a running
session keeps the server it was started with, and every changing command
says so on `stderr`.

A configuration from before HUM-289 with only the flat keys is listed as the
server `default`; the first changing command writes it as an entry, with
the same key reference. `add` checks the endpoint like `llm.endpoint`
(`CONFIG_003` for a quote or white space, for a scheme other than http or
https); the first server becomes active, later ones only with `--use`. Its
key follows with `humanitl llm key set --server NAME`. `rename` keeps the
key where it is. `rm` deletes the server's keyring entry unless
`--keep-key`, and only if no other server shares it; the active server is
removed only with `--use NEXT` while there are others (`CONFIG_021`
otherwise), and the last one takes the flat keys with it. Names have 1 to 32
characters `a-z`, `0-9`, `-` and `_`. The table never shows a key, only its
reference, and the endpoint without user, password or query.

**A server per project or profile (HUM-400).** `llm.server = "NAME"` in the
profile in the repository (`<project>/.humanitl/profile.toml`, under `[config.llm]`) or
in a profile (`profiles/*.toml`) chooses one of these servers for the
sessions of that project or profile, instead of the active one. The order is
`humanitl run --llm NAME`, then the project, then the profile, then
`llm.active`. The key only chooses among the servers saved here; it can never
add one, and endpoint, models and key stay closed to a profile in the repository. A
name that is not saved refuses the start (`CONFIG_021`, with the place that
chose it). `humanitl sandbox plan` shows which server a start in the current
project would get and where the choice comes from:

```
$ humanitl sandbox plan
sandbox profile: default
work dir: /home/me/src/app (rw)
mode: disposable
llm server: work (chosen by the project profile /home/me/src/app/.humanitl/profile.toml)
llm endpoint: https://llm.work.example/v1
```

`sandbox plan` takes the flags of `humanitl run`: `--profile NAME` is the
profile (which may choose a server, too), `--sandbox-profile NAME` the
bwrap profile, `--llm NAME` the server of the session. With `--llm NAME` it shows
the server of that session; a background service before contract 1.28 cannot plan with a
server or a profile and gets `CLI_004`, and against such a background service the
server line reads `unknown (daemon 1.N)`; with `--json` one object
with `llm_server.name`, `.source` (`run`, `project`, `profile`, `default`),
`.detail` and `.saved`. A name that is not saved ends the plan with exit 1 and
the same `CONFIG_021` the start would give. The settings list under each
server the profiles that choose it.

`humanitl sandbox run` starts the sandbox in its own process and cannot set
the background service's session. It refuses a server that is not saved, and any
configuration whose passthrough (scheme, host, port, methods, exact inference
paths, built as the background service builds it) is not the one the background service holds, whether
the server comes from the project, `--llm`, a profile, another `--config` or
an endpoint without a saved server (`CONFIG_021`): the agent would talk to one
server while the proxy lets another through. `humanitl run` gives the session
its own server.

## `humanitl update`

`humanitl update check` asks the background service to look at GitHub now, even when `update.check` is off,
and prints whether a newer release exists. The background service believes a version only after the release's
update manifest passed its Ed25519 signature check (`UPDATE_002` otherwise); without an answer from
GitHub the command ends with `UPDATE_001`. `--json` prints one object with `current_version`,
`latest_version`, `available`, `can_apply`, `method` and `upgrade_command`.

`humanitl update apply` installs that release the way this installation takes it (HUM-382):

| `method` | What happens |
|---|---|
| `app_bundle` | macOS: the background service downloads the zip, checks size, SHA-256, code signature, entitlement and version, and swaps `Humanitl.app` |
| `archive` | Linux, an unpacked release archive in a folder of your own: the same with the `tar.gz`, swapping the folder |
| `appimage` | Linux, run from an AppImage (`$APPIMAGE`): the same with the AppImage file |
| `apt`, `dnf` | the command line runs `pkexec apt-get install --only-upgrade -y humanitl` or `pkexec dnf upgrade -y humanitl`, a fixed argument vector without a shell |
| `manual` | nothing runs; the finding (`UPDATE_004`) names the command to copy, for example for the AUR |

The previous version stays as `<name>.previous` until the new one is in place and is moved back if
the swap fails (`UPDATE_005`). Afterwards the background service still runs the old program; restart it with
`humanitl daemon retire-if-idle` and `humanitl daemon restart` (macOS) or
`systemctl --user restart humanitld.service` (Linux), which never ends a running session.

## `humanitl intercept`

`humanitl intercept pause` pauses decisions (HUM-407): until you run `humanitl intercept resume`,
a new session starts or the background service stops, a request that would wait for your decision goes out at
once and is recorded with the reason `paused`; with `ask_mode = none` (or a hold deadline of zero)
nothing waits, and the pause changes nothing. Block rules, the hard block on verified secrets, the sandbox
and the recording stay, and the agent is not told. `humanitl intercept status` says whether a pause
holds and since when. Every subcommand is one call of the RPC `Intercept` and prints the state
after it; `--json` prints `{"paused": …, "paused_since": …}` with the start as RFC 3339 or `null`.
The app shows the same pause, whoever set it: the header pill turns to "Decisions PAUSED" and a
caution tape runs across the window. A background service without a proxy session answers `IPC_006`.

## `humanitl egress`

`egress.proxy` puts a decision proxy of your own (mitmproxy, Burp) behind Humanitl (HUM-511,
ADR-0022): every request Humanitl allows leaves through it. `humanitl egress status` shows the
proxy as `config.toml` names it now, the way out the running background service takes since its start (the file
takes effect after `humanitl daemon restart`), the CA file and whether credentials are stored.
`humanitl egress check` opens a tunnel through the proxy to `example.com:443` and the TLS handshake
in it, as `config.toml` says now, and sends no request, so nobody at the proxy has to decide
anything; it ends with exit code 3 and the finding (`PROXY_012` to `PROXY_017`) when that fails.
`humanitl egress auth set` reads `USER:PASSWORD` from `stdin` (hidden at a terminal, never from the
command line), stores it in the system keyring, or in a `0600` file with `CONFIG_019`, and sets
`egress.proxy_auth_ref`; `humanitl egress auth remove` removes both. No output carries the
credentials. Every subcommand is one call of the RPC `Egress`; `--json` prints the state as one
object. The other keys are set like every key, for example
`humanitl config set egress.proxy http://127.0.0.1:8080` and
`humanitl config set egress.proxy_ca /home/you/.mitmproxy/mitmproxy-ca-cert.pem`.

With `humanitl config set hold.ask_mode upstream` (or `--ask upstream` for one session) that proxy also
decides every request no rule decides, instead of a person here (HUM-512): such a request does not wait
for a decision here but is forwarded, a `block` rule still stops it first, and a `redact` rule still waits here. The
configuration refuses the mode without `egress.proxy` (`CONFIG_003`), and a start refuses it while
the running background service still goes direct; restart the background service after setting `egress.proxy`.

## `humanitl agents`

Agents installed in isolation (ADR-0023): an agent installed once under the background service's data directory and taken by
every sandbox from there, instead of from this machine. `humanitl agents status [AGENT]` shows each
agent's source (`host` or `depot`, with its origin or the company lock), the installed version and
signature, the login and the size; nothing installed in isolation is started for that.
`humanitl agents source AGENT host|depot` sets `agents.AGENT.source` (switching back to `host`
keeps the isolated installation; under a company lock `host` is refused with `AGENT_010`), `humanitl agents remove
AGENT` removes an isolated installation with its program, configuration and login (it asks first, `--yes` does not;
refused with `AGENT_018` while a session or a maintenance run uses it). With `--json`, `status` prints one
object with the list `agents`.

`humanitl agents key set AGENT` stores the agent's own access key (GitHub #199), read from stdin,
never from the command line (`printf '%s' "$KEY" | humanitl agents key set claude`; at a terminal
the input is hidden). It lies under `secret-service:humanitl/agent-AGENT` (`keychain:` on macOS,
the `0600` file without a keyring) and `config.toml` gets only the reference
`agents.AGENT.api_key_ref`. A session of that agent takes it before `llm.api_key_ref` and speaks to
the agent's own provider instead of the model server. `humanitl agents key status AGENT` says
whether one is stored and where, `humanitl agents key remove AGENT` removes it, and the agent falls
back to `llm.api_key_ref`. Only an agent that does not reach a model through the model server alone
takes an own key; for any other the background service answers `CONFIG_021`. `humanitl agents
status` names per agent where the key of a session comes from (`key: its own`, `the shared one`).

`humanitl agents install AGENT [--version V]` and `humanitl agents update AGENT [--version V]` run
the install or update as a **maintenance run** (HUM-563): a sandbox like a session's, with the three
guarantees and the proxy, but without a project. Its only writable place is its own writable directory (`agents/.maintenance/`),
its `HOME` at `/run/humanitl/agent-home`; there is no `/work`, and the sandbox profile counts
without its extensions (`mounts.extra_ro`, `mounts.extra_rw`). Only the hosts of the agent's recipe
pass without a hold (for Claude Code `downloads.claude.ai`), as rules of this maintenance run that go when it
ends; every other request waits for a decision as in any session, and the stored rules are never touched. The
maintenance run only downloads: nothing downloaded executes, neither in the maintenance run nor on this machine. After the
run the background service checks the tree, verifies the vendor's signature where the vendor signs (Claude Code:
the signed `manifest.json`, checked with the host's `gpg`) or its list of checksums where it
publishes one instead (Codex: release metadata, `codex-package_SHA256SUMS` and the archive, on the
background service's own copy), moves the version into the isolated installation and switches `current`; a run that fails
changes nothing.

Both ask first (`--yes` does not) and then connect this terminal to the maintenance run's, like
`humanitl sandbox attach`: the prefix and `d` leave it running in the background, and the maintenance run keeps going; `humanitl agents status
AGENT` shows its result later. When the maintenance run ends, the command prints the version that is current
now, or the finding (`AGENT_011` with the step that failed) and ends with exit code 1. `--json`
does not connect and prints the result as one object.

The version is pinned. `install` refuses an isolated installation that holds a version already; only `update`
changes it, and `update --version OLD` switches back to a version the isolated installation still holds without a
run. Running sessions keep their version; the next session starts the new one. In a session the
program directory is read-only, so an agent's self-update fails there on purpose; the agent's own
update switch is off as well (`DISABLE_UPDATES=1` for Claude Code). One maintenance run at a time, and only while
no session runs in this background service (`CLI_005`). The isolation level "Own kernel" and Seatbelt (macOS) do not carry a
maintenance run yet (`AGENT_015`).

`humanitl agents login AGENT [--open] [--yes]` logs the agent in once for every session (HUM-520):
a maintenance run that starts the program installed in isolation with the adapter's login command, its
configuration a writable copy, only the adapter's login hosts without a hold. It connects like
`install`. The agent prints its login URL into the terminal; with `--open` the command opens it in
the browser of this machine, but only a URL to one of the adapter's login hosts, never any other.
After the login run only the credential file goes back into the isolated installation, checked by the guard of the
write-back; everything else the login wrote is discarded. Every later session of the agent starts
logged in, also one with a working copy; a token it renews goes back the same guarded way while it runs
and at its end (`agents.AGENT.credential_writeback = false` turns that off). A refused write-back
is `AGENT_012`, an older token or another account `AGENT_016`, both in `humanitl agents status`. A
login the adapter cannot store yet, because it declares no format of its credential file, answers
`AGENT_014` before anything starts.

For Claude Code the login is a sign-in with a subscription (GitHub #191): the login run starts `claude
setup-token`, and the background service takes the one token it prints from the login run's output, masks it in
the terminal from the first character after its prefix and keeps it in the system keyring (or a
`0600` file), never in a file of the isolated installation. No token, two different ones or one out of
its form store nothing (`AGENT_014`). `humanitl agents status claude` then says `sign-in: signed in
with a subscription, until DATE`, names the date again 30 days before it, and says when a gateway or
a stored key goes first. Every session gets the token as `CLAUDE_CODE_OAUTH_TOKEN` through the
launcher, in no command line. Under `llm.cloud = "block"` the sign-in is refused (`LLM_014`).

`humanitl agents logout AGENT` removes the stored sign-in of an agent: the token of a subscription
sign-in from the keyring and the credential file of its isolated installation. The next session
starts without it; a running one keeps what it has. It needs a background service of contract 1.69
or later (`CLI_004` otherwise).

`humanitl agents cancel AGENT` cancels the running install, update, sign-in or configuration run of
an agent: its sandbox ends, nothing is taken over, and the isolated installation stays as it was.
Without a running maintenance run of that agent, a second cancel included, nothing changes and the
command ends without a finding; a maintenance run of another agent is never touched. A terminal that
shows the cancelled maintenance run says so and ends with status 0. While a sign-in by device code
goes, `humanitl agents status` and the first-run flow of the app show the one-time code and the
address to enter it at; the terminal of that sign-in shows them as the agent printed them. It needs a background service of contract 1.71 or
later (`CLI_004` otherwise).

When the agent rejects a pasted sign-in code, `humanitl agents status` names the reason and the next
step in the line of the maintenance run and under `maintenance.sign_in_rejection` in `--json`, never the code or
the agent's own line. A sign-in that ends after such a rejection, failed or cancelled, ends with one
more line after the agent's own: the reason and the command for a new sign-in. `humanitl setup`
shows the same in the row of the agent once its screen returns. It needs a background service of
contract 1.75 or later.

`humanitl config set agents.encrypt_credentials true` encrypts the credential files of the agents installed in isolation
(HUM-523): the background service seals every stored login with a key that lies only in the system keyring and
decrypts it only into the copy of each session. Without a keyring that answers the setting is
refused (`AGENT_020`) and nothing changes; `false` decrypts them again. The command needs a running
background service, which converts the files before it writes the value. `humanitl agents status` names the
state in its first line and says `encrypted` beside each encrypted login.

`humanitl agents callback AGENT URL` delivers the callback URL from the browser's address bar into
the running login, for an agent that waits for the browser on its own loopback: exactly
`http://localhost:<port><path>?<query>` of the adapter is accepted and delivered by one process
inside the login run; no port of this machine is forwarded into the sandbox. Under Seatbelt (macOS) the
sandbox shares the host's loopback, so there is no callback, only the device flow (`AGENT_014`).

`humanitl agents config AGENT [--yes]` runs the agent on a writable copy of its configuration
without a project, so you can change its settings there. Afterwards the command lists every
changed file with its changed keys, marks the keys that run commands with `!` (for Claude Code
`hooks`, `apiKeyHelper`, `statusLine`, `mcpServers`, `env`) and asks whether to take them over;
only a yes (or `--yes`) changes the configuration in the isolated installation. Without a terminal the changes
wait: `humanitl agents config AGENT --accept` or `--discard` decides later. `humanitl agents config
AGENT --show` lists the configuration as it is, with its keys that run commands.

What each agent can do installed in isolation today, and Claude Code installed in isolation step by step, is in the
[guide to agents installed in isolation](guides/agent-depot.md). In short: Claude Code installs from
`downloads.claude.ai` with its signed manifest verified and signs in with a subscription token the
background service keeps (above); a gateway or a key from Humanitl goes first (`humanitl llm key set` or
`humanitl agents key set claude`; as `ANTHROPIC_API_KEY`, or with a gateway in `llm.endpoint` as
`ANTHROPIC_AUTH_TOKEN` with `ANTHROPIC_BASE_URL`). The Antigravity CLI runs installed in isolation with a
Gemini API key only: `humanitl agents login agy` answers `AGENT_014`, and a configuration run
answers `AGENT_015`, because no variable moves its `~/.gemini`. Codex installs its whole package
from `releases.openai.com` (HUM-566). The Antigravity CLI has no install recipe: its vendor offers
no way to fetch a chosen version and signs nothing, and `install` answers `AGENT_015` with that
reason. OpenCode installs its release archive from GitHub, checked against GitHub's digest of an
immutable release (#110); `humanitl agents login opencode` runs `opencode auth login` in its
terminal and is the only way to store or add a provider (a `/connect` inside a session is not
kept, `AGENT_012`), and `humanitl agents config opencode` answers `AGENT_015`. pi has no install
recipe; for it `install` answers `AGENT_015` as well.

## `humanitl projects`

The background service's project register (HUM-532, HUM-533, ADR-0024 points 1, 2 and 14): every folder a
session started in, with its last start, its agent, its number of sessions and its project settings.
The command keeps no list of its own; every subcommand is one call of the RPC `Projects`.

| Subcommand | What it does |
|---|---|
| `projects ls` | The known projects, the latest start first: name, folder, agent, last start, sessions, and whether a session runs or changes wait. |
| `projects show PATH` | One project: its entry and every key of its project settings with the chosen value, the value that applies and its origin. |
| `projects proposal [PATH]` | The start proposal for a folder, the content of the first-start screen: every field with its options, the default and why an option is not available. Nothing is saved. |
| `projects clean [PATHS...]` | Cleanup: recorded requests with their bodies, on request waiting changes of a session with a working copy, project settings and register entries. |
| `projects forget PATH` | The project settings and the register entry of one folder; recorded requests stay. |

`clean` and `forget` delete only what the background service listed first. The command shows the background service's
plan as it comes, every item with its size and the line of what stays, and asks
`Delete these N items? [y/N]`; a yes sends the digest of exactly that plan back, and the background service
deletes only if the plan is still the same (`SANDBOX_054` otherwise, also for an item in use such
as the running session). Without a folder `clean` takes every project except what is in use;
`--older-than DAYS` limits it to requests older than that and to projects not started for that
long, `--unassigned` to sessions that belong to no project (not together with folders or
`--include-waiting-changes`). Waiting changes go only with
`--include-waiting-changes`, and changes that were not applied are then lost for good. Without a
terminal `clean` deletes only with `--yes` and otherwise ends with exit 1 and the plan. **The
project folder and the tamper-evident log are never part of a plan**; see `docs/SECURITY.md`, "Cleanup
and forgetting". The start window of the app has the same cleanup under "Clean up".

## `humanitl app`

```sh
humanitl app [PATH]
```

Opens the start window of the desktop app, with the folder `PATH` preselected (GitHub #5,
ADR-0024 point 5); `humanitl app .` preselects the current directory. When an app is connected to
the background service, the background service hands it the folder (`Projects.OpenInApp`, contract 1.60) and the app
brings its window forward; a session view that stands is closed for it, and the session keeps
running. Otherwise the command starts the app with `--project PATH`: on Linux `humanitl-app` next
to this program, then on `PATH`; on macOS `open -a Humanitl`. No app found is `CLI_007`.

The app only preselects. A known project is marked "Preselected" under "Recent", a new folder gets
the first-start screen, and a path that is not a folder shows the background service's finding. Nothing starts
before "Start" in the window. On macOS an app that runs without a background service connection only comes
forward, without the folder; on Linux such an app is not seen, and a second one starts.

## `humanitl settings`

```sh
humanitl settings [--project PATH]
```

Every setting as a full-screen view in the terminal (GitHub #7, ADR-0024 points 2 and 6), drawn
from the background service's settings catalog (`GetConfig` with the catalog): categories, rows, help, origin
of each value and the locks of your company all come from the background service, so the view lists
exactly what the app's settings list. `/` searches titles, help, keywords and keys. Switches,
choices, text, numbers and paths are written through `SetConfig`; a value your company locks is
read-only with the company lock named. Model servers, the sandbox backend, the connection check, the
update check, the agent source, a restart of the background service and `config.toml` in `$EDITOR` have rows of
their own. An access key and the proxy credentials are typed without echo and sent once through
`LlmKey` and `Egress`, never through `SetConfig` (`docs/SECURITY.md`).

With `--project PATH` the view shows the values a start in that folder would get, and only the keys
of the project settings can be changed there, through `Projects.save_choice`; a folder the register
does not know yet is saved by its path. Without a terminal, or with `--json`, there is no view
(`CLI_004`): use `humanitl config get` and `humanitl config set`. A terminal that is too small or
has no usable `TERM` is `TERM_003`.

Inside a running session the same view opens over the agent with the prefix key and `,`
([above](#one-session-per-background-service)). There it shows your settings for all projects, and the editor and the
restart are not offered.

## `humanitl sessions`

`humanitl sessions` without a subcommand asks the background service for the status of every
session (`Sessions{follow: false}`, ADR-0026 point 1, GitHub #144) and prints one block per session
with every field in its long form, in the order of the status line: the requests that wait for a
decision with the nearest deadline (`2 wait for a decision · 0:42`, and `+3 in other sessions`),
the last request Humanitl did not deliver (`Blocked: registry.npmjs.org · deadline passed`), the
isolation level with its sandbox backend and whether the minimum isolation level is met, the
folder mode, the network mode (`Ask`, `Ask · nobody is asked` for `hold.ask_mode = "none"`,
`Decision proxy`, with `paused` during a pause), the model server with its setting level and where
it is (`local`, `LAN`, `CLOUD` or `not checked yet`, never guessed), the agent with its version from
the isolated installation and its source, the changes waiting in a working copy, and the decision
deadlines that passed. Below the blocks stands the line of the background service
(`Background service 0.8.0 · running` or `… · 1 problem`, the problems as diagnostic blocks on
`stderr`). The words come from `daemon/bin/humanitl/src/status_text.rs`; nothing is computed in
the command line (ADR-0018).

Below that stays the mode line of the running session, or of the one a start here would
get with the same flags as `humanitl run` (`--profile`, `--ask`, `--llm`):
who decides a request without a rule. With `hold.ask_mode = "upstream"` the line reads
`without a rule: decided by HOST:PORT` and says who resolves names and what follows from that
(HUM-512); `humanitl sandbox plan` prints the same line. While a session runs, the first line says
how many terminals hang on it, and `open in no terminal` when none does, for example after the
terminal of `humanitl go` closed (GitHub #13); the background service counts them, a background service before contract
1.62 does not, and then the line says nothing about it. A background service before contract
1.64 does not know `Sessions`; then the command prints the session line as before instead of the
blocks. `--json` prints `session_id`, `state`, `ask_mode`, `egress` and `terminal_clients` (`null`
before 1.62), and `status` with the snapshot of the session and `service` with the background
service (both `null` before 1.64), with the field names of the contract and enum values as
lower-case names (`this_project`, `working_copy`, `deadline_passed`).

`humanitl sessions watch [SESSION] --json` calls `Sessions{follow: true}` and prints one JSON
object per event and line: `{"snapshot": …}`, `{"daemon": …}` or `{"ended_session_id": "…"}`, one JSON value per line rather than one per call; diagnostics in it carry code, severity, title, why and fix like every diagnostic of the command line, a layer whose changes this system does not count says `not_counted`. A
new complete snapshot comes whenever a field changes, at most four per second per session; a
countdown is no change, so a client counts down from `holds.nearest_deadline` and corrects its clock
with `server_time`. `revision` rises with every change of a session's status. `SESSION` limits the
stream to one session.

Without `--json` the command prints the status line of each session (GitHub #146, ADR-0026
point 2): nine fields in a fixed order, `holds` (the requests that wait for a decision and the time
left until the nearest decision deadline, `+N in other sessions`), `service` (only with a problem of
the background service), `last_block`, `isolation`, `folder`, `network`, `model` (always with
`local`, `LAN`, `CLOUD` or `not checked yet`), `agent` and `changes`. At a terminal the line is
rewritten in place at the terminal's width on every snapshot and once a second for the countdown,
which counts from `holds.nearest_deadline` corrected by `server_time`, never from a local timer.
When the row is too narrow, every field switches to its short form first (`2 · 0:42`, `service !`,
`blocked: deadline`, `namespaces`, `copy`, `ask`, `llama-lan LAN`, `claude`, `14 changes`); then
fields leave in the order `agent`, `changes`, `model`, `folder`, `network`, `isolation`,
`last_block`. `holds` and `service` never leave, and a passed decision deadline keeps
`Blocked: HOST · deadline passed` in its long form for ten seconds. When even that is too wide,
`holds` loses its inner separator (`1000 4:59`), then the host of the passed deadline is shortened
in the middle (`Blocked: regist…js.org · deadline passed`), then it reads `blocked: deadline`,
then `holds` shows only its count (`9999+` from ten thousand) and the passed deadline only
`deadline passed`. Only after that is the end of the line cut, and never inside `holds` or
`service`. `last_block` says `blocked:` only where Humanitl kept the request back, and `failed:`
where it failed on the way (`failed: name not resolved`). Widths count terminal cells, so CJK
characters and emoji count two; in place the line leaves the last cell free. Below 20 columns the
line is empty. With a UTF-8 locale the fields are separated by ` · `, otherwise by ` | ` and only ASCII is
written. Colour only repeats a word: a model server in the cloud, a problem of the background
service, a deadline under 30 seconds; `NO_COLOR` and `TERM=dumb` turn it off. `ui.status_fields`
removes fields and never reorders them; `holds` and `service` stay. With more than one session and
no `SESSION`, each line starts with the name of the project folder. `--plain` (also
`terminal.status_line = "plain"`, or when the output is no terminal) prints one line per change in
long form, without colour, cursor movement or countdown ticks, for screen readers and logs. The
command ends with exit code 0 when the background service closes the stream and with `DAEMON_001`
when it goes away. `humanitl sessions summary ID` shows what a session left in the project.

## The switches of every subcommand

Five switches apply to every subcommand, because `clap` carries them as
`global` (`daemon/bin/humanitl/src/cli.rs`, `GlobalOpts`). They stand before or
after the subcommand; both work.

| Switch | Effect |
|---|---|
| `--json` | Machine-readable output: exactly one JSON value on `stdout`, Diagnostics included; `humanitl sessions watch` follows a stream and writes one JSON value per line instead. Hints on `stderr` are dropped; what a subcommand writes in JSON mode is described with it. |
| `--config PATH` | Reads this configuration file instead of the one in the user's configuration directory. The path applies to this call and changes nothing about the user's file. |
| `-v`, `--verbose` | Explains what is happening: hints that otherwise stay silent (`Renderer::detail`). Giving it several times works (`-vv`), today without a further level. |
| `-q`, `--quiet` | Only the result, no hints: `Renderer::note` no longer writes anything to `stderr`. Excludes `-v`; Diagnostics and errors remain. |
| `--profile NAME` | The profile of the session. Under `humanitl sandbox` the same flag names the bwrap profile; which meaning applies is decided by the subcommand. |

The result text of a subcommand is on `stdout` and stays there with `-q` too;
`-q` removes only the accompanying hints. A Diagnostic (`Diagnostic`) goes to
`stderr` and cannot be switched off with any of the switches, because it
explains the exit code.

## What `run` shares with the other subcommands

- `humanitl sandbox run` starts the sandbox in the process of the command line
  and is the way for self-tests and the escape tests. `humanitl run` starts it
  in the background service; only there are proxy, recording and queue.
- `humanitl rules list` shows the rule set currently in force — after a start,
  therefore, that of the session, including the rules of its profile and its
  passthrough.
- `humanitl daemon status` says whether there is a background service at all. That is the
  answer to exit 2.
- `humanitl doctor` says whether `run` can get a sandbox on this machine at
  all. That is the answer to exit 3, before it happens.
- `humanitl daemon install` creates the unit that starts the background service at login.
  That is the answer to the doctor's line `daemon` and to
  `DAEMON_001` in the setup screen.
