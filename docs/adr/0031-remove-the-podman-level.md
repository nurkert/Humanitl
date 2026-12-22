# ADR-0031 · The isolation level with Podman is removed; bubblewrap and "Own kernel" stay

Applies to: Humanitl 0.1

Status: Accepted
Date: 2026-12-22

## Context

Since ADR-0020 a person on Linux chose between three isolation levels:
bubblewrap (the default), rootless Podman, and since ADR-0021 a micro-VM with
its own kernel. ADR-0020 wanted two things from Podman: a well-known runtime
next to bubblewrap, and with `krun` a way to a kernel boundary. The second
came another way, as the backend `qemu`. What was left is a level that shares
the host kernel exactly like bubblewrap and reports the same isolation level,
`namespaces`.

The price of that level was high. Its adapter was about 11,000 lines with
tests, it had its own configuration group, five diagnostics for its
prerequisites, an image pull that used the network next to the proxy, no
working copy, mounts by path instead of by descriptor, a CI job of its own,
and it added the engine, its storage and its configuration files to the
trusted computing base. In the first run it was a second name inside the
card "Namespaces", and nobody could say in a sentence what the choice between
the two names changed.

GitHub #297 asked the question, and the owner accepted the removal on
2026-12-22.

## Decision

1. **Two levels on Linux.** bubblewrap (`auto`, `bwrap`) and "Own kernel"
   (`qemu`). The Podman adapter, its settings `sandbox.podman.*`, the image
   pull (`humanitl sandbox image pull`, `SandboxRequest.image_pull`), its
   doctor checks, its diagnostics `SANDBOX_037` to `SANDBOX_040`,
   `SANDBOX_043` and `SANDBOX_044`, its package recommendations and its CI job
   are removed.
2. **A saved choice never becomes another level.** `sandbox.backend =
   "podman"` still loads from every source, so the settings, the app and the
   doctor open. Every start and every preview refuses it with `SANDBOX_057`,
   before anything is created, whether it comes from the user, a project, a
   profile, the environment, the command line, a sandbox profile or an older
   client. The diagnostic says that the level is gone and why, and offers a
   fix that writes the choice. Saving the value anew is refused (`CONFIG_023`).
   The first-run setup finishes only with a level the person chose
   (`Finish.level_chosen`), and the settings of a project that name the old
   level are saved only with a new one; until then its start proposal leaves
   the isolation open.
3. **The fix is explicit.** It writes the name of a backend, never `auto`,
   and never one below the saved minimum: with
   `sandbox.min_isolation = "kernel"` or a leftover `runtime = "krun"` it
   offers "Own kernel" only, and on a system without that level no value.
4. **Leftover settings under `sandbox.podman`** are retired keys: they are
   reported with `CONFIG_005` and ignored. The exception is
   `sandbox.podman.runtime` where it asked for a level: `krun` from any source,
   or any value from the environment, refuses the start with `SANDBOX_057`
   as long as `sandbox.backend` is `auto`. `krun` from the environment or the
   command line asks for its own kernel in this very start; it is refused next
   to a named backend that shares the kernel, too, instead of starting with
   less than was asked for.
5. **`sandbox.min_isolation` keeps its values and its meaning.** Its values
   name a boundary, never a program. Podman met `policy` and `namespaces`;
   `namespaces` is met by bubblewrap and "Own kernel" as before, `kernel` only
   by "Own kernel". No saved minimum is met by anything weaker than before.
6. **The protocol keeps the numbers.** The removed messages, fields and enum
   values are `reserved` (`docs/PROTOCOL.md` rule 2) and are never used again.
   An older app that asks for the level is refused with `SANDBOX_057`.
7. **Humanitl removes nothing from the user's container storage.** Images an
   earlier version pulled and containers a crash left behind stay where they
   are; the changelog names the commands that list and remove them.

ADR-0020 is superseded. What it decided beyond Podman stays in force and is
taken over here: the neutral port `SandboxBackend`, the key `sandbox.backend`
that no project repository can set, the ordered isolation levels, the
raise-only `sandbox.min_isolation`, and the rule that a backend whose
prerequisites are missing never falls back to another one.

## Rationale

- A choice is worth its place only when its options differ in what they
  protect against. bubblewrap and Podman both end at the host kernel; the
  micro-VM does not. Two options with one clear difference can be explained
  in two sentences.
- Less in the trusted computing base: no container engine, no `conmon`, no
  container storage and none of the configuration files an engine reads.
- bubblewrap is the stricter of the two at the same level: it binds by
  descriptor, so a swapped folder never reaches the sandbox, and it has a
  working copy. Nobody loses protection by moving to it, and yet the person
  makes that move, not the program.

## Rejected alternatives

- **Map a saved `podman` to bubblewrap.** The level is the same, but the
  person chose something else, and a security tool that swaps the isolation
  without a word loses its credibility for every other setting.
- **Refuse the whole configuration.** An old line would then lock the person
  out of the app, `humanitl config` and the doctor, the three places where
  the fix is one step.
- **Keep the adapter as experimental.** Code that starts sandboxes needs its
  escape suite, its CI job and its documents, or it does not hold what the
  tool claims. That is the whole price for fewer users.
- **Remove leftover containers and images automatically.** The storage
  belongs to the user and may be shared with other tools.

## Consequences

- The app still draws three isolation cards on Linux, the third only as "macOS
  only"; the card "Namespaces" names bubblewrap alone. The doctor shows one line
  `isolation_level` as long as a saved choice still names the old level.
- A person who chose Podman has to choose once more after the update. Every
  session is refused until then.
- People who used `rootfs = "image"` for a file system other than the host's
  have no replacement at the level "Namespaces"; "Own kernel" serves its own
  read-only root from the host as well.
- The descriptor handover, the transient user units and the shim's lifeline
  were built for Podman and carry "Own kernel" now. The environment and stdio
  descriptors of the shim (`--env-fd`, `--stdio-fd`) have no user among the
  remaining backends.
- CI still uses containers of several distributions as test machines for the
  packages. That is not a backend.

## Affected issues

GitHub #297. Supersedes ADR-0020 (`HUM-428` to `HUM-441`, `HUM-448`,
`HUM-452`, `HUM-454`, `HUM-456`), amends ADR-0002, ADR-0010, ADR-0015 and
ADR-0021.
