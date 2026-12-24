# Changelog

All notable changes to Humanitl are listed here. The format follows
[Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/), and versions
follow [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html). Before
1.0.0, a minor version may change the configuration, the protocol or the rule
format; a patch version never does.

Releases before 1.0.0 are not signed. Each release carries `SHA256SUMS`, which
detects a damaged download but not a tampered release; see
[`docs/guides/verify-download.md`](docs/guides/verify-download.md). Signed
releases come with 1.0.0.

The release notes on GitHub for a version start with its section from this
file (`packaging/release/changelog-section.sh`); the pre-releases 0.0.x have no
section here and list their commits instead.

## [Unreleased]

### Removed

- The isolation level with Podman. It shared the kernel of your computer
  like bubblewrap, so it added a choice without a stronger boundary. Two
  levels stay on Linux: bubblewrap, the default, and "Own kernel", a
  micro-VM. With it go the settings under `sandbox.podman`,
  `--podman-runtime`, `humanitl sandbox image pull` and "Pull image…" in the
  app; the packages no longer recommend `podman` and `uidmap` (#297,
  ADR-0031).

### Upgrade notes

- If you chose Podman, choose again before the next session. Humanitl does
  not switch the level for you: every start stops with `SANDBOX_057` and
  offers the change as one step. The same isolation level is
  `humanitl config set sandbox.backend bwrap`, the stronger one
  `humanitl config set sandbox.backend qemu`. A project, a profile or
  `HUMANITL_SANDBOX__BACKEND` can hold the old choice too; the message names
  the place. For a project that is `humanitl settings --project FOLDER`. The
  app, `humanitl config` and `humanitl doctor` open as before.
- `sandbox.min_isolation` keeps its meaning: `namespaces` is met by
  bubblewrap and "Own kernel", `kernel` only by "Own kernel".
- Other settings under `sandbox.podman` are ignored with a warning
  (`CONFIG_005`) and can be deleted. The exception is the runtime, because
  `krun` asked for a kernel of its own: `sandbox.podman.runtime = "krun"` in
  the settings and any value of `HUMANITL_SANDBOX__PODMAN__RUNTIME` stop every
  start with `SANDBOX_057` until `sandbox.backend` names a backend. Choose
  `humanitl config set sandbox.backend qemu` for a kernel of its own, or
  delete the line or `unset HUMANITL_SANDBOX__PODMAN__RUNTIME`. While that
  variable is `krun`, only `qemu` starts.
- Humanitl deletes nothing from your Podman storage. Before you update, end
  running sessions. What an earlier version may have left behind, you find
  and remove with Podman itself:
  `podman ps --all --filter label=humanitl.session` lists its containers,
  `podman rm --force ID` removes one, `podman image ls` lists the images, and
  `podman image rm REFERENCE` removes the one you had set in
  `sandbox.podman.image`. If you stored registry credentials for it, delete
  the folder `~/.config/humanitl/podman`.
- Programs of the system, such as `bwrap`, `secret-tool` or `systemctl`, come
  from a place that root alone can change. Install them with the package of
  your distribution; a multi-user Nix store counts too. `humanitl doctor`
  names a program it passed over. For a `bwrap` in `/usr/local/bin`,
  `sudo chmod g-w /usr/local /usr/local/bin` can help.
- Run Humanitl as your own user, not as root; as root it says so. Before you
  run `uninstall.sh` as root, each user runs `humanitl daemon uninstall`.
- `humanitl agents config AGENT --accept` prints the waiting changes and asks
  before it takes them over. A script without a terminal adds `--yes`.

### Changed

- The setup check reads the version of an agent from its files. Where they do
  not name it, the line may say that the version was not checked; that is no
  finding.
- `humanitl daemon logs` prints without a pager; pipe it into one, or limit it
  with `-n`.
- A new computer opens with the welcome instead of an error: "Set up" or
  "Skip" starts the background service, and nothing starts before that click.
  When the service does not run later, the app shows the four setup steps in
  the look of the first-run flow, with one button "Start", and goes on by
  itself once they are checked. Error codes, paths, logs and commands stand
  behind "Details" (#317).
- The first-run setup fits every window size: one calm column in a small
  window, a rail with the five steps beside the content in a larger one, and a
  framed panel with larger type and controls on a full screen. The title stays
  at one height from step to step, and content that does not fit says that
  there is more below. The isolation cards say what each level does not protect
  against and whether it can start here; the technical part waits behind
  "Details". The turning ASCII fist stands quietly in the background, rests when
  nobody uses the window and holds still under reduced motion. The yellow button is
  always the next thing to do, agents are tiles named after the agent, and the
  last screen lists what is ready, put off, skipped or failed, with the command
  that catches up (#274).
- The first-run setup stays at its step while the background service is slow or
  restarts, and says that it waits. Agents still waiting are installed as long
  as Humanitl is open. Opened again, the setup goes on where it stopped, with
  the choices made; it shows an install that still runs and starts nothing
  further without a click. An install or sign-in that was interrupted, for
  example by a restart of the background service, says so and offers to try
  again. Closing the window with its own button during an install asks once
  (#274, #269).
- After a configuration run, the list of changes names the keys that run
  commands in TOML files as well as in JSON files, added ones included. Files
  with such keys come first. A file that is in another format, or that cannot
  be read or parsed, is listed as not checked, in the app and on the command
  line. A yes holds for the list you saw, and `humanitl agents status` says
  when changes wait.
- In `rules.yaml`, an entry of `path_prefixes` that ends in `??` matches
  exactly that path without a query. `humanitl rules list` shows the entries
  of `path_prefixes` in the column PATH, where it showed `*` (#360).

### Security

- The values of headers that carry credentials (`Authorization`, `Cookie`,
  `X-Api-Key` and others) are no longer recorded. The recording, exports, the
  app and the command line show `••••` in their place, for every host and
  session. The app and the command line also show the length of the hidden
  value; an unusually long one is marked, because a hidden value can carry
  something other than a credential. What the agent sends is unchanged.
  Headers recorded by earlier versions are hidden the same way, and their
  values are taken out of the file of the recording once, in the background
  after the update. In a recording above 64 MiB, remains of deleted or moved
  rows can stay in unused parts of the file. If the work fails, the setup
  screen and `humanitl doctor` say so and name the next step. Exports and
  backups made earlier keep what they hold. If you edit a waiting request and
  leave the dots, the agent's value goes out; dots that stand for a hidden value
  are never sent. A `curl` command exported from the history asks for the
  missing value (#312).
- With OpenCode 2.0.29 or newer on Linux, the permissions `websearch` and
  `external_directory` now stay denied for every agent: the managed
  configuration file enforces both denials, and a denial there wins over any
  permission an agent has. In OpenCode 1, and on macOS, the permissions are a
  default, not a lock; OpenCode 1 starts as before. In every version the
  sandbox and the proxy are the boundary (#301).
- The root of a bubblewrap sandbox is now read-only once everything is
  mounted. Outside `/work`, the agent's home, `/tmp` and the other writable
  mounts nothing can be created, changed or renamed, `/etc` and the managed
  configuration directories in it included. A `HOME` or `XDG_CONFIG_HOME`
  set in `sandbox.env` or a profile that lies under no writable mount gets a
  writable mount of its own; one in a place the sandbox keeps read-only, such
  as `/etc`, `/usr` or `/run`, stops the start with `SANDBOX_006`
  (#301).

### Fixed

- The first start of Claude Code on a fresh system reaches its sign-in. Claude
  Code checks two addresses of its vendor before the sign-in shows and gave up
  after 10 seconds, because both requests waited for a decision. In a session
  towards the Anthropic API exactly these two pass now, each a `GET` on one
  path without a query. They stand in the history, and the rules page shows
  both rules with a note. A block rule of yours goes first. With a gateway, a
  model server of your own or `llm.cloud = "block"` the rules do not exist
  (#360).
- On a fresh Ubuntu 23.10 or later, the background service starts and sessions
  run after installing the `.deb`, with no command in the terminal. The package
  brings an AppArmor profile for its own programs and what they start; programs
  that do not go through Humanitl stay restricted. The service runs there
  without the part of its own hardening that needs a user namespace, and
  `humanitl doctor` says so.
  Without root (archive, AppImage) the first start and `humanitl doctor` show
  one command that writes such a profile (`SANDBOX_058`), instead of the advice
  to switch the restriction off (#343).
- A few restarts of the background service within ten seconds, for example
  while repairing one that crashed in a loop, no longer lock the service and
  its socket (#343).
- Sandboxes start on Fedora and on every other system where a usual path of
  the certificate bundle is a link: bubblewrap 0.13 refused to mount onto
  `/etc/ssl/certs/ca-certificates.crt`. Every usual bundle path the computer
  has now shows the session's bundle in the sandbox, including
  `/etc/pki/tls/certs/ca-bundle.crt` and
  `/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`, and nothing else of
  `/etc/pki` comes in. Any other mount that runs through a link on the host
  goes where the link points, and one that still would not is named before
  the start (`SANDBOX_059`). A masked path of the project that is a link,
  such as `.vscode`, is resolved the way the kernel does: its mask lies on
  what the link shows inside the project and never leaves `/work`; a link
  out of the project leaves the path unprotected and says so, and a link into
  another folder the sandbox may write refuses the start. Before the
  first-run setup offers or confirms an isolation level, it starts one empty
  sandbox of that level; if that fails, the level is not offered and the card
  says "A sandbox of this level did not start on this computer"
  (`SANDBOX_060`), with the sandbox program's message under Details.
  `humanitl sandbox check` and `humanitl doctor` show bubblewrap's own
  message instead of "no CHECK line from the shim" (#346).
- The first project takes the agent you chose in the first run, and a start
  shows it: the Sandbox page opens with the agent's terminal and the keyboard
  in it, so an agent that asks for its sign-in is seen asking. Before, a new
  project could propose an agent that was not installed, and the app opened
  the empty queue. The choice becomes `agent.adapter`: the app and
  `humanitl setup` write it once, when the first run has ended and the agent is
  installed, and never over a setting that is there; a set `agent.command` counts as
  a choice too. An installed agent whose sign-in is missing now goes before one
  that is not installed, and the agent used last is proposed only while it is
  installed (#344).
- Requests that wait are named above the terminal, with "Decide" to open them,
  also over the whole window. An agent that ended keeps its last output and
  its exit code there, with "Start again" (#344).
- The empty queue says "The session runs" while one does, with the way to its
  terminal, and shows its keys without backticks (#344, #345).
- After `humanitl agents cancel`, the first-run setup starts nothing else by
  itself. The agents still waiting name the button that continues (#325).
- "Install and continue" in the first-run setup starts on the first click after
  the app was opened again beside a running install, and an interrupted install
  starts again. "Continue" stays available while an install runs, and without
  an agent the last screen leads back to the choice. An interrupted install or
  sign-in is called "Interrupted" everywhere, and an agent that asks for its
  sign-in in its first session says so instead of "Ready" (#325).
- "More below" no longer covers half a line of text and no longer jumps over
  what it hid (#325).
- When the background service stops answering, the banner says so in plain
  words; the technical text is behind "Details" (#325).
- Checkboxes, segments, "Allow", "Block" and other controls can be pressed
  through assistive technology, and what lies behind an open dialog cannot
  (#325).
- After you choose a project folder, the keyboard focus is on the new screen
  and no longer on the button that closes the window (#325).
- A locked system keyring no longer looks like a missing key. Keys and the
  credentials of the decision proxy read as "stored, keyring locked", with the
  way to unlock it, in the app, the command line and the terminal settings
  (`CONFIG_026`); a keyring that does not answer in time is named as such
  (`CONFIG_030`). Showing a status or testing a connection opens no password
  window. The start of the background service may still open one when the
  decision proxy has credentials. Storing and removing a key wait up to two
  minutes for that window. When a key goes to a file instead, the place where you stored
  it says so and why (`CONFIG_028`, `CONFIG_029`) (#334).
- `LLM_009` says one thing: a shell from the command line starts without the
  key, an agent Humanitl starts itself does not start without it (#334).
- An agent that reaches your configured model server, or that has an access
  key stored for it in Humanitl, counts as ready. The first-run setup, the
  start screen, `humanitl agents status` and `humanitl doctor` no longer ask it
  to sign in, and say "uses the model server" or "uses a stored access key"
  instead. The address of the vendor itself still needs a sign-in or a key
  (#320).
- Claude Code installed in isolation works with a model server that needs no
  key. It asked for a sign-in, because an address alone does not count as one
  for it; Humanitl now hands it a fixed placeholder, never at the address of
  its vendor (#320).
- The status line of a session no longer says "failed: agent gave up" when the
  agent took back a request of its own that waited for a decision. Nobody
  refused it; the History still names it. Blocked requests and decisions that
  ran out of time count as before (#320).
- The isolation level "Own kernel" is offered only where it can start. The
  start screen and the first-run setup no longer let you combine it with an
  agent installed in isolation, which it cannot carry yet, and the setup
  recommends it only when an agent on your computer starts there. When a start
  is refused, the message names every place that asks for the level, in the
  order in which it can be changed, says what that means for your other
  projects, and says plainly when only your company can change it. The setup no
  longer ends as finished when you choose a lower level than your settings ask
  for; it says so before it installs anything, that the setting stays, and how
  to change it. Everything the level lacks on your computer is named at once,
  with an install command only when your distribution has the packages; Debian
  13, for example, does not.
  `humanitl doctor` shows the reason in its table, and the way to a lower level
  while your settings ask for "Own kernel". Under the installed
  background service the level cannot start yet, and Humanitl now says so
  before you choose it (#321).
- Choosing a folder or a file always works. Where your desktop has no dialog
  for it, or the dialog does not answer, Humanitl shows its own within a few
  seconds: type a path with completion, or pick the start folder, a recent
  project or your home folder, with the keyboard alone if you like. One
  sentence names the package that adds the desktop's dialog. A desktop dialog
  that is already open is never replaced. This holds for the project folder,
  the audit export, the certificate of an upstream proxy and the export of the
  history, which overwrites a file only where the desktop's dialog asked you
  (#319).
- Names that were cut off stand whole: "Projekteinstellungen…" in the German
  start window, "Entscheidungen" in the side bar, a check in the setup, and the
  state and size columns of the history. In a narrow start window agent and time
  stand under each other, so nothing runs over the edge. The history shortens a
  long host in the middle and always shows its end, which says whose it is
  (#318).
- The app brings its typefaces along, Inter and JetBrains Mono. It looks the
  same on every computer, also where neither is installed, and lines no longer
  break elsewhere. Characters they do not have, such as Chinese or emoji, still
  come from your system (#318).
- Without `bwrap`, a start says that it is missing and how to install it
  (`SANDBOX_001`), and `humanitl doctor` proposes each command only once.
- A `secret-tool` installed while the background service runs counts at its
  next use. When it is there and no key store answers, the finding proposes
  `gnome-keyring`.
- pi installed in isolation starts. Its package brings about 16,300 files, and
  the list Humanitl writes about them was larger than what it read at a start,
  so every session ended with `AGENT_013` although the install had reported
  success. Installing and starting now share one limit of 16 MiB, and an
  install beyond it fails with the reason. A pi that is already installed works
  without installing it again (#302).
- Codex installed in isolation uses the configured model server instead of
  showing its sign-in screen. Humanitl wrote its `config.toml` into a directory
  Codex does not read in such a session. It now lies, read-only, where Codex
  reads it, beside the stored sign-in: the settings you stored with
  `humanitl agents config codex` still apply, and where both set the same key,
  Humanitl's wins. On macOS the briefing and the skill of Claude Code installed
  in isolation had the same fault; a `CLAUDE.md` or `AGENTS.md` of your own now
  stands below the briefing (#303).
- Codex's terminal view no longer ends at the first prompt with "app server did
  not become ready". Current versions start a background server behind a Unix
  socket, which the sandbox refuses. Humanitl switches it off in every session,
  for Codex from your computer and installed in isolation alike, and in the
  configuration run `humanitl agents config codex` (#303).
- pi on a computer whose Node.js is too old, such as stock Debian 13, no longer
  installs and then crashes at the start. Humanitl compares the Node.js a
  session would use with the version the agent's own npm package asks for,
  names both before anything is installed, and says what to do next: an older
  release that runs, where one is known, or a newer Node.js. An agent that is
  already installed says the same in `humanitl agents status` and before a
  session starts (`AGENT_024`) (#307).
  The first-run setup shows such an agent as failed with the reason. Humanitl
  asks only a Node.js that belongs to the system, on macOS also one from
  Homebrew; any other is never started and stops nothing.
- OpenCode 1.18 installed in isolation starts again after `humanitl agents
  login opencode`. With a model server configured it ended about five seconds
  after the start with "Unexpected server error", because Humanitl's model
  catalog did not contain the provider of the stored login (#304).
- The desktop app starts on a system that has no OpenGL library besides EGL.
  It stopped with "Couldn't open libGL.so.1 or libOpenGL.so.0", because the
  packages did not ask for that library: the `.deb` now asks for `libgl1`,
  the `.rpm` for `libGL.so.1`. `libopengl0` alone is not enough, because on
  X11 the window stays black without `libGL.so.1`. The install check of the
  `.deb` starts the app with only what the package asks for, and the one of
  the `.rpm` checks the requirement (#328).
- The open project page of the app follows sessions that start or end
  elsewhere, such as `humanitl run` in a terminal: they appear under
  "Running" and leave again without reopening the app. A row whose session
  has requests waiting for a decision says how many, and its button
  "Decide" opens the session on its queue. A changed list keeps the scroll
  position, and the focus in every row that stays under its heading (#327).
- The first-run setup in German describes each agent in German instead of
  English. And when Humanitl could not search the whole body of a request, the
  app in English no longer shows a German sentence as the reason (#271).

## [0.10.0] - 2026-12-22

The way from a fresh install to a signed-in agent works again: a sign-in code
from the browser reaches the agent, OpenCode 2 installs and signs in, and a
rejected code says what to do next. `humanitl doctor` reports only what
matters for the agents in use. The protocol moves from minor 74 to 75, so this
is a minor version.

### Changed

- `humanitl doctor` reports what matters for the agents in use: the default
  agent, the last one started and those with their own source. Findings about
  other agents are notices, not failures, and a missing model server is fine
  for an agent that brings its own cloud provider (#265). In the app such
  notices are quiet rows without a fix button (#289).
- The titles of all diagnostics, in every command and in `--json`, are English
  like their reasons; many were German before (#265).
- The settings use the same words as the rest of Humanitl: "Background
  service" instead of "Daemon", "Decision deadline" instead of "Hold timeout",
  "Working copy" instead of "Disposable". The settings search still finds
  these old English words. A setting locked by a company policy now says "your
  company fixes this to …" (#258, #284).
- The boot animation of `humanitl go` shows a new fist: a lit, raised fist
  with knuckles, finger joints and a thumb across, instead of the flat logo
  turned in space. Its model and colours stand in one file, shared with a
  widget of the app that no screen shows yet (#275).
- The guide for agent profiles describes how OpenCode 2 receives the settings
  Humanitl relies on. It no longer reads seven of the adapter's environment
  variables; the managed configuration Humanitl already writes covers what
  still applies, including the denied web search. The shell tool of
  OpenCode 2 moves a command to the background after 120 seconds, so a
  request that waits for a decision keeps waiting; the briefing now tells
  every agent not to start such a command again (#277).

### Fixed

- In the first-run flow of the app, a sign-in code pasted from the browser
  reaches the agent. Claude Code took a long code sent together with Enter as
  pasted text and never submitted it, so nothing happened. The agent's row now
  shows that the code is being checked and, if the sign-in ends without a
  login, says why and offers a new one (#264).
- When Claude Code rejects a pasted sign-in code, Humanitl says why and what
  to do next. The app and `humanitl agents status` say whether to paste the
  whole code again or to start a new sign-in; `humanitl agents login` and
  `humanitl setup` say it once the sign-in has ended and offer a new one.
  Other agents are not covered yet (#268).
- When no agent is set, the plan preview and the cloud check pick the same
  default agent as the start: the last one used, else the first one that is
  ready. The cloud check does not yet read an agent saved for a project
  folder. A start with a command of its own no longer changes which agent was
  used last (#214).
- The session token file appears complete or not at all. The background
  service wrote it in two steps, so the app started together with the
  service, or `humanitl` right after a socket-activated start, could read an
  empty file and fail with `DAEMON_001` although the service was fine. The
  token now goes into a temporary file in the same directory (`0600`, created
  exclusively) and is renamed into place; temporary files left by a crash are
  removed on the next start (#286).
- Installing OpenCode in isolation works with OpenCode 2, the current
  upstream release; before, every install without `--version` ended with
  `no OpenCode 1 version`. A version Humanitl does not support yet now says
  which version it found and that 1.x and 2.x are supported, and suggests no
  command that would fail the same way (#266).
- Signing in to OpenCode 2 in isolation stores the login. OpenCode 2 keeps
  its logins in its own database, so the login run now exports them and
  Humanitl stores them as the `auth.json` every session imports; a second
  login with a new key replaces the stored one instead of keeping the old
  one with a success. A login the file cannot carry fails with `AGENT_014`
  naming the provider (#266).
- An install in isolation that is refused because programs of this computer
  are missing (`AGENT_021`, for example `npm` and `node` for pi) shows the
  command that installs them in the first-run flow and the agent setup,
  ready to copy; on macOS with Homebrew it is `brew install …`.
  `humanitl doctor` names for a missing program only the agents that need
  it. The `.deb` and the `.rpm` suggest Node.js and npm, the AUR package
  lists them as optional (#267).

### Security

- The maintenance sessions of agents installed in isolation (install,
  update, login, configuration) keep no request or response bodies in the
  recording; method, host, path, headers, status, sizes and times stay.
  A finding in such a body no longer stores the start of the value. Bodies
  an earlier version recorded for such sessions are removed once, at the
  next start of the background service, where the recording can tell them
  apart: when no project started while that background service ran. Older
  ones, and those of versions before 0.6.0, stay until the retention period
  or `humanitl projects clean` removes them. The recording database now
  overwrites what it deletes instead of leaving it in free pages (#281).

### Upgrade notes

- Restart the background service after upgrading:
  `systemctl --user restart humanitld.service`, `humanitl daemon install`
  for archive and AppImage installs, or `humanitl daemon restart` after
  replacing the macOS app.
- The recording database is migrated on the first start of the background
  service. After that, 0.9.0 and older refuse to open it (`RECORDER_001`) and
  their background service does not start. To keep a way back, stop the
  background service and copy its data directory before you upgrade.
- Scripts that read diagnostics should compare the `code`, not the `title`:
  the titles changed from German to English. In `humanitl doctor --json`, a
  line with `status` `ok` can now carry a `diagnostic` with severity `info`.
- The next update of an OpenCode 1 installed in isolation moves it to
  OpenCode 2; with `agents.auto_update = "install"` this happens without a
  question. To stay on OpenCode 1, set `agents.opencode.auto_update` to `off`
  and name a 1.x release with `--version` when you install or update.

## [0.9.0] - 2026-12-18

A fresh machine now gets a first-run flow: choose an isolation level, pick
the agents, install them in isolation and sign them in, in the app or with
`humanitl setup` in the terminal. Every agent is described once by the
background service, which tells the app what each agent can do, and
`humanitl claude` (or any other agent's id) starts it and gets it ready on
the way. Agents installed in isolation can be kept up to date between
sessions, off by default. The protocol moves from minor 64 to 74 and new
settings arrive, so this is a minor version.

### Added

- A first-run flow in five screens: welcome, isolation level, agents,
  install and sign-in, ready. A fresh machine opens it instead of the start
  window; the agents are installed one after another and signed in in place
  (pasted code, device code or access key; a browser only on a click), and
  "Skip" keeps today's level (#190, #231, #232, #234).
- `humanitl setup` walks the same flow in the terminal, with `--json`,
  `--level`, `--agent`, `--source`, `--skip` and `--again` for scripts; a
  bare `humanitl` on a machine that is not set up offers it (#240).
- `humanitl <agent>`, such as `humanitl claude`, is the same command as
  `humanitl go <agent>` and offers to install and sign in the agent first
  when it is not ready (#242).
- The isolation level is chosen from three cards (kernel policy, namespaces
  with a shared kernel, own kernel), each with one sentence on what it
  protects; a level below the minimum or one this machine cannot start is
  shown with its reason, never offered (#156).
- An access key per agent for agents that talk to their own provider
  (`agents.<id>.api_key_ref`, `humanitl agents key set <agent>`); that
  session gets its own key and no model server (#199).
- Claude Code signs in with a Claude subscription inside its isolated
  installation (`humanitl agents login claude`); the token is masked in
  every output and kept by the background service (#191).
- The vendor's own install script as a second way to install an agent in
  isolation; it runs only inside the maintenance sandbox, and only its own
  home is taken over (#202).
- Updates for agents installed in isolation: `agents.auto_update` is `off`
  (the default), `notify` or `install`. The first-run flow asks once and
  names every host a version check or an install may contact (#203, #223).
- A sign-in by device code shows its code and address while it runs, and a
  running install or sign-in can be cancelled (`humanitl agents cancel`)
  (#236).
- A failed agent in the first-run flow can be skipped; the ready screen
  says how to set it up later (#229).

### Changed

- The default agent is the one you chose, else the one you started last,
  else the only one installed; the start proposal says which rule applied
  (#200).
- The app learns every agent and its capabilities from the background
  service instead of a list of its own (#197, #198).
- While an install runs, the first-run flow reads its state without starting
  the helper programs of the sandbox backends every second (#237).
- Failure and refusal lines of the first-run flow and of the start window's
  agent setup, and the progress of an install or update, are shown in the
  interface language; the background service's own English sentence stands
  behind "Details" (#238, #247, #248).
- The Setup page contacts a saved model server only when you click "Contact
  it" or "Check again". `llm.check_on_setup = true` restores the check when
  the page opens (#206).
- The start proposal, `AGENT_008`, `AGENT_010` and `AGENT_015` use the
  glossary's words (#208).

### Security

- A test now runs the background service in a network namespace with
  loopback only and counts every packet and name query that would leave,
  over a full cycle of every own timer; with the default configuration
  nothing may leave (#206).
- Website build dependencies: `css-what` 8.1.0 and `semver` 7.8.6; nothing
  that ships in a Humanitl package contains them (#212, #254).

### Upgrade notes

- Restart the background service after upgrading:
  `systemctl --user restart humanitld.service`, `humanitl daemon install`
  for archive and AppImage installs, or `humanitl daemon restart` after
  replacing the macOS app. An app or `humanitl` of 0.9.0 talking to an
  older service falls back to the start window and skips the first-run
  flow.
- A machine that was set up before 0.9.0 shows the first-run flow until it
  is finished or skipped. "Skip" keeps the isolation level a start has today
  and lowers no setting; where `sandbox.min_isolation` lay below the level
  of the selected backend, it is raised to that level.
- If you relied on the Setup page checking your model server when it
  opens, set `llm.check_on_setup = true`.

## [0.8.0] - 2026-12-12

A first start on a new machine no longer ends in error banners: an agent
that is not installed yet is a state with one action, and a failed install
names its cause. The session's terminal gets a status line, the app a row of
status chips, and every word in the CLI, the app, the diagnostics and the
documentation follows one glossary. Humanitl sends no request of its own to
the outside unless you switch it on. The protocol gains the `Sessions` call
(protocol minor 64), so this is a minor version.

### Added

- A status line in the session's terminal: the last row shows how many
  requests wait for a decision and the time left, a request whose deadline
  passed, the isolation level, the folder mode, the network mode, the model
  server, the agent and the waiting changes, in a fixed order with short
  forms for narrow terminals. `terminal.status_line` chooses `row`, `plain`
  or `off`; `humanitl sessions watch` shows the same line in any other
  terminal (#146, #147).
- One call answers what a session is doing (`Sessions`, capability
  `sessions.status`, ADR-0026); the app shows it as one row of chips above
  the session, each opening the place where its value is changed (#144,
  #148).
- The tray shows the sums of every session and has a "Start window" entry;
  the start window knows when the connection to the background service is
  frozen and says so (#149).
- `session.ended` in the audit log counts failed flows, and the session
  summary shows them (#145).
- `humanitl doctor` checks the programs needed to install agents in
  isolation (`agent_install`) (#188).
- "Check for updates" at the foot of the start window's rail asks once, on
  a click (#204).
- Man pages: `humanitl --help` is short, the full reference is
  `man humanitl` and the pages under `docs/man/` (#137).

### Changed

- Humanitl no longer asks GitHub for a newer release on its own: the daily
  update check (`update.check`) is now off by default. If your
  `config.toml` says `update.check = true`, nothing changes for you; if it
  never mentioned the key, the check stays off until you switch it on in the
  settings or with `humanitl config set update.check true`. Until the setup
  asks you once, the start window offers a quiet "Check for updates" that
  asks once, now. `docs/SECURITY.md` lists every request Humanitl makes
  without being asked, with its switch (#204).
- The guided agent setup and the first-start screen treat a fresh machine
  as a state, not an error: "No agent is installed yet." with "Set up an
  agent", one card for a failed install with its cause and "Try again", and
  a first step whose button does what it says (#189).
- One vocabulary everywhere: the CLI, the terminal views, the app (en, de),
  the diagnostics and the documentation use the glossary's terms, and a term
  check in CI keeps them (#138, #139, #140, #141, #142, #143, #168, #169,
  #175). The source of an agent reads "on this computer" or "installed in
  isolation" (#195).
- The origin of a setting is a readable label in the app and the CLI; the
  `--json` value is unchanged (#175).

### Fixed

- A failed agent install named no cause and offered the same command again.
  The background service now checks the host programs a recipe needs
  (`curl`, `tar`, `gzip`, `unzip`, `sha256sum`, `gpg`) before the run and
  refuses with `AGENT_021` and the install command of your package manager;
  a run that still fails reports its exit status and the last lines of its
  output, cleaned and with secrets masked (#188).

### Security

- `serde_json` 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650,
  RUSTSEC-2026-0659) (#193).
- The host-side version probe of an agent runs with the agent's documented
  offline and no-update switches (#204).

### Upgrade notes

- Restart the background service after upgrading:
  `systemctl --user restart humanitld.service`, `humanitl daemon install`
  for archive and AppImage installs, or `humanitl daemon restart` after
  replacing the macOS app.
- The packages now recommend `curl` and `gpg`. Installing an agent in
  isolation may need further programs of this computer, depending on the
  agent (`tar`, `gzip`, `unzip`); `humanitl doctor` and `AGENT_021` name
  the missing ones with the install command for your system.
- If you relied on the daily update check, set `update.check = true`.

## [0.7.2] - 2026-11-27

Two fixes for 0.7.1. No change to the configuration, the protocol or the
rule format.

### Fixed

- Choosing "Use the agent's own providers" in the guided setup, or the
  settings row for an agent's inference, failed with "SetConfig did not
  write this: agents.opencode.inference is not one of the settings of the
  form". The daemon now accepts `agents.<id>.inference` from the app; only
  `model-server` and `own` are valid values. A test now checks that every
  visible, editable settings row has a key the daemon accepts (#131).
- The floating terminal snapped back from where it was dropped, such as the
  bottom centre over the bar with Allow and Block, and its grip stopped at
  that bar, so on Intercept it never got wider than the context pane. Once
  you move or resize the window, its place and size are now yours: it stays
  where you put it, over the queue or the bar too, and grows up to 80 % of
  the sections (at most 1280 x 800, before 60 % and 960 x 640). A window
  never moved still keeps clear of the queue, the bar and the editor
  controls, and a place or size changed before this release counts as
  chosen (#129).

### Upgrade notes

- Restart the daemon after upgrading:
  `systemctl --user restart humanitld.service`, `humanitl daemon install`
  for archive and AppImage installs, or `humanitl daemon restart` after
  replacing the macOS app. Until then the old daemon still refuses the
  inference setting; `humanitl config set agents.opencode.inference own`
  works with either.

## [0.7.1] - 2026-11-27

OpenCode can be installed into the agent depot, and the start window walks
you through what an agent needs before it can work. No change to the
configuration, the protocol or the rule format.

### Added

- A guided agent setup in the start window, opened for a project whose
  agent is not ready and from the agent cell of each project row: where the
  agent comes from (this computer or installed in isolation), install and
  sign in, keep it up to date, where its inference goes, and a summary
  before the start. Each step shows its state, names its CLI equivalent and
  uses the daemon's own operations; a start refused for a reason a step
  solves opens that step. "Only my model server" is the default and is used
  only after a successful test; an agent's own providers are never
  preselected and need their own confirmation (#111).
- OpenCode in the agent depot: `humanitl agents install opencode` installs
  it from its GitHub release, `humanitl agents update opencode` keeps it
  current, and `humanitl agents login opencode` adds a provider. Without
  `--version` the latest release is taken, never a prerelease; an OpenCode 2
  release is refused until it is supported (#110).

### Security

- OpenCode publishes no checksum list and no signature for its CLI
  archives. The depot checks the archive against the SHA-256 that GitHub
  reports for the release asset and accepts it only from an immutable
  release, so the trust rests on GitHub rather than on a statement of the
  vendor: a release published through the vendor's repository passes the
  check. ADR-0023, `docs/SECURITY.md` and the threat model say so (#110).
- OpenCode's logins in the depot are kept only through a login run. A
  provider added with `/connect` inside a session is not kept, and the
  stored logins stay as they were (#110).

### Upgrade notes

- Restart the daemon after upgrading:
  `systemctl --user restart humanitld.service`, `humanitl daemon install`
  for archive and AppImage installs, or `humanitl daemon restart` after
  replacing the macOS app. A CLI that needs a newer daemon names the
  restart (`CLI_004`).

## [0.7.0] - 2026-11-25

Agents that use a model server no longer start without one, and an agent
can use its own providers when you ask for it: OpenCode with OpenCode Zen,
including its free models. A new cloud lock keeps inference on this machine
or network for people who want only local models. A saved model server in
your own network can be marked as local. The protocol (1.63) and the
configuration gain fields, so this is a minor version; read the upgrade
notes.

### Added

- `agents.<id>.inference` for every agent: `model-server` (default) sends
  inference only to the model server Humanitl chose, `own` lets the agent
  use its own providers where Humanitl knows them. Today that is OpenCode
  with OpenCode Zen: only its inference paths are passed through, `POST`
  only, behind the cloud notice and its confirmation. The setting is
  user-level; a project cannot switch it (#112).
- `llm.cloud = "block"` keeps inference on this machine or network. The
  strictest level wins: a project or a session can switch the lock on, never
  off. Under the lock a start whose inference would leave this machine is
  refused with `LLM_014`, whatever was confirmed before; no passthrough to a
  non-local host is created; a non-local saved server cannot be added or
  chosen; `humanitl doctor` shows the lock and the level that set it.
  `docs/SECURITY.md` lists every connection Humanitl itself makes next to
  the lock (#113).
- `humanitl llm server add|edit NAME --local[=false]` and the checkbox "Own
  network" on a server card mark a saved server in your own network whose
  name looks public. The mark counts for the cloud notice and the cloud
  lock, drops when the address moves to another origin, and a project can
  never set it (#115).

### Fixed

- OpenCode and pi without a model server were configured against the
  proxy's own port, so the agent started and every prompt failed with a
  connection error. Such a start is now refused with `LLM_012`, which names
  the setting to fix; an agent set to `own` without own providers in
  Humanitl is refused with `LLM_013` (#112).
- A saved server with `local = true` made the configuration fail to load
  with `CONFIG_002`; the loader now accepts the mark (#115).

### Security

- A profile that a project's profile selects by the name of a bundled
  profile always loads the bundled text, never a file of the same name in
  the user's configuration directory (#90).
- A profile that a project's profile names follows the project scope of
  each key, like the project's own profile (#95).
- An overlapping finding, such as a user term, never removes a finding that
  a checksum confirmed, so `hold.hard_block_checksum_secrets` blocks it as
  intended (#96).
- The decision surfaces in the app, the CLI and the terminal show the
  A-label of a host (`xn--...`), with the Unicode form only beside it, as
  `docs/SECURITY.md` states for look-alike names (#103). In
  `humanitl flows --json` the field `host` now carries the A-label;
  `authority.host` and `authority.display_host` are unchanged.

### Upgrade notes

- Restart the daemon after upgrading:
  `systemctl --user restart humanitld.service`, `humanitl daemon install`
  for archive and AppImage installs, or `humanitl daemon restart` after
  replacing the macOS app. A CLI that needs a newer daemon names the
  restart (`CLI_004`).
- OpenCode and pi now need a model server to start
  (`humanitl llm server add`); without one the start is refused with
  `LLM_012`. To use OpenCode with OpenCode Zen instead, run
  `humanitl config set agents.opencode.inference own` and confirm the cloud
  notice at the next start; under `llm.cloud = "block"` that start is
  refused with `LLM_014`. pi has no own providers in Humanitl yet
  (`own` is refused with `LLM_013`), so it needs a model server.
- Scripts that read `host` from `humanitl flows --json` now get the
  A-label of an internationalized name (#103).

## [0.6.0] - 2026-11-23

A start window in the app and `humanitl go` as the one command to start an
agent in a folder: a first-start screen proposes agent, source, folder mode
and network, a closed terminal leaves the session running, and a second
`go` attaches to it. In the session's terminal a prefix key (`Ctrl+B`) opens
the settings or the held requests over the running agent and brings the
agent back afterwards. A fix makes the isolation verdict independent of the
client that started a sandbox. The protocol (1.62) and the configuration
gain fields, and the prefix key changes its default, so this is a minor
version; read the upgrade notes.

### Added

- A start window in the app with the running sessions, recent projects, a
  new project, cleanup and settings, and a first-start screen fed by the
  daemon's proposal for a folder without a stored choice.
- `humanitl go [AGENT]` starts an agent in the current folder. In a new
  folder it shows a first-start screen (Enter or Space starts with the
  defaults, `a` customizes, Esc cancels); the choice is stored per project.
- The agent's source (host or agent depot) is part of the project choice.
  Only a source that is set nowhere is preselected, to the one place where
  the agent is ready (the host when it is ready in neither); a source from
  the configuration, the environment or a stored choice is kept.
- `humanitl app [PATH]` opens the app with that project preselected.
- `humanitl settings`, a settings TUI in the terminal with the same catalog,
  origins and locks as the app. API keys and proxy credentials are entered
  hidden and go to the daemon through their own requests, never through
  the configuration file or the command line.
- A prefix key in the session's terminal, `ctrl-b` by default
  (`terminal.prefix`), with a fixed table: `d` detaches, `,` opens the
  settings, `i` the held requests, `?` the table. Under the kitty keyboard
  protocol `Ctrl+,` opens the settings directly (`terminal.direct_keys`).
  Pasted text is never read as a key.
- Settings and interceptor views over the running agent. The agent keeps
  running; its output is held as whole filtered chunks up to 4 MiB and the
  agent redraws on return. The interceptor decides only the selected request
  after an explicit key, never selects by itself and refuses decisions while
  the view does not fit the terminal.
- A bell on a new held request (`terminal.bell_on_hold`, default on), at
  most once per second and never inside the agent's output.
- `terminal.on_close`: closing the terminal of `go` detaches (`detach`,
  default) or stops (`stop`) the session this `go` started. `humanitl
  sessions` and the start window show a session without an attached
  terminal.
- A getting-started guide (`docs/guides/getting-started.md`).

### Changed

- The prefix key's default is `ctrl-b` instead of `ctrl-a`, like tmux; the
  old name `terminal.detach_prefix` still works. Whoever never set the key
  sees a one-time note.
- `humanitl run` keeps stopping its session when its terminal closes;
  `humanitl go` detaches. A `go` that only attached never stops a session.
- A second start in another folder (`CLI_005`) names `humanitl go --dir` or
  `humanitl sandbox attach` as the way to the running session.
- Notices of the daemon are no longer written into the agent's terminal
  when it is a terminal; recordings to a file or pipe keep them.
- The rule targets of `humanitl moderate` and the terminal views state
  their real scope (any query, any method, http/https/ws/wss, any port, no
  WebSocket upgrade).

### Fixed

- After a hangup nothing is written to the closed terminal any more; a
  `run` whose terminal closed could panic on `EIO` before it stopped its
  session.

### Security

- The isolation verdict of a starting sandbox no longer depends on the
  client that started it. Before, a client that closed its start stream
  after the start and before the three guarantees were reported could leave
  a sandbox with a red or missing isolation result running unproven. The
  daemon now evaluates the verdict and stops the sandbox on red before it
  sends anything; the finding is kept in the session summary. A second
  kill attempt never signals a process that was already reaped, so a
  reused process id on the host is never hit. The kill
  budgets per backend are in `docs/SECURITY.md` and the threat model
  (K-15).
- `docs/SECURITY.md` and the threat model (K-39) state that the held
  requests of a detached session wait for a decision or their deadline;
  an expired request is blocked, never allowed.
- `url` 2.5.9 (RUSTSEC-2026-0592).

### Upgrade notes

- Restart the daemon after upgrading:
  `systemctl --user restart humanitld.service`, `humanitl daemon install`
  for archive and AppImage installs, or `humanitl daemon restart` after
  replacing the macOS app. A CLI that needs a newer daemon names
  the restart (`CLI_004`).
- The prefix key is now `Ctrl+B`. To keep `Ctrl+A`, run
  `humanitl config set terminal.prefix ctrl-a`.
- Closing the terminal of `humanitl go` no longer stops the agent. To get
  the old behavior, run `humanitl config set terminal.on_close stop`.

## [0.5.0] - 2026-11-21

Claude Code, Codex and the Antigravity CLI as agents, an agent depot that
installs and logs in agents inside a sandbox instead of on the host, and a
project register that keeps each folder's sessions and a stored project
choice. The passthrough for the model API now pairs each method with its
paths, and the audit log records failed requests and the events it lost
when it fell behind; a failed request lost in such a gap is counted, not
recorded. The protocol (1.57) and the
configuration gain fields, and a few values the daemon used to accept are
now refused, so this is a minor version; read the upgrade notes.

### Added

- Claude Code (`agent.adapter = "claude"`), Codex (`agent.adapter = "codex"`)
  and the Antigravity CLI (`agent.adapter = "agy"`) as built-in agents next
  to OpenCode and pi, each with its own home on a tmpfs, updates and
  telemetry turned off where the vendor documents a switch, and the sandbox
  CA. An API key from the keyring reaches the agent through a file and a
  small launcher, never through its command line or a variable of the plan.
  Codex and agy run with their own sandbox off, because it cannot start
  inside Humanitl's; the briefing tells the agent so. Codex from the depot
  reads the depot's copy of its `config.toml`, which does not yet carry
  `sandbox_mode = "danger-full-access"`; until it does, commands of the
  agent can fail, and `humanitl agents config codex` sets the key. agy keeps
  its own login in the system keyring, which never enters a sandbox, so it
  runs with a Gemini API key only (`humanitl llm key set`).
- Agent depot: `humanitl agents install|update <agent> [--version V]`
  downloads an agent in a maintenance run inside a sandbox, with no project,
  where only the recipe's hosts pass without a hold and every other
  request is held for your decision; the daemon checks the result itself
  and switches to the new version atomically, and a failed run leaves the
  depot as it was. Claude Code comes from `downloads.claude.ai`, its signed
  manifest verified with the host's `gpg`; Codex as the vendor's whole
  package from `releases.openai.com`, checked against the vendor's checksum
  list (not signed); see the note on Codex's `sandbox_mode` above. agy,
  OpenCode and pi have no install recipe (`AGENT_015` names why).
  `humanitl agents login`, `agents callback` and `agents config` run a
  login or a configuration run of the depot program; only the credential
  file comes back, through a guard that checks its format, size, account
  and expiry. `humanitl agents login claude` answers
  `AGENT_014` until the vendor's credential format is measured, so Claude
  Code from the depot runs with an API key or a gateway. Install, update,
  login and configuration runs are refused under the kernel level and on
  macOS (`AGENT_015`). See
  [`docs/guides/agent-depot.md`](docs/guides/agent-depot.md).
- `agents.<id>.credential_writeback` (default on) lets a running session
  hand a refreshed credential file back to the depot, through the same
  guard; `agents.encrypt_credentials` (default off, closed to project
  profiles) encrypts the depot's credential files with a key kept only in
  the system keyring (`AGENT_020` without one). The daemon decrypts them for
  every session.
- The app's settings gain the category "Agents": host or depot per agent,
  installed version and signature, install, update, log in, configure and
  remove, the write-back and encryption switches.
- Project register: the daemon keeps each project folder with its sessions
  and a stored project choice, shown with
  `humanitl projects ls|show|clean|forget|proposal`. The daemon can store a
  choice (`Projects.save_choice`), but neither the CLI nor the app saves one
  yet. `clean` and `forget` show a plan of everything they would delete and
  ask first, never touching the project folder or the audit log; `proposal`
  shows the options and defaults a first start of a folder would offer. A
  project choice never lowers `sandbox.min_isolation` (`CONFIG_024`).
- Settings catalog: the daemon describes every setting the app shows, with
  its category, texts, origin and lock; settings kept in the file only, such
  as `limits.registry_max_finished_flows`, are left out. The app's settings
  are built from it, and
  `humanitl config catalog [--project PATH] [--language en|de]` prints it.
- One install script for every system:
  `curl -fsSL https://humanitl.de/install | sh` (Debian and Ubuntu through
  the APT repository, Fedora and RHEL through the `.rpm`, Arch through an
  AUR helper, other Linux through the tarball into `~/.local`, macOS
  through the `.dmg`). It checks every download before the first `sudo`,
  shows its plan and asks once before it runs the steps (`--yes`,
  `--dry-run`), and on macOS never removes
  the quarantine: you allow the app with "Open Anyway". aarch64 Linux and
  Windows are not covered.
- `curl -fsSL https://humanitl.de/uninstall | sh` removes Humanitl the way
  it came: it finds the package, the archive of the install script or the
  macOS app, stops while an agent session runs, removes the background
  service with `humanitl daemon uninstall`, then the program and, on its own
  question, the APT source. Your data stays unless `--purge` is given, which
  lists every location with its size and asks first.
- `humanitl config paths` prints the directories that hold your data, the
  list `--purge` deletes from.
- New audit record kinds: `flow.failed` (a request whose way to the target
  failed, with its `upstream_*` reason and nothing of the request),
  `audit.events_dropped` (the audit sink fell behind and lost events; counts
  only; a failed request lost in such a gap leaves no `flow.failed`, only
  this count), `sandbox.door_capped` (the kernel level's connection cap was
  hit), `agent.credential_writeback` (with the SHA-256 of both files, never
  their content) and `projects.cleaned`. The kernel level's host check now also
  lands in the audit log as `isolation.check`.
- `limits.registry_max_finished_flows` (default 10,000, closed to project
  profiles) bounds the finished requests the daemon keeps in memory; held
  and running requests never count.
- `humanitl doctor` gains the line `rules`, which names every rule of
  `rules.yaml` that could not be read.
- `SANDBOX_055`: the kernel level's vsock device stopped answering, named
  instead of the generic `SANDBOX_013`.

### Changed

- The passthrough for the agent's model API pairs each method with its
  paths instead of allowing every listed method on every listed path:
  Claude Code POST on `/v1/messages` and `/v1/messages/count_tokens`; Codex
  POST on `/responses` and GET on `/models`; agy POST on
  `models/{id}:generateContent` and `:streamGenerateContent` and GET on the
  model list; OpenCode and pi POST on the inference endpoints and GET on
  `/v1/models` and Ollama's `tags`, `ps` and `version`, and both methods
  only on paths you add with `llm.passthrough_paths`. The security
  statement only narrows.
- One unreadable rule in `rules.yaml` no longer discards every rule: the
  others apply, and the bad entry is reported with field, line and reason
  (start log, Rules screen, `humanitl rules list`, `humanitl doctor`) and
  kept in place on every write. It fails closed, in two cases. If the
  error lies elsewhere (`expires`, `id`, an unknown key) and the rule's
  action and match can be read, the rule keeps its action with exactly its
  match, so a `block` still blocks. If the action or the match cannot be
  read, a `block`, `ask` or `redact` rule becomes `ask` for its host, or for
  every host and address when the host cannot be read. Only an unreadable
  `allow` rule is left out. A file that cannot be read as a whole (YAML,
  top-level key, `version`, `disabled_bundled`) is still rejected entirely.
- When the decision proxy or the target behind it closes the connection
  without an answer, the agent's 502 says so (reason
  `upstream_proxy_closed`) instead of reporting a Humanitl block with
  `upstream_connect`. A proxy's own answer, such as Burp's 200 page for a
  dropped request, still cannot be told apart from a relayed one.
- `resolver.test_ca` must be an absolute path whenever it is set, with or
  without `--allow-test-ca`; a relative path now stops the daemon from
  starting (`CONFIG_012`) instead of being ignored with a warning.
  `humanitl config set` and the settings in the app now refuse such a value
  before writing, and so a `resolver.nameserver` that is no address or
  `address:port` (`CONFIG_003`), which already stopped the start. They
  refuse any other key while the file holds a value the daemon cannot start
  with, except the repair of that very key. A URL with a reserved example
  host (such as `https://api.example.com/v1`) is written with a warning
  that it will not answer without `resolver.overrides`.
- A start without a project folder is refused with `SANDBOX_053`; the
  daemon no longer falls back to its own working directory.
- `humanitl run` and `humanitl go` send work, ask and sandbox mode only when
  given on that call, so the folder's project choice applies otherwise.
  `--sandbox-min-isolation` (also from the environment or a `--config`
  file) reaches the daemon and can only raise the floor.
- `humanitl sandbox plan` and `humanitl projects proposal` apply the same
  session values and project choice as the start, so the preview shows the
  plan the start would take or refuses as the start would. The project
  choice also applies to `humanitl sandbox image pull`.
- In an interface language other than English, the app shows the
  translated cause of a finding; the daemon's English sentence stays
  available under "Original message (untranslated)".
- A suggested fix that changes a setting always carries a value
  `humanitl config set` accepts; where only you can supply the value, the
  app opens the field instead.
- The kernel level's helpers run only their own programs: its unit
  executes nothing outside a list of files, and each helper's jail refuses
  new user namespaces, `execveat` and executable memory files (the
  emulator keeps its guest memory). The
  bubblewrap prerequisite of the kernel level now asks for
  `--disable-userns`, `--remount-ro` and `--seccomp`.
- A disposable session on the kernel level lays the profile's masks over
  the project inside the guest as the namespace level does, and the layer's
  file service accepts only `user.overlay.*` extended attributes.
- Dates and times are handled by `jiff` instead of `chrono`. Stored data
  keeps its format; error texts for a time the CLI cannot parse change, and
  instants beyond the year 9999 show as `-`.

### Fixed

- On macOS, a name that the case-insensitive volume folds to a masked path
  (a Kelvin sign for `k`, for example) no longer escapes the mask of a
  disposable clone.
- The kernel level removes its `humanitl-vm-*` directories under
  `$XDG_RUNTIME_DIR` when a session ends and sweeps those of ended daemons
  at start.
- The flow registry and the audit queue no longer grow without bound over
  a long session; a full audit queue makes the sender wait, it never drops
  a record.
- The history no longer loses a request that arrived while a page was
  loading.
- `humanitl doctor` shows `virtio_fs` as not measured when the kernel image
  is missing, instead of repeating the kernel line's failure.
- The settings' backend row shows a stale list as pending after a project
  change, gives reasons and commands the full row width, and keyboard focus
  and Tab keep working while the backend choice is locked.

### Security

- The README's side-channel table and `docs/SECURITY.md` name the depot's
  credential file as a declared side channel; the threat model (K-36)
  covers the depot's maintenance runs, the write-back guard and the
  encryption, whose limit is that the daemon decrypts for every session.
- A Codex package is bound to its checked archive by the maintenance run,
  not by the daemon, which has no tar reader of its own yet; documented in
  `docs/SECURITY.md` and K-36.
- The kernel level still lets code that a taken-over helper already runs in
  its own memory do what that helper may do; documented in K-33.
- `proxy_resolve = "humanitl"` binds only a decision proxy that connects to
  the address in `CONNECT`; Burp Suite resolves the name again, so the Burp
  guide recommends `"proxy"`. The guide now rests on a trial with Burp Suite
  Community Edition 2026.11.2.
- `doctor-probe.json` stores a hash of the stored probe start instead of
  the program's path, which could name a private folder.
- `chrono` (RUSTSEC-2026-0543, unmaintained) is no longer a dependency, and
  its exception is gone.

### Upgrade notes

- Restart the daemon after upgrading:
  `systemctl --user restart humanitld.service`, `humanitl daemon install`
  for archive and AppImage installs, or `humanitl daemon restart` after
  replacing the macOS app. A CLI that needs a newer daemon names
  the restart (`CLI_004`).
- A relative `resolver.test_ca` now stops the daemon from starting. Fix it
  with `humanitl config set resolver.test_ca /absolute/path` or remove the
  key.
- A `rules.yaml` with an unreadable entry now loads its readable rules,
  where 0.4 discarded the whole file. Check `humanitl doctor` (line
  `rules`): until the entry is repaired, an unreadable rule whose action
  and match can be read keeps its action, one whose action or match cannot
  be read holds its host (or every host) for a decision, and a change that
  would put a rule above it is refused with `RULES_009`.
- The narrower passthrough holds a request that 0.4 passed only because
  its method was allowed on another listed path, such as POST on
  `/v1/models` with OpenCode or pi. If an agent needs such a request, add
  its path to `llm.passthrough_paths` or decide it with a rule.
- A start without a project folder (`SANDBOX_053`), such as the app opened
  from a launcher, now needs a folder: run `humanitl go` or `humanitl run`
  in the folder, or pass `--work DIR`.
- The kernel level needs a bubblewrap with `--disable-userns`,
  `--remount-ro` and `--seccomp`; `humanitl doctor` names a missing one.
  Empty `humanitl-vm-*` directories left by earlier versions carry no lock
  and are never swept; remove them once with
  `rmdir /run/user/$(id -u)/humanitl-vm-*`.
- The recorder database gains the project register and is migrated on the
  first start.

## [0.4.1] - 2026-11-17

Sessions start again under the packaged user unit. A patch release: no
change to the configuration, the protocol or the rule format.

### Fixed

- Under the packaged user unit of 0.4.0, every session the daemon started
  failed with `SANDBOX_049` (mount table differs from the plan), and the
  kernel level reported its modules missing with `SANDBOX_045`. The unit's
  `ProtectKernelModules=yes` hid `/usr/lib/modules` behind a mount that
  bubblewrap carried into the sandbox. The unit no longer sets it; the
  module system calls stay denied (`SystemCallFilter=~@module`).
  `humanitl sandbox check` from a terminal was not affected (HUM-529).
- `SANDBOX_049` names the mounts outside the plan and no longer suggests
  `sandbox.backend = auto`, which could not help; `SANDBOX_045` suggests a
  reboot when an upgrade removed the running kernel, instead of installing a
  package that is already there.
- `humanitl doctor`, `humanitl run` and `humanitl go` print a finding once,
  not twice.

Upgrading from 0.4.0: update the package, then run
`systemctl --user daemon-reload && systemctl --user restart humanitld.service`.
Archive and AppImage installs run `humanitl daemon install` instead. An
override `ProtectKernelModules=no` made by hand can be removed with
`systemctl --user revert humanitld.service`.

## [0.4.0] - 2026-11-17

A decision proxy of your own behind Humanitl, a one-command start, and a
clear notice when a cloud model receives what the agent reads. The protocol
and the configuration gain fields (protocol 1.43), so this is a minor
version.

### Added

- `humanitl go`: one command starts a disposable session and lands in the
  agent's terminal, with a short spinning-fist splash while the sandbox
  starts (`terminal.splash`).
- Decision proxy (opt-in): allowed requests can leave through an
  intercepting proxy of your choice, such as mitmproxy, instead of going
  direct (`egress.proxy`, `egress.proxy_ca`, `egress.proxy_auth_ref`,
  `egress.proxy_resolve`, `egress.proxy_response_timeout_secs`). By default
  the proxy resolves names and Humanitl sends `CONNECT host:port`, still
  refusing local names and private addresses before the proxy;
  `proxy_resolve = "humanitl"` resolves and checks in Humanitl first.
  Configure it in the app (Settings › Decision proxy) or with
  `humanitl egress status|check|auth`. Without `egress.proxy` nothing
  changes.
- Ask mode `upstream` (`hold.ask_mode = "upstream"`, needs `egress.proxy`):
  a request no rule decides goes to that proxy unheld, and the proxy
  decides. Block rules stay final, `redact` rules still hold in Humanitl,
  and a request with a recognised secret never reaches the proxy while
  `hold.hard_block_checksum_secrets` is on. History shows such requests as
  "Forwarded" with the proxy's answer; `humanitl sessions` and
  `humanitl sandbox plan` show who decides.
- Guide: mitmproxy as the decision proxy behind Humanitl, tried with
  mitmproxy 12.3.1
  ([`docs/guides/decision-proxy-mitmproxy.md`](docs/guides/decision-proxy-mitmproxy.md)).
- Cloud inference notice: when the agent's model runs at a provider outside
  this machine, Humanitl says once per agent and provider that what the
  agent reads goes to that provider, asks before the first start, and keeps
  an orange tag at the top of the session, an orange line in the CLI and a
  `humanitl doctor` row. Local endpoints get none; mark a model server as
  local with `llm.servers.NAME.local = true`.

### Changed

- The security statement in the README now says that every request is
  approved by a rule, by you, or by your decision proxy, and names the
  limits of the proxy mode in `docs/SECURITY.md` and the threat model.
- The recorder database gains a column for proxy decisions; it is migrated
  on the first start.
- The app refuses to start a session against a daemon older than this
  version and names the restart.

### Security

- Website dependencies: `astro` 7.4.12 fixes GHSA-r3h5-4585-7x3w and
  GHSA-mh32-jxcr-mh9f. humanitl.de is a static site, so neither applied to
  it.
- `chrono` was reported as unmaintained (RUSTSEC-2026-0543), with no known
  vulnerability; it is accepted until 2027-01-17 while the move to `jiff`
  is prepared.

## [0.3.0] - 2026-11-15

Fixes from a review of the whole tool, most of them in the kernel level. The
protocol gains one field (`ImagePull.plan`), so this is a minor version.

### Fixed

- Kernel level: input over the terminal stream travels under credit and is
  never dropped when the guest reads slowly; a shell whose open failed is
  closed and its process group killed in the guest after a short grace;
  window size changes and closes no longer wait on a busy stream.
- `humanitl sandbox image pull` and the app pull the image for the backend
  of the session (`--backend`, the project profile), not always the
  configured one; the fix the CLI proposes repeats the reference and the
  backend.
- The host limits of a backend (CPUs, memory) are checked when that backend
  starts, not when the configuration loads, so a setting meant for another
  machine no longer breaks every start.
- Setting fixes propose values without TOML quotes, in the form
  `humanitl config set` takes.
- `humanitl doctor` and the backend list answer within the app's deadline;
  a backend still being checked says so (`DOCTOR_012`) instead of timing out.
- A cached doctor probe no longer outlives a change of its inputs: another
  kernel image, kernel config, module list, program or runtime directory
  probes again.
- The app keeps the backend section in place while the list for a newly
  chosen backend loads, instead of collapsing it.

## [0.2.0] - 2026-11-15

Two more sandbox backends on Linux, each chosen by a person and never by
`auto`, which stays bubblewrap.

### Added

- The kernel level: `sandbox.backend = "qemu"` or `--backend qemu` runs the
  agent in a QEMU micro VM with a guest kernel of its own, from Debian
  packages only (`qemu-system-x86`, `virtiofsd`, `vhost-device-vsock`, which
  the packages suggest). The three guarantees are held on the host and stay
  intact with root in the guest: one vsock door to the proxy, no network
  device, the checked project folder pinned by descriptor. A host check
  inspects every process, descriptor, socket and share of the session's unit
  before the agent starts; the unit has fixed limits for descriptors, memory
  and tasks. Disposable sessions work in the guest. It is the only backend
  that meets `sandbox.min_isolation = "kernel"`. Admitted after the escape
  suite with root in the guest was green on `main` in ten consecutive CI runs
  with KVM; see `docs/SECURITY.md`, section 14.
- Podman as a second backend at the plain level (rootless, `crun`), started
  through the user's service manager, optionally from an image pinned by
  digest (`humanitl sandbox image pull`, cancellable, credentials only from a
  file of the adapter).
- `sandbox.backend` and `sandbox.min_isolation` (`policy`, `namespaces`,
  `kernel`): the strictest floor over all layers wins, a chosen backend never
  falls back to another one.
- `humanitl sandbox backends` lists each backend with its isolation level and
  availability; the app chooses the backend in the settings and per start,
  with its level and the reason when it cannot run.
- `humanitl doctor` has lines per backend, one line per missing prerequisite,
  and an opt-in probe start (`--probe`).

### Changed

- The shim compares the mount table and the checked folders with the plan
  before the agent starts, under every backend.
- `sandbox argv` and `-v` withhold hidden values unless asked.
- A disposable sandbox is refused, and `auto` runs direct, when the project
  folder folds names by case (casefold, vfat, exFAT, HFS, cifs), so a masked
  path cannot be reached under another spelling.
- The earlier Podman runtime `krun` is gone; a configuration that names it is
  refused when it loads (`CONFIG_023`).

### Fixed

- Podman hides the host's `/sys` and ignores the user's `mounts.conf`, like
  bubblewrap; a container whose client ends without a stop is removed at once.

## [0.1.0] - 2026-11-11

The first release. Compared with the 0.0.x pre-releases, from the first public one, 0.0.1, to the
last, 0.0.21:

### Added

- macOS (Apple Silicon and Intel): a Seatbelt sandbox, the daemon as a launchd
  agent, a menu bar item and notifications for held requests, and a disk image
  and a zip in every release.
- The disposable sandbox: the agent works on an overlay of the project folder;
  the app and the CLI show the diff, apply selected changes or discard them. It
  is the default where the system supports it (`sandbox.mode = "auto"`).
- pi as a second agent next to OpenCode, with web search and fetch through the
  proxy; both agents learn that a held request is slow on purpose and do not
  give up while it waits.
- Several saved model servers, shown as a list with the chosen server's
  settings beside it: one default plus assignments per project or session
  profile, `humanitl run --llm NAME`, and a one-time confirmation for a
  project that picks a server other than the default.
- One project folder, chosen once, shared by the app and the CLI.
- Updates from inside the app on Linux and macOS, from a daily check of the
  GitHub releases (`update.check`, on by default), with an Ed25519-signed
  manifest; APT and dnf installations update through their package manager.
- Packages: an AppImage, an RPM for Fedora and openSUSE, the AUR package
  `humanitl-bin`, and a `.deb` with a socket-activated, hardened user unit
  that replaces a running daemon on update.
- Intercept: pause before sending while findings are open, pause the whole
  intercept from the header, and an "Edited" marker on changed requests in the
  queue and the history.
- Audit: a screen with chain status, record table, export and retention,
  `audit.max_bytes`, and a trail of findings that were sent on purpose.
- Sandbox terminal: several shells as tabs, a second shell in a running
  sandbox, `humanitl sandbox attach` that detaches with Ctrl+A d, copy and
  paste, zoom, full window, and a floating or docked terminal.
- The daemon can trust the system certificate store towards destinations.
- Resource limits and backpressure in the proxy.
- Settings as a searchable overlay, with a "Keyboard shortcuts" category that
  lists every shortcut; German and English; the whole app scales with
  Ctrl+Plus, Ctrl+Minus and Ctrl+0.
- `humanitl config`, `humanitl audit` and `humanitl daemon` commands;
  `humanitl daemon install` sets up, refreshes and removes the service in one
  step.

### Changed

- New visual design: neutral greys, a yellow accent, orchid for held requests,
  one layout grid, a single title bar, and a short onboarding instead of the
  setup screen.
- Saved settings take effect without restarting the daemon.
- With the hard block on, a request carrying a checksum-confirmed secret is
  held and leaves only edited, after a second scan finds no such secret in the
  edited version; `Allow` on the unchanged request is refused with `HOLD_004`.
- Release notes are in English and releases are regular GitHub releases, no
  longer marked as pre-releases.

### Fixed

- OpenCode reaches a model on loopback through the reserved name
  `llm.humanitl.internal`, and pi 1.x reaches a local model through a CONNECT
  tunnel that carries cleartext HTTP.
- Model endpoints behind a path prefix work; pasted endpoints and keys are
  cleaned up.
- Ctrl+C no longer quits OpenCode in the terminal; a lone modifier key no longer
  types a stray character.
- `humanitl daemon install` checks the systemd unit directory and sets aside a
  unit of its own that would hide the package's unit.
- The app shows "reconnecting" during a short daemon restart instead of an
  error, and a flow held before the first resync still reaches the queue.
- A few bytes of non-standard large-window brotli in a body no longer make the
  proxy reserve up to 1 GiB of memory; such a body is reported as not searched.

### Security

- PID 1 in the sandbox is the filtered, non-dumpable shim, and the shim closes
  descriptors the launcher leaked before it forks.
- The project folder is checked at every start and bound by descriptor, so it
  cannot be swapped between check and bind.
- Dot segments in a path can neither widen an `allow` rule nor slip past a
  `block` rule.
- Findings scan every gzip member and flag deflate bodies whose zlib and raw
  readings differ.
- A project profile can neither switch off the hard block nor shrink the
  recorded body; a rule suggestion that carries a masked secret is withheld.
- On macOS, the agent cannot replace its adapter files or reconfigure OpenCode
  from the project, and the session directory with its access key ends with
  the sandbox.
- The `/tmp` fallback for the runtime directory is checked for owner and mode.
- Dependency updates for security advisories in pulldown-cmark, tokio, rustls,
  rustls-webpki, webpki-roots, ctutils, rusqlite (bundled SQLite 3.54.1) and
  rustix.
