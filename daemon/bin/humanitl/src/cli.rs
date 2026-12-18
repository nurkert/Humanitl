//! Die Kommandozeile: `clap`-Struktur, Konfigurations-Flags aus dem Schema.
//!
//! Zwei Hälften, die zusammen eine Kommandozeile ergeben:
//!
//! - Die Unterkommandos und ihre eigenen Argumente stehen als `derive`-Typen
//!   hier ([`Cli`], [`Cmd`], [`SandboxCmd`] und die anderen). Sie ändern sich
//!   mit den Issues.
//! - Die Konfigurations-Flags entstehen aus dem JSON-Schema von
//!   `humanitl_config::Config` ([`config_args`]), ein Flag je Blattfeld. Sie
//!   ändern sich mit dem Schema, ohne dass hier etwas nachgezogen wird
//!   (ADR-011). Der Wert wandert unverändert als Paar `(Pfad, Text)` in
//!   `humanitl_config::Sources::cli`, und die Präzedenz Kommandozeile über
//!   Umgebung über Profil über Datei über Vorgabe entsteht dort, nicht hier.
//!
//! Ein paar Flags haben zusätzlich den kurzen Namen aus `CONVENTIONS.md` 3.8:
//! `--work` ist `--sandbox-work-dir`, `--ask` ist `--hold-ask-mode`, `--llm`
//! ist `--llm-endpoint`. Sie sind Zweitnamen desselben Arguments, nicht eigene
//! Argumente: sonst gäbe es zwei Wege, dasselbe Feld zu setzen, und eine Regel,
//! welcher gewinnt.
//!
//! `--profile` ist die Ausnahme und ein eigenes Argument ([`GlobalOpts::profile`]).
//! Was es benennt, entscheidet das Unterkommando: unter `humanitl sandbox` das
//! bwrap-Profil unter `profiles/sandbox/`, überall sonst das Profil der Sitzung
//! (HUM-066). Die Entscheidung fällt in [`crate::cmd::ProfileMeaning`], die
//! Begründung steht in `backlog/CONVENTIONS.md` 4.23.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::OnceLock;

use clap::builder::{PossibleValue, PossibleValuesParser, StyledStr};
use clap::{
    Arg, ArgAction, ArgMatches, Args, Command, CommandFactory, FromArgMatches, Parser, Subcommand,
};
use humanitl_config::schema;

/// Die Zweitnamen aus `CONVENTIONS.md` 3.8: `(Schema-Pfad, kurzes Flag)`.
pub const SHORT_FLAGS: &[(&str, &str)] = &[
    ("sandbox.work_dir", "work"),
    ("sandbox.work_mode", "work-mode"),
    ("hold.ask_mode", "ask"),
    ("llm.endpoint", "llm"),
    // Das Backend und die Laufzeit unter Podman für diesen Lauf (HUM-432);
    // `humanitl run` schickt beide als `cli_overrides`.
    ("sandbox.backend", "backend"),
    ("sandbox.podman.runtime", "podman-runtime"),
];

/// Die Gruppen, in denen `humanitl --help` die Unterkommandos zeigt
/// (GitHub #137). Jedes sichtbare Unterkommando steht in genau einer Gruppe;
/// der Test `every_command_is_in_one_group` hält das fest.
pub const COMMAND_GROUPS: &[(&str, &[&str])] = &[
    ("Start", &["go", "run", "app", "sandbox"]),
    // terms: keep: the names of the subcommands
    ("Decide", &["intercept", "rules", "egress"]),
    (
        "Inspect",
        &["sessions", "flows", "audit", "projects", "doctor"],
    ),
    (
        "Set up and maintain",
        &[
            // terms: keep: the names of the subcommands
            "setup", "settings", "config", "llm", "agents", "daemon", "update",
        ],
    ),
];

/// Die Zeile der Abkürzung `humanitl <agent>` in `humanitl --help`
/// (GitHub #242): Name und Text wie bei einem Unterkommando.
pub const AGENT_SHORTCUT_HELP: (&str, &str) = (
    "<agent>",
    "Same as humanitl go <agent>, such as humanitl claude",
);

/// Die letzte Zeile von `humanitl --help`: wo die lange Referenz steht.
pub const MORE_HELP: &str = "More: man humanitl (without a man database: humanitl --man),\n      \
                             humanitl help <command>, humanitl config schema";

/// Human-in-the-loop network moderation for AI agents.
#[derive(Debug, Parser)]
#[command(
    name = "humanitl",
    version,
    about = "Human-in-the-loop network moderation for AI agents",
    long_about = None
)]
pub struct Cli {
    /// Die Schalter, die vor und nach dem Unterkommando stehen dürfen.
    #[command(flatten)]
    pub global: GlobalOpts,
    /// Das Unterkommando.
    #[command(subcommand)]
    pub cmd: Cmd,
}

/// Die globalen Schalter.
#[derive(Debug, Clone, Args)]
pub struct GlobalOpts {
    /// Machine-readable output, one JSON value.
    #[arg(long, global = true)]
    pub json: bool,

    /// Read this config file instead of the usual one.
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Explain what is happening; repeat for more.
    #[arg(short = 'v', long, global = true, action = ArgAction::Count)]
    pub verbose: u8,

    /// Only the result, no notes.
    #[arg(short = 'q', long, global = true, conflicts_with = "verbose")]
    pub quiet: bool,

    /// Use this profile (or that sandbox profile).
    #[arg(long = "profile", global = true, value_name = "NAME")]
    pub profile: Option<String>,
}

/// Die Unterkommandos.
#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// Start a session here, or show what a profile resolves to.
    ///
    /// The session starts in the current directory.
    Run(RunArgs),

    /// Start an agent in a project folder and land in its terminal.
    ///
    /// When the agent ends, you choose which changes to keep. `humanitl go
    /// claude` starts Claude Code in the current folder; `humanitl claude` is
    /// the same command, with every switch of go, for every agent id that is
    /// not also the name of a command. At a terminal, an agent that is not
    /// installed or not signed in yet is offered first, with one question
    /// ([Y/n]): yes installs it in isolation, runs its sign-in and, on a
    /// computer that is not set up yet, finishes the setup with today's
    /// isolation level; then the agent starts. When the agent misses nothing,
    /// there is no question, and a computer that is not set up yet stays so
    /// until `humanitl setup` finishes it. Without a terminal or with --json
    /// nothing is offered or installed. A known project
    /// starts with the settings of this project. The first start in a new
    /// project shows one screen with the defaults of the start proposal:
    /// Enter starts with them, `a` customizes, Esc or q cancels (nothing is
    /// saved or started, exit 130); the choice is kept for the project, and
    /// the next start shows no screen. With --yes, --json or without a
    /// terminal there is no screen: one line on stderr names the defaults,
    /// they are saved, and the agent starts. The agent word and the switches
    /// hold for this start only and never change the stored settings of the
    /// project. This terminal is handed to the agent as soon as the session
    /// runs. While the session starts, a rotating fist is shown for at least
    /// one second (off with `terminal.splash = false`, without colour with
    /// `NO_COLOR`, never with --json or without a terminal). When the agent
    /// ends and changes wait in the working copy, the command lists them and
    /// asks whether to apply, discard or keep them for later.
    Go(GoArgs),

    /// Start, plan and check the sandbox.
    Sandbox {
        /// Was mit der Sandbox geschehen soll.
        #[command(subcommand)]
        cmd: SandboxCmd,
    },

    /// List, add, change, reorder, dry-run and reload rules.
    Rules {
        /// Was mit den Regeln geschehen soll.
        #[command(subcommand)]
        cmd: RulesCmd,
    },

    /// List and show recorded flows.
    ///
    /// The flows of this and earlier sessions.
    Flows {
        /// Was mit den Flows geschehen soll.
        #[command(subcommand)]
        cmd: FlowsCmd,
    },

    /// Show what every session is doing.
    ///
    /// Without a subcommand: one block per session with every field of its
    /// status (requests that wait for a decision, the last block, isolation
    /// level, folder mode, network mode, model server, agent, changes and
    /// passed deadlines), the line of the background service, and below it
    /// the mode line: who decides a request without a rule, with
    /// `hold.ask_mode = "upstream"` the decision proxy as `HOST:PORT` and
    /// who resolves names. Without a running session, the state and mode
    /// line of the one a start here would get. `watch` follows the status;
    /// `summary` shows what the agent left in the project during a session.
    Sessions {
        /// Was mit den Läufen geschehen soll; ohne Unterkommando die
        /// Moduszeile der Sitzung (HUM-512).
        #[command(subcommand)]
        cmd: Option<SessionsCmd>,
    },

    /// Verify and export the tamper-evident log.
    Audit {
        /// Was mit dem manipulationserkennbaren Protokoll geschehen soll.
        #[command(subcommand)]
        cmd: AuditCmd,
    },

    /// Show, set and edit the configuration.
    ///
    /// The resolved configuration and its schema.
    Config {
        /// Was mit der Konfiguration geschehen soll.
        #[command(subcommand)]
        cmd: ConfigCmd,
    },

    /// Install, check and restart the background service.
    Daemon {
        /// Was mit dem Dienst geschehen soll.
        #[command(subcommand)]
        cmd: DaemonCmd,
    },

    /// Check this machine: one line per precondition, with a fix.
    Doctor(DoctorArgs),

    /// Check for a newer Humanitl and install it.
    Update {
        /// Was mit dem Update geschehen soll.
        #[command(subcommand)]
        cmd: UpdateCmd,
    },

    /// Find, test and choose model servers and their keys.
    ///
    /// Find LLM servers in the local network, test one, store its access key
    /// and keep a list of saved servers.
    Llm {
        /// Was mit dem LLM-Server geschehen soll.
        #[command(subcommand)]
        cmd: LlmCmd,
    },

    /// Pause holding requests, resume it, or show whether it is paused.
    Intercept {
        /// Was mit dem Abfangen geschehen soll.
        #[command(subcommand)]
        cmd: InterceptCmd,
    },

    /// Show and check the decision proxy behind Humanitl.
    ///
    /// The decision proxy behind Humanitl (`egress.proxy`): show it, check
    /// the connection, store its credentials.
    Egress {
        /// Was mit dem Entscheidungs-Proxy geschehen soll.
        #[command(subcommand)]
        cmd: EgressCmd,
    },

    /// Show and manage agents installed in isolation.
    ///
    /// Where each agent comes from (this computer or installed in isolation),
    /// its installed version and login; set the source, install or update an
    /// agent in a maintenance sandbox, remove the isolated installation of an
    /// agent.
    Agents {
        /// Was mit den isoliert installierten Agenten geschehen soll.
        #[command(subcommand)]
        cmd: AgentsCmd,
    },

    /// List, show and clean up known projects.
    ///
    /// The project register: the projects the background service knows with
    /// their last start, agent and sessions, and what was chosen for one of
    /// them.
    Projects {
        /// Was mit dem Register geschehen soll.
        #[command(subcommand)]
        cmd: ProjectsCmd,
    },

    /// Open the start window of the desktop app, with a folder preselected.
    ///
    /// When an app is connected to the background service, the service hands
    /// it the folder and the app brings its window forward; otherwise this
    /// starts the app (`humanitl-app --project PATH` next to this program or
    /// on PATH, on macOS `open -a Humanitl`). A known project is marked under "Recent", a new
    /// folder gets the first-start screen. Nothing starts before "Start" in
    /// the window.
    ///
    /// Limits: on macOS an app that already runs without a connection to the
    /// background service only comes forward, without the folder preselected;
    /// on Linux such an app is not seen, and a second one starts.
    App(AppArgs),

    /// Show and change every setting in a full-screen view.
    ///
    /// It shows categories, search with `/`, the origin of each value, and
    /// values locked by your company read only. The view is rendered from the
    /// background service's settings catalog and writes through the same calls
    /// as the app. With --project, the values a start in that
    /// folder would get; there only the keys of the level This project can be
    /// changed. Secrets (access key, proxy credentials) are typed without echo
    /// and sent once. Without a terminal, or with --json, there is no view:
    /// use `humanitl config get` and `humanitl config set`.
    Settings(SettingsArgs),

    /// Set up Humanitl: isolation level, agents, install and sign-in.
    ///
    /// The same walk as the first start of the desktop app, on a full-screen
    /// view when stdin and stdout are a terminal: welcome, isolation level
    /// (the recommended one preselected), agents (the ones found on this
    /// computer marked, each from this computer or installed in isolation),
    /// install and sign-in, then the ready line with `humanitl go <agent>`.
    /// The level only ever raises the settings, never lowers them. An access
    /// key is typed without echo; a sign-in with a code runs in the agent's
    /// own login, where its page is printed, never opened. Esc, q and Ctrl+C end the walk: nothing is finished, and a
    /// running install keeps running in the background service (`humanitl
    /// agents status`). Without a terminal, or with --json, nothing is asked:
    /// the flags carry the choice, without --level the recommended level is
    /// taken, without --agent no agent is installed, and sign-in is left to
    /// `humanitl agents login <agent>`. On a machine already set up the
    /// command shows the state and asks whether to walk again; --again does
    /// it without asking. A bare `humanitl` on a terminal of a machine not set
    /// up offers this walk.
    Setup(SetupArgs),
}

/// Die Argumente von `humanitl setup` (GitHub #240).
#[derive(Debug, Default, Args)]
pub struct SetupArgs {
    /// The isolation level; without it the recommended one.
    #[arg(long, value_name = "LEVEL", value_parser = ["policy", "namespaces", "kernel"])]
    pub level: Option<String>,
    /// An agent to set up, such as `claude`; repeat for more.
    #[arg(long = "agent", value_name = "AGENT")]
    pub agents: Vec<String>,
    /// `host` or `depot` for the --agent before it; before any --agent, for all.
    ///
    /// `host` (the program on this computer) or `depot` (installed in
    /// isolation), for the --agent right before it; given before every
    /// --agent, for all of them. Without it an agent found on this computer
    /// stays there, any other is installed in isolation.
    #[arg(long = "source", value_name = "SOURCE", value_parser = ["host", "depot"])]
    pub sources: Vec<String>,
    /// Finish with the level of today and set up no agent.
    #[arg(long, conflicts_with_all = ["level", "agents", "sources"])]
    pub skip: bool,
    /// Walk again on a machine already set up, without asking first.
    #[arg(long)]
    pub again: bool,
    /// Die Quelle je `--agent` nach der Stellung auf der Kommandozeile:
    /// `(agent, quelle)`, die Quelle `None` ohne eigenes `--source`. Steht in
    /// [`parse`], `clap` kennt die Stellung nur in den `ArgMatches`.
    #[arg(skip)]
    pub paired: Vec<(String, Option<String>)>,
    /// Ein `--source` vor jedem `--agent`: die Quelle aller.
    #[arg(skip)]
    pub source_for_all: Option<String>,
}

impl SetupArgs {
    /// Ordnet jedes `--source` dem `--agent` davor zu, eines vor allen
    /// `--agent` allen. Steht für einen Agenten mehr als eines, gilt das
    /// letzte.
    fn pair(&mut self, matches: &ArgMatches) {
        let agents: Vec<(usize, &String)> = matches
            .indices_of("agents")
            .into_iter()
            .flatten()
            .zip(self.agents.iter())
            .collect();
        let sources: Vec<(usize, &String)> = matches
            .indices_of("sources")
            .into_iter()
            .flatten()
            .zip(self.sources.iter())
            .collect();
        let mut paired: Vec<(String, Option<String>)> = agents
            .iter()
            .map(|(_, agent)| ((*agent).clone(), None))
            .collect();
        for (at, source) in sources {
            match agents.iter().rposition(|(agent_at, _)| *agent_at < at) {
                Some(slot) => paired[slot].1 = Some(source.clone()),
                None => self.source_for_all = Some(source.clone()),
            }
        }
        self.paired = paired;
    }
}

/// Die Argumente von `humanitl settings` (GitHub #7).
#[derive(Debug, Args)]
pub struct SettingsArgs {
    /// Show and change the settings of this project (level This project)
    /// instead of your own for all projects (level Mine); relative to the
    /// current directory.
    #[arg(long, value_name = "PATH")]
    pub project: Option<PathBuf>,
}

/// Die Argumente von `humanitl app` (HUM-539).
#[derive(Debug, Args)]
pub struct AppArgs {
    /// The folder to preselect; `.` is the current directory. Without it, the
    /// start window without a preselection.
    pub path: Option<PathBuf>,
}

/// Die Unterkommandos von `humanitl projects` (HUM-532, ADR-0024).
#[derive(Debug, Subcommand)]
pub enum ProjectsCmd {
    /// List the known projects, the latest start first: name, folder, agent,
    /// last start, sessions, and whether a session runs or changes wait.
    Ls,
    /// Show one project by its folder: its entry and every key set for this
    /// project with the chosen value, the value that applies and its
    /// origin.
    Show {
        /// The project folder; relative to the current directory.
        path: std::path::PathBuf,
    },
    /// Delete recorded data of projects, after a plan.
    ///
    /// Clean up: the background service lists every item it would delete
    /// (recorded requests with their bodies, waiting changes of a session with
    /// a working copy, project settings, register entries) with size, and asks. Without a
    /// folder every project except what is in use. The project folder and the
    /// audit log are never deleted. Without a terminal it deletes only with
    /// --yes and otherwise ends with exit 1 and the plan.
    Clean {
        /// The project folders; relative to the current directory. None means
        /// every project.
        paths: Vec<std::path::PathBuf>,
        /// Only requests older than this many days, and the choice and entry
        /// of projects not started for so long.
        #[arg(long, value_name = "DAYS")]
        older_than: Option<u32>,
        /// Also discard changes not yet applied.
        ///
        /// Also discard changes of a session with a working copy that wait for apply or
        /// discard. Changes not applied are lost for good.
        #[arg(long)]
        include_waiting_changes: bool,
        /// Only the sessions that belong to no project.
        #[arg(long, conflicts_with_all = ["paths", "include_waiting_changes"])]
        unassigned: bool,
        /// Delete without asking.
        #[arg(long)]
        yes: bool,
    },
    /// Forget a project: its stored project settings and its register entry,
    /// shown as a plan and asked first. Recorded requests stay.
    Forget {
        /// The project folder; relative to the current directory.
        path: std::path::PathBuf,
        /// Forget without asking.
        #[arg(long)]
        yes: bool,
    },
    /// Show the start proposal for a folder: every field of the first-start
    /// screen (agent and its source, folder mode, isolation, ask mode, model
    /// server, profile) with its options, the default, and why an option is
    /// not available. The defaults are the start that would happen without
    /// a screen. Nothing is saved.
    Proposal {
        /// The project folder; relative to the current directory. Without
        /// it, the current directory.
        path: Option<std::path::PathBuf>,
    },
}

/// Die Unterkommandos von `humanitl agents key` (GitHub #199).
#[derive(Debug, Subcommand)]
pub enum AgentKeyCmd {
    /// Whether the agent has its own key, and where it lies.
    Status {
        /// The agent, such as `claude`.
        agent: String,
    },
    /// Store the agent's own key. It is read from stdin, never from the
    /// command line; at a terminal the input is hidden.
    Set {
        /// The agent, such as `claude`.
        agent: String,
    },
    /// Remove the agent's own key and its reference; the agent falls back
    /// to `llm.api_key_ref`.
    Remove {
        /// The agent, such as `claude`.
        agent: String,
    },
}

/// Die Unterkommandos von `humanitl agents` (HUM-518, ADR-0023).
#[derive(Debug, Subcommand)]
pub enum AgentsCmd {
    /// Show every agent, or one: its source with origin or company lock, the
    /// installed version and signature, whether it is logged in, its size.
    /// No agent installed in isolation is started for this.
    Status {
        /// Only this agent, such as `claude`.
        agent: Option<String>,
        /// Ask each installed agent's vendor for its current version first,
        /// only for the version, no download (GitHub #203). Without it, a
        /// request leaves only when `agents.auto_update` is `notify` or
        /// `install`, at most once a day.
        #[arg(long)]
        check: bool,
    },
    /// An agent's own access key: status, set from stdin, remove.
    ///
    /// The agent's own access key, `agents.<id>.api_key_ref`: a session of
    /// this agent gets it instead of `llm.api_key_ref` and speaks to the
    /// agent's own provider. The key is read from stdin, never from the
    /// command line; at a terminal the input is hidden. Only for an agent
    /// that does not reach a model through the model server alone.
    Key {
        /// What to do with the key.
        #[command(subcommand)]
        cmd: AgentKeyCmd,
    },
    /// Set where an agent comes from: `host` (on this computer) or `depot`
    /// (installed in isolation), the key `agents.<id>.source`. Switching back
    /// to `host` keeps the isolated installation.
    Source {
        /// The agent, such as `claude`.
        agent: String,
        /// `host` or `depot`.
        #[arg(value_parser = ["host", "depot"])]
        source: String,
    },
    /// Remove the isolated installation of an agent with its program, configuration and
    /// login; refused while a session uses it. The source stays as it is.
    Remove {
        /// The agent, such as `claude`.
        agent: String,
        /// Do not ask.
        #[arg(long)]
        yes: bool,
    },
    /// Install an agent in isolation, in a maintenance sandbox: no project,
    /// only the vendor's hosts without a hold, nothing downloaded runs on the
    /// host. Shows the terminal of the installation. The version is
    /// pinned; only `update` changes it.
    Install {
        /// The agent, such as `claude`.
        agent: String,
        /// The version; without it the vendor's current one.
        #[arg(long)]
        version: Option<String>,
        /// Do not ask.
        #[arg(long)]
        yes: bool,
    },
    /// Update an agent installed in isolation, in a maintenance sandbox, or
    /// switch back to a version its isolated installation still holds
    /// (`--version`). Running sessions
    /// keep their version; the next one starts the new.
    Update {
        /// The agent, such as `claude`.
        agent: String,
        /// The version; without it the vendor's current one.
        #[arg(long)]
        version: Option<String>,
        /// Do not ask.
        #[arg(long)]
        yes: bool,
    },
    /// Log an agent installed in isolation in, in a maintenance sandbox with
    /// that program and no project: only its login hosts pass without a hold,
    /// and only the credential file, checked by the guard, goes back into the
    /// isolated installation. Shows the terminal of the login; every session after it starts
    /// logged in. Claude Code signs in with a subscription: the login run starts
    /// `claude setup-token`, and the background service keeps the token it
    /// prints in the keyring, masked in the terminal.
    Login {
        /// The agent, such as `claude`.
        agent: String,
        /// Open the login URL in a browser on this computer.
        ///
        /// Open the login URL in the browser of this machine once the agent
        /// prints it. Only a URL to one of the adapter's login hosts is ever
        /// opened; any other is shown, never opened.
        #[arg(long)]
        open: bool,
        /// Do not ask.
        #[arg(long)]
        yes: bool,
    },
    /// Pass the login callback URL from the browser to the agent.
    ///
    /// Deliver the callback URL from the browser's address bar into the
    /// running login, where the agent waits for it on its own loopback. Only
    /// exactly the agent's callback (`http://localhost:<port><path>?...`) is
    /// delivered, inside the sandbox; no port is forwarded. Not under
    /// Seatbelt (macOS): there only the device flow works.
    Callback {
        /// The agent, such as `codex`.
        agent: String,
        /// The URL from the browser's address bar.
        url: String,
    },
    /// Remove an agent's stored sign-in: the token of a subscription
    /// sign-in from the keyring and the credential file of its isolated
    /// installation. The next session starts without it; a running one keeps
    /// what it has.
    Logout {
        /// The agent, such as `claude`.
        agent: String,
    },
    /// Cancel the running install, update, sign-in or configuration run of
    /// an agent: its sandbox ends and nothing is taken over; the isolated
    /// installation stays as it was. Without a running run nothing changes.
    Cancel {
        /// The agent, such as `claude`.
        agent: String,
    },
    /// Change an agent's configuration: the agent runs on a writable copy of
    /// its configuration without a project; afterwards the changed files are
    /// listed, keys that run commands highlighted, and taken over only after
    /// confirmation.
    Config {
        /// The agent, such as `claude`.
        agent: String,
        /// Only list the configuration as it is, with its keys that run
        /// commands.
        #[arg(long, conflicts_with_all = ["accept", "discard", "yes"])]
        show: bool,
        /// Take over the waiting changes of a configuration run.
        ///
        /// Take over the changes of a configuration run that waits for a
        /// confirmation.
        #[arg(long, conflicts_with = "discard")]
        accept: bool,
        /// Discard the waiting changes of a configuration run.
        ///
        /// Discard the changes of a configuration run that waits for a
        /// confirmation.
        #[arg(long)]
        discard: bool,
        /// Do not ask before the configuration run, and take its changes over
        /// without asking.
        #[arg(long)]
        yes: bool,
    },
}

/// Die Unterkommandos von `humanitl egress` (HUM-511).
#[derive(Debug, Subcommand)]
pub enum EgressCmd {
    /// Show the decision proxy as config.toml names it, the way out the
    /// running background service takes, and whether credentials are stored.
    Status,
    /// Open a tunnel through `egress.proxy` to a fixed target (example.com:443)
    /// and the TLS handshake in it, as config.toml says now. Sends no
    /// request, so nobody has to decide anything at the proxy.
    Check,
    /// Store or remove the credentials of the decision proxy.
    Auth {
        /// Was mit den Zugangsdaten geschehen soll.
        #[command(subcommand)]
        cmd: EgressAuthCmd,
    },
}

/// Die Unterkommandos von `humanitl egress auth` (HUM-511).
#[derive(Debug, Subcommand)]
pub enum EgressAuthCmd {
    /// Store the proxy credentials in the system keyring.
    ///
    /// Store USER:PASSWORD in the system keyring and set
    /// `egress.proxy_auth_ref`. Read from stdin, never from the command line;
    /// at a terminal the input is hidden.
    Set,
    /// Remove the credentials and `egress.proxy_auth_ref`.
    Remove,
}

/// Die Unterkommandos von `humanitl intercept` (HUM-407).
#[derive(Debug, Subcommand)]
pub enum InterceptCmd {
    /// Show whether holding is on or paused, and since when.
    Status,
    /// Pause holding until you resume it, the next session starts or
    /// the background service stops.
    ///
    /// While paused, a request that would wait for your decision goes out
    /// at once instead of waiting, and is recorded with the reason
    /// "paused". When nobody is asked (--ask none) nothing waits, and the
    /// pause changes nothing.
    /// Block rules, the hard block on verified secrets, the sandbox and the
    /// recording stay. The agent in the sandbox is not told. No setting
    /// makes the pause permanent.
    Pause,
    /// Resume holding: every request no rule decides waits again.
    Resume,
}

/// Die Unterkommandos von `humanitl llm`.
#[derive(Debug, Subcommand)]
pub enum LlmCmd {
    /// Search the local /24 for OpenAI-compatible servers and Ollama.
    ///
    /// Connection attempts only, to four ports, and only when you ask for it.
    /// Nothing is written and no credentials are sent.
    Discover {
        /// The network to search, as CIDR; without it, the local /24 of the
        /// default route. Never wider than a /24.
        #[arg(long, value_name = "CIDR")]
        subnet: Option<String>,

        /// A port to ask, repeatable; without it 11434, 1234, 8000 and 8080.
        #[arg(long, value_name = "PORT")]
        port: Vec<u16>,
    },

    /// Ask one endpoint what it is: which API answered, its models, how long.
    ///
    /// GET requests in the background service for the model list of the endpoint (and
    /// /api/tags first on a plain Ollama server without a path prefix), no
    /// credentials and no redirects. Nothing goes through the sandbox.
    Test {
        /// The address as it would stand in `llm.endpoint`.
        #[arg(value_name = "URL")]
        url: String,

        /// Deadline for the whole probe; without it the background service's default.
        #[arg(long = "timeout-ms", value_name = "N")]
        timeout_ms: Option<u32>,

        /// Send the stored access key along, if URL has the origin of
        /// llm.endpoint; the background service never gives it to another address.
        #[arg(long = "with-key")]
        with_key: bool,

        /// With --with-key: use the key of this saved server.
        ///
        /// With --with-key: the key of this saved server instead of the
        /// active one, sent only if URL has the origin of that server.
        #[arg(long, value_name = "NAME", requires = "with_key")]
        server: Option<String>,
    },

    /// The access key of the LLM endpoint, kept in the system keyring.
    ///
    /// The key never stands in config.toml, on a command line, in a log or in
    /// the recording; the configuration file carries only a reference to it.
    Key {
        /// The saved server whose key is meant; without it, the active one.
        #[arg(long, value_name = "NAME", global = true)]
        server: Option<String>,

        /// What to do with the key.
        #[command(subcommand)]
        cmd: KeyCmd,
    },

    /// Saved model servers: endpoint, models and access key per entry.
    ///
    /// The active server is what `llm.endpoint`, `llm.models` and
    /// `llm.api_key_ref` show; only its address gets the stored key. A switch
    /// applies to the next session, a running session keeps its server.
    Server {
        /// What to do with the servers.
        #[command(subcommand)]
        cmd: ServerCmd,
    },
}

/// Die Unterkommandos von `humanitl llm server` (HUM-289).
#[derive(Debug, Subcommand)]
pub enum ServerCmd {
    /// List the saved servers; the active one is marked.
    Ls,

    /// Save a server; its key follows with `humanitl llm key set`.
    ///
    /// Save a server. Its key follows with `humanitl llm key set --server NAME`.
    Add {
        /// 1 to 32 characters a-z, 0-9, - and _.
        #[arg(value_name = "NAME")]
        name: String,

        /// The address as it would stand in `llm.endpoint`.
        #[arg(value_name = "URL")]
        url: String,

        /// A model of this server, repeatable; the first is the default.
        #[arg(long, value_name = "MODEL")]
        model: Vec<String>,

        /// Make it the active server right away.
        #[arg(long = "use")]
        activate: bool,

        /// Count it as local, though its name looks public.
        ///
        /// Mark it as a server in your own network whose name looks public:
        /// it counts as local, also under `llm.cloud = block`.
        #[arg(
            long,
            value_name = "BOOL",
            num_args = 0..=1,
            require_equals = true,
            default_missing_value = "true"
        )]
        local: Option<bool>,
    },

    /// Make a server the active one, from the next session on.
    Use {
        /// The saved server.
        #[arg(value_name = "NAME")]
        name: String,
    },

    /// Rename a server. Its key stays where it is.
    Rename {
        /// The saved server.
        #[arg(value_name = "NAME")]
        name: String,

        /// The new name.
        #[arg(value_name = "NEW")]
        new_name: String,
    },

    /// Remove a server and, unless --keep-key, its key from the keyring.
    Rm {
        /// The saved server.
        #[arg(value_name = "NAME")]
        name: String,

        /// The server to use afterwards; required for the active server
        /// while there are others.
        #[arg(long = "use", value_name = "NEXT")]
        replacement: Option<String>,

        /// Leave the key of the server in the keyring.
        #[arg(long = "keep-key")]
        keep_key: bool,
    },

    /// Change the address or models of a saved server.
    ///
    /// Change the address or the models of a saved server without making it
    /// the default. Its key stays and goes only to its own address.
    Edit {
        /// The saved server.
        #[arg(value_name = "NAME")]
        name: String,

        /// The new address, as it would stand in `llm.endpoint`.
        #[arg(long, value_name = "URL")]
        url: Option<String>,

        /// The models, repeatable; the first is the default. Replaces the
        /// list; without it the models stay.
        #[arg(long, value_name = "MODEL", conflicts_with = "no_models")]
        model: Vec<String>,

        /// Remove every model of the server.
        #[arg(long = "no-models")]
        no_models: bool,

        /// Count it as local, though its name looks public.
        ///
        /// Mark it as a server in your own network (`--local`) or remove the
        /// mark (`--local=false`); without it the mark stays while the
        /// address keeps its origin.
        #[arg(
            long,
            value_name = "BOOL",
            num_args = 0..=1,
            require_equals = true,
            default_missing_value = "true"
        )]
        local: Option<bool>,
    },

    /// Let a profile or a project use a saved server. A project's
    /// choice made here counts as confirmed for that folder.
    // Die Zeile, die `clap` aus der Gruppe baut, ist breiter als 80 Spalten;
    // zwei Zeilen sagen dasselbe (GitHub #137).
    #[command(
        override_usage = "humanitl llm server assign [OPTIONS] --profile <PROFILE> <NAME>\n       \
                                humanitl llm server assign [OPTIONS] --project [<DIR>] <NAME>"
    )]
    Assign {
        /// The saved server.
        #[arg(value_name = "NAME")]
        name: String,

        /// What uses it: a profile or a project folder.
        #[command(flatten)]
        target: AssignTarget,
    },

    /// Remove the server a profile or a project uses; it then uses
    /// the default.
    #[command(
        override_usage = "humanitl llm server unassign [OPTIONS] --profile <PROFILE>\n       \
                                humanitl llm server unassign [OPTIONS] --project [<DIR>]"
    )]
    Unassign {
        /// What uses a server now.
        #[command(flatten)]
        target: AssignTarget,
    },

    /// Confirm the saved server the project in a folder chooses, so that a
    /// session there starts with it.
    Confirm {
        /// The saved server the project chooses.
        #[arg(value_name = "NAME")]
        name: String,

        /// The project folder; the current directory without it.
        #[arg(long, value_name = "DIR")]
        project: Option<std::path::PathBuf>,
    },
}

/// Wem `llm server assign` und `unassign` einen Server zuordnen (HUM-405).
#[derive(Debug, clap::Args)]
#[group(required = true, multiple = false)]
pub struct AssignTarget {
    /// A profile (`profiles/<name>.toml`).
    #[arg(long, value_name = "PROFILE")]
    pub profile: Option<String>,

    /// A project folder; the current directory when given without a value.
    #[arg(long, value_name = "DIR", num_args = 0..=1, default_missing_value = ".")]
    pub project: Option<std::path::PathBuf>,
}

/// Die Unterkommandos von `humanitl llm key` (HUM-140).
#[derive(Debug, Subcommand)]
pub enum KeyCmd {
    /// Whether a key is stored, and where: system keyring or 0600 file.
    Status,

    /// Store the key. It is read from stdin, never from the command line;
    /// at a terminal the input is hidden.
    Set,

    /// Remove the key and its reference from the configuration file.
    Remove,
}

/// Die Argumente von `humanitl doctor`.
///
/// `--json` steht schon für alle Unterkommandos bereit; hier bleiben der Schalter, der eine
/// Verbindung ins Netz auslöst, und der, der je Backend eine Sandbox startet
/// (HUM-436).
#[derive(Debug, Args)]
pub struct DoctorArgs {
    // Der Schalter heißt nicht `--llm`: `--llm` ist nach [`SHORT_FLAGS`] der
    // Zweitname von `--llm-endpoint` und **setzt** die Adresse, statt sie zu
    // prüfen. `--probe` gehört seit HUM-436 dem Probestart der Backends. Der
    // Text des Doc-Kommentars ist der Hilfetext von `clap` und deshalb
    // englisch (CONVENTIONS.md 3.9).
    /// Contact llm.endpoint as part of the report; without this, doctor opens
    /// no connection at all.
    ///
    /// The endpoint is named on stderr before it is contacted. The probe runs
    /// in the background service (ProbeLlm): GET requests for the model list of the
    /// endpoint (and /api/tags first on a plain Ollama server without a path
    /// prefix), no credentials, no redirects.
    #[arg(long)]
    pub probe_llm: bool,
    /// Also start an empty sandbox under each backend.
    ///
    /// Start an empty sandbox with the shim and `true` under every admitted,
    /// available sandbox backend and check its five CHECK lines; without
    /// this, doctor starts nothing.
    ///
    /// A passed probe is remembered until the version of the backend's
    /// program or of Humanitl changes. A backend that is not admitted yet is
    /// never started; its probe line says `SANDBOX_048`.
    #[arg(long)]
    pub probe: bool,
}

/// Die Argumente von `humanitl run`.
///
/// `--profile`, `--work`, `--ask` und `--llm` stehen als globale Argumente
/// schon bereit; hier bleibt der Befehl hinter `--`, den HUM-067 in der
/// Sandbox startet.
#[derive(Debug, Args)]
pub struct RunArgs {
    // Der Text der Doc-Kommentare an den Argumenten ist der Hilfetext von
    // `clap` und deshalb englisch (CONVENTIONS.md 3.9).
    /// The command to run in the sandbox, after `--`; without it the agent
    /// from the configuration.
    #[arg(last = true, value_name = "CMD")]
    pub cmd: Vec<OsString>,

    /// Keep the project folder untouched: the agent writes into a working copy
    /// (in RAM on Linux, an APFS clone on macOS), and after the session
    /// `humanitl sandbox changes` shows what the agent changed, `apply` writes
    /// it and `discard` drops it. The same as sandbox.mode = "disposable" for
    /// this session: where the system cannot do it, the start refuses instead
    /// of writing to the folder. Without this flag and without --direct the
    /// session follows sandbox.mode, by default
    /// "auto": a working copy where the system allows it, otherwise direct
    /// with a notice.
    #[arg(long, conflicts_with = "direct")]
    pub disposable: bool,

    /// Let the agent write to the project folder directly, without a working
    /// copy. The same as sandbox.mode = "direct" for this session.
    #[arg(long)]
    pub direct: bool,

    /// Confirm cloud inference without asking.
    ///
    /// Do not ask before the first start of an agent whose model provider
    /// lies outside this machine (cloud inference); the notice still goes to
    /// stderr, and this counts as confirmed for that agent and provider.
    /// Without a terminal or with --json nobody is asked either: the notice
    /// is one line on stderr and the next start shows it again.
    #[arg(long)]
    pub yes: bool,
}

/// Die Argumente von `humanitl go` (HUM-496, #8).
///
/// Der gewöhnliche Start ist `humanitl go [AGENT]`; alles andere sind
/// Schalter (ADR-0024 Punkt 7). Sie gelten für diesen einen Aufruf und
/// ändern die gespeicherte Projektwahl nie. `--work`, `--backend`,
/// `--profile` und `--llm` sind weiter die globalen Schalter, die auch
/// `humanitl run` nimmt.
// Fünf Schalter sind fünf Wahrheitswerte; ein Aufzählungstyp je Schalter
// machte `clap` nicht klarer.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Args)]
pub struct GoArgs {
    /// The agent to start, by the id of its adapter as `humanitl agents
    /// status` lists them (opencode, pi, claude, codex, agy); its program
    /// comes from this computer or is installed in isolation, as
    /// `agents.source` says. Without it, the agent chosen for this project,
    /// for a new project the
    /// default. Always the agent: a folder of the same name is chosen with
    /// --dir.
    #[arg(value_name = "AGENT")]
    pub agent: Option<String>,

    /// The project folder; relative to the current directory. Without it,
    /// the current directory. Not together with --work.
    #[arg(long, value_name = "PATH")]
    pub dir: Option<PathBuf>,

    /// Keep the project folder untouched for this start: the agent writes
    /// into a working copy, and afterwards you choose what to keep.
    #[arg(long, conflicts_with_all = ["rw", "ro"])]
    pub disposable: bool,

    /// Let the agent write to the project folder directly.
    ///
    /// Let the agent write to the project folder directly for this start.
    #[arg(long, conflicts_with = "ro")]
    pub rw: bool,

    /// Let the agent only read the project folder.
    ///
    /// Let the agent only read the project folder for this start.
    #[arg(long)]
    pub ro: bool,

    /// Start at the isolation level "Own kernel" (a guest kernel of its own)
    /// for this start: raises `sandbox.min_isolation` to "kernel" like
    /// --sandbox-min-isolation kernel. Where that level is not available the
    /// start is refused with its finding; it never falls back to a weaker
    /// level.
    #[arg(long)]
    pub kernel: bool,

    /// Start a new project without the first-start screen: one line on
    /// stderr names the defaults of the start proposal, they are saved as the
    /// settings of this project, and the agent starts. Do not ask before the first
    /// start of an agent whose model provider lies outside this machine
    /// (cloud inference) either; the notice still goes to stderr, and this
    /// counts as confirmed for that agent and provider. Without a terminal or
    /// with --json nobody is asked: the notice is one line on stderr and the
    /// next start shows it again.
    #[arg(long)]
    pub yes: bool,

    /// The command to run in the sandbox, after `--`. With an AGENT these are
    /// arguments for the agent (`humanitl go claude -- --resume`); without
    /// one, the command replaces the agent.
    #[arg(last = true, value_name = "CMD")]
    pub cmd: Vec<OsString>,
}

/// Die Unterkommandos von `humanitl audit`.
///
/// Beide gehen zuerst an den Hintergrunddienst. Nur `verify` prüft die Kette:
/// Der Dienst prüft mit dem HMAC-Schlüssel und den Ankern, und nur diese Prüfung ist die
/// ganze. `--file` ist die schwächere Fassung für eine Datei, die woanders
/// herkommt; sie prüft Kette und Kanonik und sagt in ihrer Ausgabe, was sie
/// nicht geprüft hat (HUM-070). `export` prüft nicht: Er verweigert eine
/// Zeile, die kein Record ist, auch eine leere, mit `AUDIT_001`, und kopiert
/// oder formatiert sonst die Records, ohne Hash, MAC oder Anker anzusehen
/// (HUM-214).
#[derive(Debug, Subcommand)]
pub enum AuditCmd {
    /// Check the tamper-evident log: every record, its predecessor and the
    /// anchors.
    Verify {
        /// Verify this file without the background service.
        ///
        /// Verify this file instead of asking the background service; without key and
        /// anchors, so the answer is weaker and says so.
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
    },

    /// Write the records to a file, as JSON lines or as CSV.
    Export {
        /// `jsonl` or `csv`.
        ///
        /// `jsonl` keeps every record as it stands, `csv` is one row per record.
        #[arg(long, value_name = "FORMAT", value_parser = ["jsonl", "csv"])]
        format: String,

        /// Where the export is written. An existing file is not overwritten.
        #[arg(long, value_name = "FILE")]
        out: PathBuf,

        /// Only records at or after this point in time (RFC 3339).
        #[arg(long, value_name = "TS")]
        since: Option<String>,

        /// Only records before this point in time (RFC 3339).
        #[arg(long, value_name = "TS")]
        until: Option<String>,

        /// Export this file without the background service.
        ///
        /// Export this file instead of asking the background service.
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
    },
}

/// Die Unterkommandos von `humanitl sandbox`.
#[derive(Debug, Subcommand)]
pub enum SandboxCmd {
    /// Start a sandbox with CMD as the agent and exit with its exit code.
    Run {
        /// Host directory for the escape tests.
        ///
        /// Host directory mounted at /tests/escape of the `test` profile.
        #[arg(long, value_name = "DIR")]
        tests_dir: Option<PathBuf>,
        /// Run with a working copy of the project folder (in RAM on Linux, an
        /// APFS clone on macOS); at the end the changes are listed and
        /// discarded (this command keeps no working copy; `humanitl run
        /// --disposable` keeps them for apply). Without this flag the session
        /// is direct unless `sandbox.mode` is `disposable`:
        /// the default "auto" means direct here, because nothing could apply
        /// the changes afterwards.
        #[arg(long, conflicts_with = "direct")]
        disposable: bool,
        /// Run direct even if `sandbox.mode` is `disposable`.
        #[arg(long)]
        direct: bool,
        /// Confirm cloud inference without asking.
        ///
        /// Do not ask before the first start of an agent whose model provider
        /// lies outside this machine (cloud inference); the notice still goes
        /// to stderr, and this counts as confirmed for that agent and
        /// provider. Without a terminal or with --json the notice is one line
        /// on stderr and nobody is asked.
        #[arg(long)]
        yes: bool,
        /// The command to run in the sandbox, after `--`.
        #[arg(last = true, value_name = "CMD", required = true)]
        cmd: Vec<OsString>,
    },

    /// Print the command line of the sandbox without starting it.
    ///
    /// Print the bwrap command line for the current profile without starting it.
    ///
    /// Environment values the sandbox screen withholds (anything written by
    /// hand in sandbox.env or a profile of your own, and any name not on the
    /// list of visible variables) are printed as `<withheld>`.
    Argv {
        /// Print withheld environment values in clear text. The line may then
        /// carry credentials; do not paste it into a ticket.
        #[arg(long)]
        show_values: bool,
        /// The command the line ends with; without it the agent from the
        /// configuration, otherwise `/bin/sh`.
        #[arg(last = true, value_name = "CMD")]
        cmd: Vec<OsString>,
    },

    /// Start a short-lived sandbox and show the three isolation guarantees.
    Check,

    /// List the sandbox backends of this system: the isolation level each
    /// offers, whether a start with it would pass, which one sandbox.backend
    /// chooses, and what is missing.
    ///
    /// Asks the background service (`SandboxBackends`) and starts nothing; `humanitl
    /// doctor` makes the probe start. A backend that is not available is never
    /// replaced by another one: choose it with `--backend NAME` on `humanitl
    /// run` or `humanitl sandbox run`, and the start fails with the reason
    /// shown here.
    Backends,

    /// Show what a start in this project would get, without starting:
    /// profile, project folder, mode, and the saved model server with the
    /// place its choice comes from (this session, the project, a profile or
    /// llm.active).
    ///
    /// Takes the flags of `humanitl run`: `--profile NAME` is the profile of
    /// the session here (not the profile of the sandbox backend; that is
    /// `--sandbox-profile`), and
    /// `--llm NAME` shows the server a `humanitl run --llm NAME` would get.
    /// Asks the background service (Sandbox Plan); while a session runs, it shows that
    /// session's server.
    Plan,

    /// Open the running session again in this terminal.
    // Der lange Text entsteht aus der Tabelle der Präfixtaste (GitHub #10),
    // damit Hilfe, `docs/reference/cli.md` und `?` nicht auseinanderlaufen.
    #[command(long_about = crate::prefix::attach_help())]
    Attach {
        /// Watch without sending anything. Ctrl+B d leaves the view here too,
        /// and so does Ctrl+C.
        #[arg(long)]
        read_only: bool,
        /// The prefix key: ctrl-a to ctrl-z (not ctrl-h, ctrl-i, ctrl-j,
        /// ctrl-m: Backspace, Tab and Enter send them), ctrl-\, ctrl-],
        /// ctrl-^, ctrl-_, or none for no prefix key, so that every byte goes
        /// to the agent. Default from `terminal.prefix`, which is ctrl-b.
        /// The old name `--detach-keys` still works.
        #[arg(long, value_name = "SPEC", visible_alias = "detach-keys")]
        prefix: Option<String>,
        /// Open a shell from `humanitl sandbox exec` again.
        ///
        /// Open a further shell from `humanitl sandbox exec` again instead of
        /// the agent's terminal.
        #[arg(long, value_name = "ID")]
        shell: Option<String>,
    },

    /// Open a further shell in the running sandbox, next to the agent.
    ///
    /// Like docker exec: the shell gets a terminal of its own, the agent
    /// keeps running and keeps its terminal. The shell carries the same
    /// limits as the agent (filter, mounts, network through the proxy, rules)
    /// and sees the same project folder. It ends when its process exits or
    /// when the sandbox stops; at most four live at a time. Ctrl+B d keeps it
    /// running in the background, `humanitl sandbox attach --shell ID` opens
    /// it again.
    /// Without a terminal on stdin the command only watches the output.
    Exec {
        /// The prefix key, as for `humanitl sandbox attach`; the old name
        /// `--detach-keys` still works.
        #[arg(long, value_name = "SPEC", visible_alias = "detach-keys")]
        prefix: Option<String>,
        /// The command to run, after `--`; without it an interactive bash,
        /// or sh when the sandbox has no bash.
        #[arg(last = true, value_name = "CMD")]
        cmd: Vec<OsString>,
    },

    /// Show what a session with a working copy changed: files changed, created and
    /// deleted, with a diff for text files and size and hash for others.
    ///
    /// Each row starts with the id that `humanitl sandbox apply` takes. A
    /// conflict means the file changed in the project since the start; a
    /// change marked "never applied" (a symbolic link out of the project, a
    /// device, FIFO or socket) is not written to the host.
    Changes {
        /// Only the list, without the diffs.
        #[arg(long)]
        stat: bool,
    },

    /// Write the changes of a working copy to the project folder.
    ///
    /// Write the changes of a session with a working copy to the project folder and
    /// discard the rest.
    ///
    /// Without IDs all changes; with IDs only those. Asks before it writes.
    /// Nothing is written when one of the chosen changes cannot be applied as
    /// it is; the changes keep waiting then.
    Apply {
        /// The ids from `humanitl sandbox changes`.
        #[arg(value_name = "ID")]
        ids: Vec<String>,
        /// Also overwrite files changed in the project meanwhile.
        ///
        /// Also write files that changed in the project since the start.
        #[arg(long)]
        overwrite: bool,
        /// Do not ask; for scripts.
        #[arg(long)]
        yes: bool,
    },

    /// Drop all changes of a session with a working copy. Asks first.
    Discard {
        /// Do not ask; for scripts.
        #[arg(long)]
        yes: bool,
    },

    /// The image a container sandbox starts from, when its root is an image.
    Image {
        #[command(subcommand)]
        cmd: ImageCmd,
    },
}

/// Die Unterkommandos von `humanitl sandbox image` (HUM-439).
#[derive(Debug, Subcommand)]
pub enum ImageCmd {
    /// Pull an image into the local storage of the container engine, pinned
    /// by its digest.
    ///
    /// Pulling uses the network directly: the container engine downloads the
    /// image from the registry its name names, not through the Humanitl
    /// proxy, without its rules and without the proxy variables of this
    /// shell. No start ever pulls; a start whose image is missing or holds
    /// another digest stops with `SANDBOX_043` and names this command. Says so
    /// and asks first.
    ///
    /// The pull goes to the backend a start would take: `--backend NAME` or
    /// `HUMANITL_SANDBOX__BACKEND` as with `humanitl run`, otherwise
    /// sandbox.backend of the background service.
    Pull {
        /// NAME@sha256:<64 hex digits>, with the registry in the name
        /// (docker.io/library/debian@sha256:...). Without it the image from
        /// the configuration.
        #[arg(value_name = "REFERENCE")]
        reference: Option<String>,
        /// Do not ask; for scripts. The note on the network still goes to
        /// stderr.
        #[arg(long)]
        yes: bool,
    },
}

/// Die Unterkommandos von `humanitl update` (HUM-382).
#[derive(Debug, Subcommand)]
pub enum UpdateCmd {
    /// Ask GitHub now whether a newer release exists.
    ///
    /// The background service fetches the release's update manifest and checks its
    /// Ed25519 signature against the key built into Humanitl before it
    /// believes the version. It asks even when update.check is off.
    Check,
    /// Install the newer release this installation can take.
    ///
    /// macOS app, unpacked archive or `AppImage`: the background service downloads the
    /// file the signed manifest names, checks size and SHA-256, unpacks,
    /// checks and swaps it, keeping the previous version until the swap
    /// succeeded. A package from the apt or dnf repository: runs
    /// `pkexec apt-get install --only-upgrade -y humanitl` or
    /// `pkexec dnf upgrade -y humanitl`. Anything else (AUR, a package
    /// without repository) prints the command to run.
    Apply,
}

/// Die Unterkommandos von `humanitl sessions`.
#[derive(Debug, Subcommand)]
pub enum SessionsCmd {
    /// Show what a session in a sandbox changed in the project.
    ///
    /// Changed files, possible secrets and symlinks that leave the project.
    /// ID is the sandbox id from the log line of the session or from
    /// `humanitl sandbox` in the window; it is the only value this command
    /// needs.
    ///
    /// Every path comes from the agent and is shown, never reopened: two
    /// different names can look the same, so each row carries the first 16 hex
    /// characters of the sha256 of the real name.
    Summary {
        /// The id of the sandbox run.
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Follow the status line of every session as it changes.
    ///
    /// At a terminal, one line per session at the terminal's width,
    /// rewritten in place on every change and once a second for the time
    /// left until the nearest decision deadline. Fields that do not fit
    /// switch to a short form first, then leave in a fixed order; the
    /// requests that wait for a decision and a problem of the background
    /// service always stay. `ui.status_fields` removes fields. With more than
    /// one session and no SESSION, each line starts with the name of the
    /// project folder. Colour only repeats what a word says; `NO_COLOR` or
    /// `TERM=dumb` turn it off.
    ///
    /// --plain (also `terminal.status_line = "plain"`, or when the output is
    /// no terminal): one line per change in long form, without colour and
    /// without moving the cursor, for screen readers and logs. --json: one
    /// JSON object per line, with the key `snapshot`, `daemon` or
    /// `ended_session_id`. Ends when the background service closes the
    /// stream; `DAEMON_001` when it goes away.
    Watch {
        /// Only this session; without it every session of the background
        /// service.
        #[arg(value_name = "SESSION")]
        session: Option<String>,
        /// One line per change, no colour, no cursor movement, no countdown.
        #[arg(long)]
        plain: bool,
    },
}

/// Die Unterkommandos von `humanitl flows`.
#[derive(Debug, Subcommand)]
pub enum FlowsCmd {
    /// List flows, newest first; --asc turns the order around.
    ///
    /// SIZE is request plus response in bytes, MS the duration in
    /// milliseconds, PATH shortened in the middle to 40 characters. What the
    /// background service does not know stays a dash.
    ///
    /// ID is the end of the flow id, as many characters as it takes to tell
    /// the rows of this page apart and at least eight; `flows show` takes it
    /// as it stands. DECISION reads `aborted` where the client gave up its TLS
    /// connection to the proxy before there was anything to decide (nobody
    /// blocked it; `flows show` names the cause), `passthrough` for the
    /// requests to the model endpoint, which only --passthrough lists, and
    /// `forward` for a request the decision proxy decided
    /// (`hold.ask_mode = "upstream"`); STATUS is its answer.
    List {
        /// The filter, for example `host:github.com state:blocked`. Several
        /// words are joined with one space and passed to the background service
        /// unchanged.
        #[arg(value_name = "FILTER")]
        filter: Vec<String>,
        /// At most this many rows; 0 means the background service's default.
        #[arg(long, default_value_t = 0, value_name = "N")]
        limit: u32,
        /// The column to sort by.
        #[arg(
            long,
            default_value = "ts",
            value_name = "KEY",
            value_parser = ["ts", "host", "duration", "size"]
        )]
        sort: String,
        /// Ascending instead of descending: the oldest row first.
        #[arg(long)]
        asc: bool,
        /// Include the requests to the model (passthrough).
        ///
        /// Include the requests the passthrough let through to the model
        /// endpoint; DECISION reads `passthrough` for them.
        #[arg(long)]
        passthrough: bool,
    },

    /// Show one flow, or one of its bodies.
    Show {
        /// The id of the flow: the whole id, or its end as `flows list`
        /// prints it (at least eight characters), looked up among the last
        /// 1000 flows.
        #[arg(value_name = "ID")]
        id: String,
        /// Print one of the two bodies instead of the fields.
        #[arg(long, value_name = "WHICH", value_parser = ["request", "response"])]
        body: Option<String>,
        /// Write the body byte for byte instead of as text.
        #[arg(long, requires = "body")]
        raw: bool,
    },

    /// Decide one waiting flow: allow it or block it.
    ///
    /// The human decision the window sends, from the terminal. It came before
    /// `--ask terminal` (HUM-021) and stays, because a script or a remote
    /// session has no window.
    Decide {
        /// The id of the flow.
        #[arg(value_name = "ID")]
        id: String,
        /// What happens to it.
        #[arg(value_name = "VERDICT", value_parser = ["allow", "block"])]
        verdict: String,
        /// A reason for the agent; it stands in the block body under `note:`.
        #[arg(long, value_name = "TEXT")]
        note: Option<String>,
        /// Die Regel, die die Entscheidung hinterlässt; ohne `--remember` keine.
        #[command(flatten)]
        remember: RememberArgs,
    },
}

/// Die Methoden, über die eine Regel geschrieben werden kann.
///
/// `METHOD_OTHER` steht nicht darunter: eine Regel über allem, was der Hintergrunddienst
/// nicht kennt, wäre eine Regel über etwas, das niemand nachlesen kann
/// (`humanitl_ipc::convert::rule_from_proto`).
pub const RULE_METHODS: [&str; 9] = [
    "GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "CONNECT", "TRACE",
];

/// Die Unterkommandos von `humanitl rules`.
///
/// Jedes davon ist genau ein `Rules`-Aufruf am Hintergrunddienst (ADR-018). Ob eine Regel
/// gültig ist, entscheidet der Dienst; die Kommandozeile baut nur die
/// Wire-Form und gibt den Befund wieder, den sie zurückbekommt.
#[derive(Debug, Subcommand)]
pub enum RulesCmd {
    /// List the rules in the order in which they are evaluated.
    List {
        /// Show bundled and expired rules as well.
        #[arg(long)]
        all: bool,
    },

    /// Add a rule; the background service checks it first.
    ///
    /// Add a rule. The background service checks it and answers with the whole set.
    Add {
        /// Die Felder der neuen Regel; --action und --host sind Pflicht.
        #[command(flatten)]
        rule: RuleArgs,
    },

    /// Change one rule. What is not given stays as it is.
    Update {
        /// The id of the rule.
        #[arg(value_name = "ID")]
        id: String,
        /// Die Felder, die sich ändern sollen.
        #[command(flatten)]
        rule: RuleArgs,
    },

    /// Remove one rule.
    Remove {
        /// The id of the rule.
        #[arg(value_name = "ID")]
        id: String,
    },

    /// Move one rule to another place inside its own group.
    Reorder {
        /// The id of the rule.
        #[arg(value_name = "ID")]
        id: String,
        /// The new place, 1-based, inside the group of the rule.
        #[arg(value_name = "POSITION", value_parser = clap::value_parser!(u32).range(1..))]
        position: u32,
    },

    /// Show which of the last recorded requests a rule would have matched.
    #[command(name = "dry-run")]
    DryRun {
        /// Die Felder der Regel; --action und --host sind Pflicht.
        #[command(flatten)]
        rule: RuleArgs,
        /// How many recent requests to check.
        ///
        /// How many of the most recently recorded requests to check; 0 means
        /// the background service's default.
        #[arg(long, default_value_t = 0, value_name = "N")]
        scan: u32,
    },

    /// Switch a bundled rule off. It stays in the list and decides nothing.
    Disable {
        /// The id of the bundled rule.
        #[arg(value_name = "ID")]
        id: String,
    },

    /// Switch a bundled rule back on.
    Enable {
        /// The id of the bundled rule.
        #[arg(value_name = "ID")]
        id: String,
    },

    /// Read rules.yaml again and report what changed.
    Reload,

    /// Evaluate one URL against the rule set; exit 10 block, 11 ask.
    Test {
        /// The full URL.
        ///
        /// The full URL, for example `https://api.github.com/repos/x`.
        #[arg(value_name = "URL")]
        url: String,
        /// The method of the imagined request.
        #[arg(
            long,
            value_name = "M",
            value_parser = PossibleValuesParser::new(RULE_METHODS),
            ignore_case = true
        )]
        method: Option<String>,
        /// Whether the imagined request carries an upgrade.
        #[arg(long, value_name = "UPGRADE", value_parser = ["websocket"])]
        upgrade: Option<String>,
    },
}

/// Die Felder einer Regel, wie die Kommandozeile sie schreibt.
///
/// Dieselbe Struktur trägt bei `add` und `dry-run` eine vollständige Regel und
/// bei `update` nur die Felder, die sich ändern sollen. Deshalb ist hier alles
/// wahlfrei; dass `--action` und `--host` bei `add` und `dry-run` da sein
/// müssen, prüft [`crate::cmd::rules`] und meldet es als Befund. Alles andere
/// prüft der Hintergrunddienst, und sein Befund nennt Zeile und Feld.
#[derive(Debug, Clone, Args)]
pub struct RuleArgs {
    /// What happens to a matching request.
    #[arg(long, value_name = "ACTION", value_parser = ["allow", "block", "ask", "redact"])]
    pub action: Option<String>,

    /// Host pattern: a label glob, `ip:ADDRESS` or `cidr:ADDRESS/LEN`.
    #[arg(long, value_name = "PATTERN")]
    pub host: Option<String>,

    /// One HTTP method; repeat the flag for more. Without it, every method matches.
    #[arg(
        long,
        value_name = "M",
        value_parser = PossibleValuesParser::new(RULE_METHODS),
        ignore_case = true
    )]
    pub method: Vec<String>,

    /// Path glob, or a regular expression after `~`.
    ///
    /// Path glob, or a regular expression when it starts with `~`.
    #[arg(long, value_name = "P")]
    pub path: Option<String>,

    /// Only requests with this scheme.
    #[arg(long, value_name = "S", value_parser = ["http", "https", "ws", "wss"])]
    pub scheme: Option<String>,

    /// Only requests to this port.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u16).range(1..))]
    pub port: Option<u16>,

    /// Only requests that carry this upgrade.
    #[arg(long, value_name = "UPGRADE", value_parser = ["none", "websocket"])]
    pub upgrade: Option<String>,

    /// never, session, or a point in time in RFC 3339.
    #[arg(long, value_name = "WHEN")]
    pub expires: Option<String>,

    /// Why the rule exists. It ends up in rules.yaml and in the window.
    #[arg(long, value_name = "TEXT")]
    pub note: Option<String>,

    /// Place inside the group of the rule, 1-based; without it at the end.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
    pub position: Option<u32>,

    /// Allow private destinations.
    ///
    /// Allow private destinations (RFC 1918, loopback, link-local, CGNAT).
    #[arg(
        long,
        value_name = "BOOL",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "true"
    )]
    pub allow_private: Option<bool>,
}

/// Die Regel, die eine Entscheidung hinterlässt.
///
/// Eigene Flags statt `#[command(flatten)] RuleArgs`: `RuleArgs` trägt ein
/// `--note`, und `flows decide` hat `--note` schon als Notiz an den Agenten
/// (HUM-072). Zwei Argumente mit demselben langen Namen lässt `clap` nicht zu
/// und bricht beim Start ab. Aus demselben Grund trägt hier jedes Argument ein
/// eigenes `id`: `clap` leitet die Kennung sonst aus dem Feldnamen ab, und
/// `note` gäbe es dann zweimal in `flows decide`. Die Brücke zurück ist
/// [`RememberArgs::rule_args`], damit `crate::cmd::rules::rule_from_args` die
/// einzige Stelle bleibt, die aus Flags eine Wire-Regel baut.
///
/// Es gibt kein Flag für die Aktion: Die Regel bekommt sie aus dem Verdikt,
/// damit keine Regel entstehen kann, die dem gerade gefällten Urteil
/// widerspricht.
#[derive(Debug, Clone, Args)]
pub struct RememberArgs {
    /// Host pattern of the rule to remember. Without it nothing is remembered.
    #[arg(id = "remember_host", long = "remember", value_name = "PATTERN")]
    pub host: Option<String>,

    /// One HTTP method for the rule; repeat the flag for more.
    #[arg(
        id = "remember_method",
        long = "remember-method",
        value_name = "M",
        requires = "remember_host",
        value_parser = PossibleValuesParser::new(RULE_METHODS),
        ignore_case = true
    )]
    pub method: Vec<String>,

    /// Path glob of the rule, or a regular expression when it starts with `~`.
    #[arg(
        id = "remember_path",
        long = "remember-path",
        value_name = "P",
        requires = "remember_host"
    )]
    pub path: Option<String>,

    /// never, session, or a point in time in RFC 3339. Without it: session.
    #[arg(
        id = "remember_expires",
        long = "remember-expires",
        value_name = "WHEN",
        requires = "remember_host"
    )]
    pub expires: Option<String>,

    /// Why the rule exists. It ends up in rules.yaml and in the window.
    #[arg(
        id = "remember_note",
        long = "remember-note",
        value_name = "TEXT",
        requires = "remember_host"
    )]
    pub note: Option<String>,
}

impl RememberArgs {
    /// Die Flags als [`RuleArgs`], oder `None`, wenn `--remember` fehlt.
    ///
    /// Ohne `--remember-expires` steht `session` in der Regel: Ein leeres
    /// `expires` liest `humanitl_ipc::convert::expiry_from_proto` als `never`,
    /// und eine dauerhafte Regel als Nebenwirkung einer einzelnen Freigabe ist
    /// genau die Überraschung, die das Produkt nicht macht.
    #[must_use]
    pub fn rule_args(&self, verdict: &str) -> Option<RuleArgs> {
        let host = self.host.clone()?;
        Some(RuleArgs {
            action: Some(verdict.to_owned()),
            host: Some(host),
            method: self.method.clone(),
            path: self.path.clone(),
            scheme: None,
            port: None,
            upgrade: None,
            expires: Some(self.expires.clone().unwrap_or_else(|| "session".to_owned())),
            note: self.note.clone(),
            position: None,
            allow_private: None,
        })
    }
}

/// Die Unterkommandos von `humanitl config`.
#[derive(Debug, Subcommand)]
pub enum ConfigCmd {
    /// Print the resolved value of one key, or of every key without one.
    Get {
        /// The path of the key, separated by dots; without it every leaf value.
        #[arg(value_name = "KEY")]
        key: Option<String>,

        /// Add the layer that set each value.
        #[arg(long)]
        origin: bool,
    },

    /// Write one key into config.toml, after checking it against the schema.
    Set {
        /// The path of the key, separated by dots.
        #[arg(value_name = "KEY")]
        key: String,

        /// The value, read by the type of the key: `5m` for a duration,
        /// `32MiB` for a size, `true`/`false`, JSON for a list, `null` or `-`
        /// to remove the key. A value that starts with `-` is a value, not a
        /// flag.
        #[arg(value_name = "VALUE", allow_hyphen_values = true)]
        value: String,

        /// Write into the profile of this project (level This project) instead
        /// of your own `config.toml` for all projects (level Mine).
        #[arg(long)]
        project: bool,
    },

    /// Print the JSON schema of the configuration, or the list of profiles.
    Schema {
        /// List the profiles --profile can choose.
        ///
        /// List the profiles --profile can choose instead of the schema.
        #[arg(long)]
        profiles: bool,
    },

    /// Open config.toml in $VISUAL or $EDITOR and check it afterwards.
    Edit,

    /// Print the settings catalog of the running background service: categories, titles,
    /// controls, origin and lock of every setting, the source the app and the
    /// settings TUI draw from.
    Catalog {
        /// Resolve as a start in this project folder would, with the settings
        /// of this project.
        #[arg(long, value_name = "PATH")]
        project: Option<PathBuf>,

        /// The language of the texts, `en` or `de`; without it `ui.language`.
        #[arg(long, value_name = "LANG")]
        language: Option<String>,
    },

    /// Print where Humanitl keeps your data: configuration, recordings, the
    /// project register, the agents installed in isolation and the
    /// tamper-evident log.
    ///
    /// One line per directory, NAME and PATH: `config` and `data`, on macOS
    /// also `support` (Application Support) and `logs`. --json gives the same
    /// as a list. A project folder is never among them. This is the list
    /// `uninstall.sh --purge` deletes from; the command itself opens and
    /// creates no file.
    Paths,
}

/// Die Unterkommandos von `humanitl daemon`.
#[derive(Debug, Subcommand)]
pub enum DaemonCmd {
    /// Ask the background service who it is.
    Status,

    /// Write the user unit that starts the background service.
    ///
    /// Write the systemd user unit that starts the background service at login.
    Install(InstallArgs),

    /// Show the journal of the background service: journalctl --user -u humanitld.
    Logs(LogsArgs),

    /// Restart the background service: launchctl kickstart on macOS,
    /// systemctl --user restart on Linux.
    Restart,

    /// Stop the background service and remove its unit.
    ///
    /// Stop and disable the service and remove the unit `humanitl daemon
    /// install` wrote.
    Uninstall(UninstallArgs),

    /// End the background service if no session runs.
    ///
    /// Ask the background service to end now if no agent session holds it (after an upgrade).
    RetireIfIdle,
}

/// Die Argumente von `humanitl daemon uninstall` (HUM-077).
///
/// Entfernt wird nur, was `daemon install` angelegt hat: die Unit mit der
/// Marke, die Verweise der Aktivierung und mit `--purge-binaries` die Kopien
/// aus einem `AppImage`. Die Units des Pakets gehören dem Paket; sie werden
/// abgemeldet, aber nicht gelöscht.
#[derive(Debug, Args)]
pub struct UninstallArgs {
    // Der Text der Doc-Kommentare ist der Hilfetext von `clap` und deshalb
    // englisch (CONVENTIONS.md 3.9).
    /// Also remove the programs an `AppImage` copied.
    ///
    /// Also remove the copies an `AppImage` placed under `~/.local/lib/humanitl`.
    #[arg(long)]
    pub purge_binaries: bool,
}

/// Die Argumente von `humanitl daemon logs`.
///
/// Der Befehl ist eine Durchreiche an `journalctl`: Das Terminal geht
/// unverändert an das Kind, und sein Exit-Code wird der eigene. Ein zweiter
/// Leser für Journal-Einträge wäre eine zweite Quelle für dieselbe Wahrheit.
#[derive(Debug, Args)]
pub struct LogsArgs {
    // Der Text der Doc-Kommentare ist der Hilfetext von `clap` und deshalb
    // englisch (CONVENTIONS.md 3.9).
    /// Keep the journal open and show new lines as they arrive.
    #[arg(short = 'f', long)]
    pub follow: bool,

    /// How many lines to show; the default of journalctl without it.
    #[arg(short = 'n', long = "lines", value_name = "N")]
    pub lines: Option<u32>,
}

/// Die Argumente von `humanitl daemon install`.
///
/// Es gibt mit Absicht kein `--force`: Eine Unit-Datei, die Humanitl nicht
/// geschrieben hat, wird nie überschrieben, auch nicht auf Zuruf. Wer eine
/// eigene führt, legt sie beiseite; der Befund `DAEMON_005` nennt den Befehl
/// dazu.
#[derive(Debug, Args)]
pub struct InstallArgs {
    // Der Text der Doc-Kommentare ist der Hilfetext von `clap` und deshalb
    // englisch (CONVENTIONS.md 3.9).
    /// Show the unit and the commands, write nothing and start nothing.
    #[arg(long)]
    pub print: bool,

    /// Write the unit, but do not tell systemd about it.
    ///
    /// Without this, the command runs `systemctl --user daemon-reload` and
    /// `systemctl --user enable --now humanitld.service` after writing. Never
    /// with sudo: the background service is a user service.
    #[arg(long)]
    pub no_start: bool,

    /// Take the programs from this directory.
    ///
    /// Take humanitld and humanitl-shim from this directory instead of from
    /// the directory of the running humanitl.
    ///
    /// From an `AppImage` (`$APPIMAGE` set), DIR/.. must also hold
    /// share/humanitl/catalog/domains.yaml and profiles/sandbox/default.toml,
    /// as in the image; they are copied with the binaries.
    #[arg(long = "bin-dir", value_name = "DIR")]
    pub bin_dir: Option<PathBuf>,

    /// Only from an `AppImage`: refresh an installed copy.
    ///
    /// Only from an `AppImage`, and only when `humanitl daemon install` ran before: if the
    /// installed copy is another version, copy this one and restart the
    /// service. Otherwise do nothing.
    ///
    /// The `AppImage` runs this at every start (`AppRun`, HUM-077); the first
    /// install stays a click in the setup or `--cli daemon install`.
    #[arg(long, conflicts_with_all = ["print", "no_start", "bin_dir"])]
    pub refresh: bool,
}

/// Ein gelesener Aufruf: die Unterkommandos und die Konfigurations-Flags.
#[derive(Debug)]
pub struct Invocation {
    /// Was `clap` aus den `derive`-Typen gelesen hat.
    pub cli: Cli,
    /// Die Konfigurations-Flags als `(Schema-Pfad, Text)`, in Pfad-Reihenfolge.
    pub config: Vec<(String, String)>,
}

/// Der vollständige `clap`-Befehl: Unterkommandos plus Konfigurations-Flags.
///
/// `humanitl --help` zeigt die Unterkommandos in den Gruppen aus
/// [`COMMAND_GROUPS`] statt in einer Liste, dazu die globalen Schalter und
/// eine Zeile, wo die lange Referenz steht (GitHub #137). Die
/// Konfigurations-Flags sind verborgen ([`config_args`]).
#[must_use]
pub fn command() -> Command {
    let cmd = short_first_lines(Cli::command(), HELP_WIDTH);
    let template = root_help_template(&cmd);
    cmd.help_template(template).args(config_args())
}

/// Die Breite, in die jede Zeile der kurzen Hilfe (`-h`) passen muss.
const HELP_WIDTH: usize = 80;

/// Die breiteste Spalte der globalen Schalter, die jedes Unterkommando erbt:
/// `    --profile <NAME>`.
const GLOBAL_SPEC_WIDTH: usize = 20;

/// Kürzt die erste Zeile jedes Befehls und jedes Schalters, die in der kurzen
/// Hilfe nicht in [`HELP_WIDTH`] Spalten passt (GitHub #137).
///
/// `clap` bricht ohne das Merkmal `wrap_help` nicht um. Statt jeden
/// Hilfetext von Hand auf die Breite seiner Spalte zu kürzen, bekommt ein zu
/// langer Text hier als kurze Hilfe seinen ersten Satz oder Satzteil, der
/// passt; der ganze Text wird die lange Hilfe (`--help`, die Handbuchseite),
/// sofern es dort nicht schon einen eigenen gibt. Ein Text, der passt, bleibt
/// unberührt. `about_room` ist der Platz, den die Liste des übergeordneten
/// Befehls für die erste Zeile lässt.
fn short_first_lines(cmd: Command, about_room: usize) -> Command {
    let column = option_column(&cmd);
    let mut cmd = cmd.mut_args(|arg| short_arg_help(arg, column));
    if let Some(about) = cmd.get_about().map(ToString::to_string)
        && let Some(short) = first_clause(&about, about_room)
    {
        let long = cmd.get_long_about().map_or(about, ToString::to_string);
        cmd = cmd.about(short).long_about(long);
    }
    let names = cmd
        .get_subcommands()
        .map(|sub| sub.get_name().chars().count())
        .max()
        .unwrap_or_default()
        .max("help".len());
    let room = HELP_WIDTH.saturating_sub(2 + names + 2);
    cmd.mut_subcommands(|sub| short_first_lines(sub, room))
}

/// Die kurze Hilfe eines Schalters, gekürzt wie in [`short_first_lines`].
fn short_arg_help(arg: Arg, column: usize) -> Arg {
    if arg.is_hide_set() {
        return arg;
    }
    let Some(help) = arg.get_help().map(ToString::to_string) else {
        return arg;
    };
    let mut arg = arg;
    let mut long = arg
        .get_long_help()
        .map_or_else(|| help.clone(), ToString::to_string);
    let mut extra = spec_values_width(&arg);
    // Eine Liste erlaubter Werte, die allein die Zeile sprengt, steht nur in
    // der langen Hilfe, als Satz am Ende.
    if column + extra > HELP_WIDTH - 20 && arg.get_action().takes_values() {
        let values: Vec<String> = arg
            .get_possible_values()
            .iter()
            .filter(|value| !value.is_hide_set())
            .map(|value| value.get_name().to_owned())
            .collect();
        if !values.is_empty() {
            long = format!("{long}\n\nPossible values: {}.", values.join(", "));
            arg = arg.hide_possible_values(true).long_help(long.clone());
            extra = spec_values_width(&arg);
        }
    }
    let room = HELP_WIDTH.saturating_sub(column + extra);
    match first_clause(&help, room) {
        Some(short) => arg.help(short).long_help(long),
        None => arg,
    }
}

/// Die Spalte, in der `clap` die Beschreibungen der Schalter eines Befehls
/// beginnt, eher zu weit als zu knapp geschätzt.
fn option_column(cmd: &Command) -> usize {
    let widest = cmd
        .get_arguments()
        .filter(|arg| !arg.is_hide_set())
        .map(spec_width)
        .max()
        .unwrap_or_default()
        .max(GLOBAL_SPEC_WIDTH);
    2 + widest + 2
}

/// Die Breite der Schreibweise eines Schalters: `-x, --name <WERT>...`.
fn spec_width(arg: &Arg) -> usize {
    let values: usize = if arg.get_action().takes_values() {
        arg.get_value_names().map_or_else(
            || arg.get_id().as_str().len() + 3,
            |names| names.iter().map(|name| name.len() + 3).sum(),
        ) + 3
    } else {
        3
    };
    match arg.get_long() {
        Some(long) => 4 + 2 + long.len() + values,
        None => values,
    }
}

/// Was `clap` hinter die kurze Hilfe eines Schalters schreibt: Vorgabe,
/// erlaubte Werte, Zweitnamen.
fn spec_values_width(arg: &Arg) -> usize {
    let mut width = 0;
    if arg.get_action().takes_values() && !arg.is_hide_default_value_set() {
        let defaults = arg.get_default_values();
        if !defaults.is_empty() {
            width += " [default: ]".len()
                + defaults
                    .iter()
                    .map(|value| value.to_string_lossy().chars().count() + 1)
                    .sum::<usize>();
        }
    }
    if arg.get_action().takes_values() && !arg.is_hide_possible_values_set() {
        let values: Vec<String> = arg
            .get_possible_values()
            .iter()
            .filter(|value| !value.is_hide_set())
            .map(|value| value.get_name().to_owned())
            .collect();
        if !values.is_empty() {
            width += " [possible values: ]".len()
                + values.iter().map(|value| value.len() + 2).sum::<usize>();
        }
    }
    if let Some(aliases) = arg.get_visible_aliases() {
        width += " [aliases: ]".len() + aliases.iter().map(|alias| alias.len() + 4).sum::<usize>();
    }
    width
}

/// Der erste Satz oder Satzteil von `text`, der in `room` Zeichen passt, ohne
/// Satzzeichen am Ende; `None`, wenn der ganze Text passt.
///
/// Zuerst zählt ein Satzende, dann ein Semikolon oder Doppelpunkt, zuletzt
/// eine Klammer, ein Komma oder ein Gedankenstrich. Gibt es keine solche
/// Stelle, endet die Zeile am letzten ganzen Wort mit `…`.
fn first_clause(text: &str, room: usize) -> Option<String> {
    let text = text.trim();
    if text.chars().count() <= room {
        return None;
    }
    let tiers: [&[&str]; 3] = [&[". "], &["; ", ": "], &[" (", ", ", " - ", " \u{2014} "]];
    let minimum = room / 3;
    for marks in tiers {
        let best = text
            .char_indices()
            .map(|(at, _)| at)
            .filter(|&at| marks.iter().any(|mark| text[at..].starts_with(mark)))
            .filter(|&at| {
                let length = text[..at].chars().count();
                length <= room && length >= minimum && balanced(&text[..at])
            })
            .max();
        if let Some(at) = best {
            return Some(tidy_clause(&text[..at]));
        }
    }
    let mut line = String::new();
    for word in text.split_whitespace() {
        if line.chars().count() + word.chars().count() + 2 > room && balanced(&line) {
            break;
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    Some(format!("{}\u{2026}", tidy_clause(&line)))
}

/// Ob ein Satzteil jede Klammer schließt, die er öffnet, und keinen
/// Backtick offen lässt.
fn balanced(clause: &str) -> bool {
    clause.matches('(').count() == clause.matches(')').count()
        && clause.matches('`').count().is_multiple_of(2)
}

/// Ein Satzteil ohne Satzzeichen und Leerzeichen am Ende.
fn tidy_clause(clause: &str) -> String {
    clause
        .trim_end_matches([' ', ',', ';', ':', '.'])
        .to_owned()
}

/// Die Vorlage von `humanitl --help`: Zweck, Aufruf, die Unterkommandos in
/// Gruppen, die Schalter, der Verweis auf die lange Referenz.
///
/// `clap` kennt nur eine Überschrift für alle Unterkommandos; die Gruppen
/// stehen deshalb als fertiger Text in der Vorlage, mit den Farben, die
/// `clap` selbst für Überschriften und Namen nimmt. Ohne Terminal entfernt
/// `clap` die Farben wieder.
fn root_help_template(cmd: &Command) -> StyledStr {
    let styles = cmd.get_styles();
    let header = styles.get_header();
    let literal = styles.get_literal();
    let width = COMMAND_GROUPS
        .iter()
        .flat_map(|(_, names)| names.iter())
        .map(|name| name.len())
        .max()
        .unwrap_or_default();
    let mut text = String::from("{about-with-newline}\n{usage-heading} {usage}\n");
    for (group, names) in COMMAND_GROUPS {
        let _ = write!(text, "\n{header}{group}:{header:#}");
        for name in *names {
            let about = cmd
                .find_subcommand(name)
                .and_then(Command::get_about)
                .map(ToString::to_string)
                .unwrap_or_default();
            let _ = write!(text, "\n  {literal}{name:<width$}{literal:#}  {about}");
            // Die Abkürzung `humanitl <agent>` steht als eine Zeile direkt
            // unter `go` (GitHub #242); ein Unterkommando ist sie nicht.
            if *name == "go" {
                let (shortcut, about) = AGENT_SHORTCUT_HELP;
                let _ = write!(text, "\n  {literal}{shortcut:<width$}{literal:#}  {about}");
            }
        }
    }
    let _ = write!(
        text,
        "\n\n{header}Options:{header:#}\n{{options}}\n\n{MORE_HELP}"
    );
    StyledStr::from(text)
}

/// Liest die Kommandozeile.
///
/// # Errors
///
/// Der Fehler von `clap`: eine unbekannte Option, ein fehlendes Argument oder
/// die Anforderung von `--help` und `--version`. Wie er gemeldet wird,
/// entscheidet der Aufrufer.
pub fn parse<I, T>(argv: I) -> Result<Invocation, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let argv: Vec<OsString> = argv.into_iter().map(Into::into).collect();
    match parse_exact(argv.clone()) {
        Err(error) => agent_shortcut(&argv, &error).unwrap_or(Err(error)),
        parsed => parsed,
    }
}

/// `humanitl <agent> …` als `humanitl go <agent> …` (GitHub #242).
///
/// Nur, wenn `clap` das Wort als unbekanntes Unterkommando abgelehnt hat und
/// es die Kennung eines eingebauten Adapters ist, derselben Liste, gegen die
/// `go` prüft. Ein Unterkommando gewinnt so immer, ein Tippfehler eines
/// Unterkommandos bleibt der Fehler von `clap`, und nur das eine Wort bekommt
/// ein `go` davor: Der Rest der Zeile gilt wie unter `go`, die globalen
/// Schalter davor eingeschlossen.
///
/// Das `go` kommt an die Stelle, an der `clap` das Unterkommando sucht: das
/// erste Vorkommen des Wortes, vor dem nur vollständige globale Schalter
/// stehen. Ein gleiches Wort davor ist der Wert eines Schalters
/// (`--profile claude claude`) und bleibt es. Unter einer Gruppe
/// (`humanitl sandbox pi`) gilt die Abkürzung nicht.
fn agent_shortcut(
    argv: &[OsString],
    error: &clap::Error,
) -> Option<Result<Invocation, clap::Error>> {
    use clap::error::ErrorKind;

    let word = unknown_subcommand(error)?;
    humanitl_sandbox::agent::AdapterRegistry::builtin().get(&word)?;
    let at = (1..argv.len()).find(|at| {
        argv[*at] == *word
            && parse_exact(argv[..*at].to_vec()).is_err_and(|before| {
                matches!(
                    before.kind(),
                    ErrorKind::MissingSubcommand
                        | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
                )
            })
    })?;
    let mut with_go = argv.to_vec();
    with_go.insert(at, OsString::from("go"));
    match parse_exact(with_go) {
        // Unter einer Gruppe (`humanitl agents claude`) ist `go` selbst
        // unbekannt: Das Wort war ein Tippfehler eines Unterkommandos dieser
        // Gruppe, und der Fehler bleibt der für das getippte Wort.
        Err(failed) if unknown_subcommand(&failed).as_deref() == Some("go") => None,
        parsed => Some(parsed),
    }
}

/// Das Wort, das `clap` als unbekanntes Unterkommando abgelehnt hat.
#[must_use]
pub fn unknown_subcommand(error: &clap::Error) -> Option<String> {
    use clap::error::{ContextKind, ContextValue, ErrorKind};

    if error.kind() != ErrorKind::InvalidSubcommand {
        return None;
    }
    match error.get(ContextKind::InvalidSubcommand)? {
        ContextValue::String(word) => Some(word.clone()),
        _ => None,
    }
}

/// Liest die Kommandozeile genau so, wie sie dasteht.
fn parse_exact(argv: Vec<OsString>) -> Result<Invocation, clap::Error> {
    let matches = command().try_get_matches_from(argv)?;
    let mut cli = Cli::from_arg_matches(&matches)?;
    if let Cmd::Setup(args) = &mut cli.cmd
        && let Some(setup) = matches.subcommand_matches("setup")
    {
        args.pair(setup);
    }
    let config = config_pairs(&matches);
    Ok(Invocation { cli, config })
}

/// Ein Konfigurations-Flag, mit den Texten, die `clap` als `'static` braucht.
///
/// `clap` nimmt für Namen und Hilfetexte `&'static str`. Das Schema liefert
/// `String`; die Umrechnung passiert deshalb genau einmal beim ersten Aufruf
/// von [`flags`] und lebt danach so lange wie der Prozess.
#[derive(Debug)]
pub struct ConfigFlag {
    /// Der Pfad im Schema, zugleich die Kennung des Arguments.
    pub path: &'static str,
    /// Der lange Name, zum Beispiel `hold-timeout-secs`.
    pub long: String,
    /// Der Zweitname aus `CONVENTIONS.md` 3.8, falls es einen gibt.
    pub short: Option<&'static str>,
    /// Der Name des Wertes im Hilfetext.
    pub value_name: String,
    /// Beschreibung und Vorgabewert.
    pub help: String,
    /// Die erlaubten Werte, wenn das Feld eine Aufzählung ist.
    pub allowed: Option<Vec<String>>,
    /// Ob das Feld nur `true` und `false` kennt.
    pub boolean: bool,
}

/// Ein Flag je Blattfeld des Schemas, in Pfad-Reihenfolge.
///
/// Freie Tabellen (`resolver.overrides`) bekommen keines: ihre Schlüssel
/// stehen nicht im Schema, und eine ganze Tabelle lässt sich auf der
/// Kommandozeile nicht sinnvoll schreiben. Sie bleiben Datei und Umgebung
/// vorbehalten.
#[must_use]
pub fn flags() -> &'static [ConfigFlag] {
    static FLAGS: OnceLock<Vec<ConfigFlag>> = OnceLock::new();
    FLAGS.get_or_init(|| {
        schema::leaves()
            .into_iter()
            // Das Blatt einer offenen Gruppe (`agents.<id>.options.*`) ebenso:
            // Seine Namen erklärt der Adapter (GitHub #199).
            .filter(|field| !field.free_table && !field.path.ends_with(".*"))
            .map(|field| ConfigFlag {
                path: field.path.as_str(),
                long: flag_name(&field.path),
                short: short_flag(&field.path),
                value_name: value_name(field),
                help: help_text(field),
                allowed: field.allowed.clone(),
                boolean: is_boolean(field),
            })
            .collect()
    })
}

/// Die Argumente zu [`flags`].
#[must_use]
pub fn config_args() -> Vec<Arg> {
    flags()
        .iter()
        .map(|flag| {
            let mut arg = Arg::new(flag.path)
                .long(flag.long.as_str())
                .global(true)
                .help(flag.help.as_str())
                .value_name(flag.value_name.as_str())
                // Verborgen, nicht entfernt (GitHub #137): Jedes Flag liest
                // sich wie zuvor, nur `--help` nennt es nicht mehr. Die
                // Handbuchseite `humanitl(1)` führt jedes auf.
                .hide(true);
            if let Some(short) = flag.short {
                arg = arg.visible_alias(short);
            }
            if let Some(allowed) = flag.allowed.as_ref() {
                // Ein entfallener Wert kommt verborgen durch, damit das Laden
                // ihn mit seinem eigenen Befund und dem Weg zu seinem Ersatz
                // ablehnt (`CONFIG_023`, HUM-464), statt dass der Parser nur
                // die übrigen Werte nennt.
                let retired = humanitl_config::retired_values(flag.path)
                    .iter()
                    .map(|value| PossibleValue::new(*value).hide(true));
                arg = arg.value_parser(PossibleValuesParser::new(
                    allowed
                        .iter()
                        .map(|value| PossibleValue::new(value.as_str()))
                        .chain(retired),
                ));
            } else if flag.boolean {
                // Ein Schalter ohne Wert heißt `true`; `--x=false` schaltet ab.
                // `require_equals` verhindert, dass `--x sandbox check` das
                // Unterkommando als Wert frisst.
                arg = arg
                    .num_args(0..=1)
                    .require_equals(true)
                    .default_missing_value("true")
                    .value_parser(PossibleValuesParser::new(["true", "false"]));
            }
            arg
        })
        .collect()
}

/// Die gesetzten Konfigurations-Flags als `(Pfad, Text)`.
#[must_use]
pub fn config_pairs(matches: &ArgMatches) -> Vec<(String, String)> {
    flags()
        .iter()
        .filter_map(|flag| {
            matches
                .try_get_one::<String>(flag.path)
                .ok()
                .flatten()
                .map(|value| llm_pair(flag.path, value))
        })
        .collect()
}

/// `--llm` nimmt eine Adresse oder den Namen eines gespeicherten Servers
/// (HUM-400).
///
/// Ein Wert ohne `://` ist keine Adresse, die `llm.endpoint` annähme (nur
/// `http` und `https`), und wird zum Namen: `--llm work` ist
/// `--llm-server work`. Ein Name wählt nur unter den Servern, die der Nutzer
/// gespeichert hat; ein unbekannter lässt den Start mit `CONFIG_021`
/// ablehnen.
fn llm_pair(path: &str, value: &str) -> (String, String) {
    if path == "llm.endpoint" && !value.contains("://") {
        return (
            humanitl_config::servers::SERVER.to_owned(),
            value.to_owned(),
        );
    }
    (path.to_owned(), value.to_owned())
}

/// Der Name des Flags zu einem Schema-Pfad: `hold.timeout_secs` wird
/// `hold-timeout-secs`.
#[must_use]
pub fn flag_name(path: &str) -> String {
    path.replace(['.', '_'], "-")
}

/// Der Zweitname aus `CONVENTIONS.md` 3.8, falls es einen gibt.
#[must_use]
pub fn short_flag(path: &str) -> Option<&'static str> {
    SHORT_FLAGS
        .iter()
        .find(|(key, _)| *key == path)
        .map(|(_, flag)| *flag)
}

/// Ob das Feld nur `true` und `false` kennt.
fn is_boolean(field: &schema::Field) -> bool {
    field
        .types
        .iter()
        .all(|kind| kind == "boolean" || kind == "null")
        && field.types.iter().any(|kind| kind == "boolean")
}

/// Der Hilfetext eines Konfigurations-Flags: die englische Beschreibung
/// ([`crate::man::config_en`], das Schema selbst ist deutsch) plus der
/// Vorgabewert.
fn help_text(field: &schema::Field) -> String {
    let description = crate::man::config_en::description(&field.path)
        .unwrap_or_default()
        .trim();
    let default = field.default_literal();
    if description.is_empty() {
        format!("{} [default: {default}]", field.path)
    } else {
        format!("{description} [default: {default}]")
    }
}

/// Der Name des Wertes im Hilfetext: der Typ, wie ihn die Doku zeigt.
fn value_name(field: &schema::Field) -> String {
    let label = field.type_label.trim();
    if label.is_empty() {
        "VALUE".to_owned()
    } else {
        label.to_uppercase().replace(' ', "_")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::Path;

    use clap::Command;
    use humanitl_config::schema;

    use super::{
        AuditCmd, COMMAND_GROUPS, Cmd, ConfigCmd, FlowsCmd, MORE_HELP, RulesCmd, SHORT_FLAGS,
        SandboxCmd, command, flag_name, flags, parse,
    };

    #[test]
    fn the_command_definition_is_sound() {
        command().debug_assert();
    }

    #[test]
    fn every_config_key_of_the_schema_has_a_flag() {
        let long: Vec<String> = command()
            .get_arguments()
            .filter_map(|arg| arg.get_long().map(ToOwned::to_owned))
            .collect();

        for field in schema::leaves() {
            if field.free_table || field.path.ends_with(".*") {
                continue;
            }
            let expected = flag_name(&field.path);
            assert!(
                long.contains(&expected),
                "--{expected} is missing from the command line"
            );
        }
        // Die Schlüssel aus CONVENTIONS 3.7, wörtlich.
        for key in [
            "llm.endpoint",
            "llm.passthrough_paths",
            "hold.timeout_secs",
            "hold.ask_mode",
            "sandbox.profile",
            "sandbox.work_dir",
            "sandbox.work_mode",
            "agent.adapter",
            "agent.command",
            "recorder.retention_days",
            "ui.language",
            "ui.theme",
            "experimental.h2_upstream",
        ] {
            assert!(
                long.contains(&flag_name(key)),
                "--{} is missing from the command line",
                flag_name(key)
            );
        }
    }

    /// `--llm NAME` wählt einen gespeicherten Server, `--llm URL` setzt den
    /// Endpunkt wie bisher (HUM-400).
    #[test]
    fn llm_takes_an_address_or_the_name_of_a_saved_server() {
        let pairs = |value: &str| {
            parse(["humanitl", "run", "--llm", value])
                .expect("the flag parses")
                .config
        };
        assert_eq!(
            pairs("work"),
            vec![("llm.server".to_owned(), "work".to_owned())]
        );
        assert_eq!(
            pairs("http://127.0.0.1:1234/v1"),
            vec![(
                "llm.endpoint".to_owned(),
                "http://127.0.0.1:1234/v1".to_owned()
            )]
        );
        let named = parse(["humanitl", "run", "--llm-server", "work"])
            .expect("the generated flag parses")
            .config;
        assert_eq!(named, vec![("llm.server".to_owned(), "work".to_owned())]);
    }

    #[test]
    fn the_short_flags_of_conventions_38_are_aliases_of_the_config_flags() {
        // Ein gültiger Wert je Flag: die Aufzählungen nehmen nicht jeden Text.
        let values = [
            ("sandbox.work_dir", "/tmp/project"),
            ("sandbox.work_mode", "ro"),
            ("hold.ask_mode", "none"),
            ("llm.endpoint", "http://127.0.0.1:1234"),
            ("sandbox.backend", "podman"),
            ("sandbox.podman.runtime", "crun"),
        ];
        assert_eq!(values.len(), SHORT_FLAGS.len());

        for (path, short) in SHORT_FLAGS {
            let value = values
                .iter()
                .find(|(key, _)| key == path)
                .map(|(_, value)| *value)
                .expect("every short flag has a test value");
            let argv = vec![
                "humanitl".to_owned(),
                "daemon".to_owned(),
                "status".to_owned(),
                format!("--{short}"),
                value.to_owned(),
            ];
            let invocation = parse(argv).expect("the short flag parses");
            assert!(
                invocation
                    .config
                    .iter()
                    .any(|(key, got)| key == path && got == value),
                "--{short} does not set {path}"
            );
        }
    }

    #[test]
    fn a_double_dash_keeps_the_flags_of_the_agent() {
        let invocation = parse([
            "humanitl", "sandbox", "run", "--", "sh", "-c", "exit 5", "--json",
        ])
        .expect("the command parses");

        assert!(
            !invocation.cli.global.json,
            "--json after -- is the agent's"
        );
        let Cmd::Sandbox {
            cmd: SandboxCmd::Run { cmd, tests_dir, .. },
        } = invocation.cli.cmd
        else {
            panic!("expected sandbox run");
        };
        assert_eq!(cmd, ["sh", "-c", "exit 5", "--json"]);
        assert!(tests_dir.is_none());
    }

    #[test]
    fn the_tests_directory_is_a_flag_of_sandbox_run() {
        let invocation = parse([
            "humanitl",
            "sandbox",
            "run",
            "--tests-dir",
            "tests/escape",
            "--",
            "/bin/sh",
            "/tests/escape/esc-1-sockets.sh",
        ])
        .expect("the command parses");

        let Cmd::Sandbox {
            cmd: SandboxCmd::Run { cmd, tests_dir, .. },
        } = invocation.cli.cmd
        else {
            panic!("expected sandbox run");
        };
        assert_eq!(tests_dir.as_deref(), Some(Path::new("tests/escape")));
        assert_eq!(cmd, ["/bin/sh", "/tests/escape/esc-1-sockets.sh"]);
    }

    /// `--direct` and `--disposable` choose the mode of one run, for `run`
    /// and `sandbox run`, and never both at once (HUM-357).
    #[test]
    fn direct_and_disposable_are_flags_of_one_run_and_exclude_each_other() {
        let invocation = parse(["humanitl", "run", "--direct"]).expect("--direct parses");
        let Cmd::Run(args) = invocation.cli.cmd else {
            panic!("expected run");
        };
        assert!(args.direct && !args.disposable);

        let invocation =
            parse(["humanitl", "sandbox", "run", "--direct", "--", "true"]).expect("parses");
        let Cmd::Sandbox {
            cmd: SandboxCmd::Run {
                direct, disposable, ..
            },
        } = invocation.cli.cmd
        else {
            panic!("expected sandbox run");
        };
        assert!(direct && !disposable);

        for argv in [
            &["humanitl", "run", "--direct", "--disposable"][..],
            &[
                "humanitl",
                "sandbox",
                "run",
                "--disposable",
                "--direct",
                "--",
                "true",
            ][..],
        ] {
            let refused = parse(argv.iter().copied()).expect_err("both at once");
            assert_eq!(
                refused.kind(),
                clap::error::ErrorKind::ArgumentConflict,
                "{argv:?}"
            );
        }
    }

    #[test]
    fn global_flags_are_allowed_before_and_after_the_subcommand() {
        let before = parse(["humanitl", "--json", "config", "schema"]).expect("parses");
        let after = parse(["humanitl", "config", "schema", "--json"]).expect("parses");

        assert!(before.cli.global.json && after.cli.global.json);
        assert!(matches!(
            after.cli.cmd,
            Cmd::Config {
                cmd: ConfigCmd::Schema { profiles: false }
            }
        ));
    }

    #[test]
    fn a_config_flag_lands_in_the_cli_layer() {
        let invocation = parse([
            "humanitl",
            "--hold-timeout-secs",
            "9",
            "config",
            "get",
            "hold.timeout_secs",
        ])
        .expect("parses");

        assert_eq!(
            invocation.config,
            vec![("hold.timeout_secs".to_owned(), "9".to_owned())]
        );
    }

    #[test]
    fn a_boolean_config_flag_needs_no_value() {
        let invocation =
            parse(["humanitl", "--experimental-h2-upstream", "daemon", "status"]).expect("parses");
        assert!(
            invocation
                .config
                .iter()
                .any(|(key, value)| key == "experimental.h2_upstream" && value == "true")
        );

        let explicit = parse([
            "humanitl",
            "--experimental-h2-upstream=false",
            "daemon",
            "status",
        ])
        .expect("parses");
        assert!(
            explicit
                .config
                .iter()
                .any(|(key, value)| key == "experimental.h2_upstream" && value == "false")
        );
    }

    /// `humanitl <agent> …` liest sich genau wie `humanitl go <agent> …`,
    /// mit allen Schaltern von `go` und globalen Schaltern davor und danach
    /// (GitHub #242).
    ///
    /// Mutation proof: returning the original error from `parse` (no
    /// shortcut) fails every pair with "unrecognized subcommand".
    #[test]
    fn an_agent_word_is_the_same_as_go_with_it() {
        for agent in humanitl_sandbox::agent::AdapterRegistry::builtin().ids() {
            for (short, long) in [
                (
                    vec!["humanitl", agent, "--dir", "X"],
                    vec!["humanitl", "go", agent, "--dir", "X"],
                ),
                (
                    vec!["humanitl", "--json", agent, "--disposable", "--kernel"],
                    vec![
                        "humanitl",
                        "--json",
                        "go",
                        agent,
                        "--disposable",
                        "--kernel",
                    ],
                ),
                (
                    vec![
                        "humanitl",
                        "--profile",
                        agent,
                        agent,
                        "--ro",
                        "--",
                        "--resume",
                    ],
                    vec![
                        "humanitl",
                        "--profile",
                        agent,
                        "go",
                        agent,
                        "--ro",
                        "--",
                        "--resume",
                    ],
                ),
                (
                    vec!["humanitl", agent, "--rw", "--ask", "ui", "--yes"],
                    vec!["humanitl", "go", agent, "--rw", "--ask", "ui", "--yes"],
                ),
            ] {
                let short =
                    parse(short.clone()).unwrap_or_else(|error| panic!("{short:?}: {error}"));
                let long = parse(long).expect("go parses");
                assert!(matches!(short.cli.cmd, Cmd::Go(_)), "{short:?}");
                assert_eq!(format!("{short:?}"), format!("{long:?}"));
            }
        }
    }

    /// Ein Unterkommando gewinnt, ein Tippfehler bleibt der Fehler von
    /// `clap`, ein unbekanntes Wort ebenso, und ein Fehler hinter dem
    /// Agentenwort ist der Fehler von `go` (GitHub #242).
    #[test]
    fn a_subcommand_wins_and_unknown_words_stay_errors() {
        let ids = humanitl_sandbox::agent::AdapterRegistry::builtin().ids();
        for (_, names) in COMMAND_GROUPS {
            for name in *names {
                assert!(!ids.contains(name), "{name} is a command and an agent id");
            }
        }
        assert!(matches!(
            parse(["humanitl", "setup"]).expect("setup").cli.cmd,
            Cmd::Setup(_)
        ));
        for word in ["stup", "cluade", "frobnicate"] {
            let error = parse(["humanitl", word]).expect_err(word);
            assert_eq!(
                error.kind(),
                clap::error::ErrorKind::InvalidSubcommand,
                "{word}"
            );
            assert_eq!(super::unknown_subcommand(&error).as_deref(), Some(word));
        }
        // Unter einer Gruppe ist das Agentenwort ein unbekanntes
        // Unterkommando dieser Gruppe, und der Fehler nennt es, nicht `go`.
        for (group, word) in [("agents", "claude"), ("sandbox", "pi"), ("llm", "opencode")] {
            let error = parse(["humanitl", group, word]).expect_err(word);
            assert_eq!(
                error.kind(),
                clap::error::ErrorKind::InvalidSubcommand,
                "{group} {word}"
            );
            assert_eq!(
                super::unknown_subcommand(&error).as_deref(),
                Some(word),
                "{group} {word}: {error}"
            );
        }
        let error = parse(["humanitl", "claude", "--bogus"]).expect_err("--bogus");
        assert_eq!(error.kind(), clap::error::ErrorKind::UnknownArgument);
        let error = parse(["humanitl", "claude", "--help"]).expect_err("help");
        assert_eq!(error.kind(), clap::error::ErrorKind::DisplayHelp);
        assert!(error.to_string().contains("humanitl go"), "{error}");
    }

    #[test]
    fn an_enum_flag_only_takes_its_own_values() {
        assert!(parse(["humanitl", "--ask", "terminal", "daemon", "status"]).is_ok());
        assert!(parse(["humanitl", "--ask", "shout", "daemon", "status"]).is_err());
    }

    /// `humanitl --help` so, wie ein Terminal ohne Farben es zeigt.
    fn root_help() -> String {
        let mut cmd = command();
        cmd.render_help().to_string()
    }

    /// `humanitl --help` passt auf einen Bildschirm von 80x40 und zeigt genau
    /// das: Zweck, Aufruf, Unterkommandos in Gruppen, Schalter, Verweis
    /// (GitHub #137). Der Schnappschuss hält den Text fest; wer ihn ändert,
    /// ändert ihn hier mit.
    #[test]
    fn the_root_help_is_one_screen() {
        let text = root_help();
        assert!(
            text.lines().count() <= 40,
            "{} lines:\n{text}",
            text.lines().count()
        );
        for line in text.lines() {
            assert!(
                line.chars().count() <= 80,
                "longer than 80 columns: {line:?}"
            );
        }
        assert_eq!(text, ROOT_HELP);
    }

    /// `-h`, `--help` und `humanitl help` zeigen dieselbe kurze Hilfe.
    #[test]
    fn every_way_to_ask_for_help_shows_the_short_help() {
        for argv in [
            &["humanitl", "--help"][..],
            &["humanitl", "-h"][..],
            &["humanitl", "help"][..],
        ] {
            let error = parse(argv.iter().copied()).expect_err("help is no invocation");
            assert_eq!(error.kind(), clap::error::ErrorKind::DisplayHelp);
            assert_eq!(error.to_string(), ROOT_HELP, "{argv:?}");
        }
    }

    /// Der erwartete Text von `humanitl --help`.
    const ROOT_HELP: &str = include_str!("../tests/fixtures/root_help.txt");

    /// Jedes sichtbare Unterkommando steht in genau einer Gruppe von
    /// `--help`, und jede Gruppe nennt nur Unterkommandos, die es gibt.
    #[test]
    fn every_command_is_in_one_group() {
        let cmd = command();
        let mut grouped: Vec<&str> = COMMAND_GROUPS
            .iter()
            .flat_map(|(_, names)| names.iter().copied())
            .collect();
        grouped.sort_unstable();
        let mut visible: Vec<&str> = cmd
            .get_subcommands()
            .filter(|sub| !sub.is_hide_set())
            .map(Command::get_name)
            .collect();
        visible.sort_unstable();
        assert_eq!(grouped, visible);
        assert!(root_help().ends_with(&format!("{MORE_HELP}\n")));
    }

    /// Die kurze Hilfe (`-h`) jedes Befehls passt in 80 Spalten: `clap`
    /// bricht ohne das Merkmal `wrap_help` nicht um, also ist jede erste Zeile
    /// eines Befehls und jedes Schalters kurz, und der Rest steht in der
    /// langen Hilfe (GitHub #137). Die Überschrift der langen Hilfe ist
    /// dieselbe kurze Zeile.
    #[test]
    fn every_short_help_fits_80_columns() {
        fn walk(cmd: &mut Command, path: &str, long_lines: &mut Vec<String>) {
            let short = cmd.render_help().to_string();
            for line in short.lines() {
                if line.chars().count() > 80 {
                    long_lines.push(format!("{path} -h: {line}"));
                }
            }
            if let Some(about) = cmd.get_about().map(ToString::to_string)
                && about.chars().count() > 78
            {
                long_lines.push(format!("{path} about: {about}"));
            }
            for sub in cmd.get_subcommands_mut() {
                let sub_path = format!("{path} {}", sub.get_name());
                walk(sub, &sub_path, long_lines);
            }
        }
        let mut cmd = command();
        cmd.build();
        let mut long_lines = Vec::new();
        walk(&mut cmd, "humanitl", &mut long_lines);
        assert!(
            long_lines.is_empty(),
            "{} lines over 80 columns:\n{}",
            long_lines.len(),
            long_lines.join("\n")
        );
    }

    /// Druckt jede gekürzte erste Zeile mit dem Original (zum Durchsehen:
    /// `cargo test -p humanitl --bin humanitl list_shortened -- --ignored
    /// --nocapture`).
    #[test]
    #[ignore = "a listing for review, not a check"]
    fn list_shortened() {
        fn walk(cmd: &Command, path: &str) {
            if let (Some(about), Some(long)) = (cmd.get_about(), cmd.get_long_about()) {
                println!("CMD {path}: {about}");
                let _ = long;
            }
            for arg in cmd.get_arguments() {
                if let (Some(help), Some(_)) = (arg.get_help(), arg.get_long_help()) {
                    println!("ARG {path} {}: {help}", arg.get_id());
                }
            }
            for sub in cmd.get_subcommands() {
                walk(sub, &format!("{path} {}", sub.get_name()));
            }
        }
        walk(&command(), "humanitl");
    }

    /// Keine Hilfe irgendeines Befehls nennt ein Konfigurations-Flag, weder
    /// in der kurzen noch in der langen Form, und keine ist deutsch.
    #[test]
    fn no_help_lists_a_config_flag() {
        fn walk(cmd: &mut Command, path: &str) {
            let short = cmd.render_help().to_string();
            let long = cmd.render_long_help().to_string();
            // Ein aufgeführter Schalter beginnt seine Zeile (`--x`, `-x, --x`);
            // im Fließtext eines Hilfetexts darf ein Flag genannt werden.
            // `clap` rückt einen Schalter um 2 oder 6 Leerzeichen ein, eine
            // umbrochene Fortsetzung tiefer.
            let listed: Vec<&str> = short
                .lines()
                .chain(long.lines())
                .filter(|line| line.len() - line.trim_start().len() <= 6)
                .map(str::trim_start)
                .filter(|line| line.starts_with('-'))
                .collect();
            for flag in flags() {
                for name in std::iter::once(flag.long.as_str()).chain(flag.short) {
                    let option = format!("--{name}");
                    // Nur der Kopf der Zeile, vor der Beschreibung (zwei
                    // Leerzeichen), nennt den Schalter selbst.
                    let hit = listed.iter().find(|line| {
                        line.split("  ")
                            .next()
                            .unwrap_or_default()
                            .split([' ', ',', '[', '='])
                            .any(|word| word == option)
                    });
                    assert!(hit.is_none(), "`{path} --help` lists {option}: {hit:?}");
                }
            }
            crate::man::assert_no_german(path, &short);
            crate::man::assert_no_german(path, &long);
            for sub in cmd.get_subcommands_mut() {
                let sub_path = format!("{path} {}", sub.get_name());
                walk(sub, &sub_path);
            }
        }
        let mut cmd = command();
        cmd.build();
        walk(&mut cmd, "humanitl");
    }

    /// Ein verborgenes Konfigurations-Flag liest sich wie vorher, vor und nach
    /// dem Unterkommando, mit seinem Zweitnamen und mit `=`.
    #[test]
    fn a_hidden_config_flag_still_parses() {
        let hidden = command()
            .get_arguments()
            .filter(|arg| arg.get_long() == Some("sandbox-work-mode"))
            .all(clap::Arg::is_hide_set);
        assert!(hidden, "--sandbox-work-mode is hidden from --help");
        for argv in [
            &["humanitl", "--sandbox-work-mode", "ro", "run"][..],
            &["humanitl", "run", "--sandbox-work-mode=ro"][..],
            &["humanitl", "run", "--work-mode", "ro"][..],
        ] {
            let invocation = parse(argv.iter().copied()).expect("the hidden flag parses");
            assert_eq!(
                invocation.config,
                vec![("sandbox.work_mode".to_owned(), "ro".to_owned())],
                "{argv:?}"
            );
        }
        assert!(parse(["humanitl", "run", "--sandbox-work-mode", "rx"]).is_err());
    }

    /// `audit export` nimmt beide Grenzen und das Ziel entgegen; `--format`
    /// nimmt nur die beiden Formate des Vertrags.
    #[test]
    fn audit_export_reads_its_range_and_refuses_an_unknown_format() {
        let invocation = parse([
            "humanitl",
            "audit",
            "export",
            "--format",
            "csv",
            "--out",
            "/tmp/audit.csv",
            "--since",
            "2026-09-01T00:00:00Z",
        ])
        .expect("parses");
        let Cmd::Audit {
            cmd:
                AuditCmd::Export {
                    format,
                    out,
                    since,
                    until,
                    file,
                },
        } = invocation.cli.cmd
        else {
            panic!("expected audit export");
        };
        assert_eq!(format, "csv");
        assert_eq!(out, Path::new("/tmp/audit.csv"));
        assert_eq!(since.as_deref(), Some("2026-09-01T00:00:00Z"));
        assert_eq!(until, None);
        assert_eq!(file, None);

        assert!(
            parse([
                "humanitl", "audit", "export", "--format", "xml", "--out", "/tmp/a"
            ])
            .is_err(),
            "only jsonl and csv are in the contract"
        );
    }

    /// `config get` ohne Schlüssel ist die ganze Konfiguration und kein
    /// Aufruffehler.
    #[test]
    fn config_get_without_a_key_is_every_leaf() {
        let invocation = parse(["humanitl", "config", "get", "--origin"]).expect("parses");
        let Cmd::Config {
            cmd: ConfigCmd::Get { key, origin },
        } = invocation.cli.cmd
        else {
            panic!("expected config get");
        };
        assert_eq!(key, None);
        assert!(origin);
    }

    #[test]
    fn a_rule_is_written_field_by_field() {
        let invocation = parse([
            "humanitl",
            "rules",
            "add",
            "--action",
            "allow",
            "--host",
            "**.github.com",
            "--method",
            "get",
            "--method",
            "POST",
            "--port",
            "8443",
            "--expires",
            "session",
            "--allow-private",
        ])
        .expect("parses");

        let Cmd::Rules {
            cmd: RulesCmd::Add { rule },
        } = invocation.cli.cmd
        else {
            panic!("expected rules add");
        };
        assert_eq!(rule.action.as_deref(), Some("allow"));
        assert_eq!(rule.host.as_deref(), Some("**.github.com"));
        // `ignore_case` lässt die Schreibweise des Nutzers stehen; die
        // Übersetzung in die Wire-Form macht daraus GET und POST.
        assert_eq!(rule.method, ["get", "POST"]);
        assert_eq!(rule.port, Some(8443));
        assert_eq!(rule.expires.as_deref(), Some("session"));
        assert_eq!(rule.allow_private, Some(true));
    }

    #[test]
    fn a_rule_only_takes_the_actions_and_methods_of_the_contract() {
        assert!(parse(["humanitl", "rules", "add", "--action", "shout"]).is_err());
        assert!(parse(["humanitl", "rules", "add", "--method", "PROPFIND"]).is_err());
        assert!(parse(["humanitl", "rules", "add", "--port", "0"]).is_err());
        assert!(parse(["humanitl", "rules", "reorder", "id", "0"]).is_err());
    }

    #[test]
    fn a_filter_may_be_several_words_and_the_order_is_a_flag() {
        let invocation = parse([
            "humanitl",
            "flows",
            "list",
            "host:github.com",
            "findings:>0",
            "--sort",
            "size",
            "--asc",
        ])
        .expect("parses");

        let Cmd::Flows {
            cmd:
                FlowsCmd::List {
                    filter,
                    sort,
                    asc,
                    limit,
                    passthrough,
                },
        } = invocation.cli.cmd
        else {
            panic!("expected flows list");
        };
        assert_eq!(filter, ["host:github.com", "findings:>0"]);
        assert_eq!(sort, "size");
        assert!(asc);
        assert_eq!(limit, 0);
        assert!(!passthrough, "the model traffic stays out unless asked for");
    }

    /// `--passthrough` nimmt die Durchreiche zum Modell in die Liste (HUM-316).
    #[test]
    fn passthrough_is_a_flag_of_flows_list() {
        let invocation = parse(["humanitl", "flows", "list", "--passthrough"]).expect("parses");
        let Cmd::Flows {
            cmd: FlowsCmd::List { passthrough, .. },
        } = invocation.cli.cmd
        else {
            panic!("expected flows list");
        };
        assert!(passthrough);
    }

    #[test]
    fn raw_needs_a_body() {
        assert!(parse(["humanitl", "flows", "show", "id", "--raw"]).is_err());
        assert!(
            parse([
                "humanitl", "flows", "show", "id", "--body", "response", "--raw"
            ])
            .is_ok()
        );
    }
}
