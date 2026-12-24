//! Login and configuration of a depot agent as maintenance runs (ADR-0023
//! points 4 and 7, HUM-520).
//!
//! Both run the depot program in a sandbox without a project, like an
//! install ([`super::maintenance`]): a work directory of their own as `HOME`,
//! the program directory read-only, and a writable copy of the depot's
//! configuration and credential file as the agent's configuration directory
//! ([`super::Scratch`]). What happens to that copy afterwards differs:
//!
//! - **Login** ([`MaintenanceTask::Login`]): the adapter's login command
//!   ([`LoginRecipe`]), its login hosts as `allow` rules of this run alone.
//!   After the run only the credential file goes back, through the guard
//!   ([`super::credential::take_back`] with [`Origin::Login`]), and, where the
//!   adapter names them, single fields of another file
//!   ([`super::credential::take_named_fields`]). Every other change of the
//!   run is discarded with the copy.
//! - **Configuration** ([`MaintenanceTask::Config`]): the agent itself, so
//!   the person can change its settings. Afterwards the daemon lays the
//!   changed copy aside (`agents/.maintenance/<id>.config-pending/`) and
//!   lists what changed, with the keys that run commands highlighted
//!   ([`ConfigChange`]); `config/` changes only when the
//!   person confirms ([`accept_config`]). The credential file never goes
//!   this way; a renewal in the run goes through the guard like in any
//!   session.

use std::ffi::OsString;
use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};

use humanitl_config::Paths;
use humanitl_config::secret::KeyStore;
use humanitl_core::diagnostics::codes::{AGENT_008, AGENT_011, AGENT_014, AGENT_015, AGENT_019};
use humanitl_core::ids::{RuleId, SessionId};
use humanitl_core::rule::{Action, Expiry, HostPattern, Matcher, Rule};
use humanitl_core::{Diagnostic, FixAction, HostName, Scheme, Severity};

use super::credential::{self, Origin, Refused, TakeBack, Taken};
use super::credential_export;
use super::maintenance::{self, MaintenanceTask};
use super::recipe::{
    CredentialExport, DepotRecipe, KnownAgent, LoginFlow, LoginRecipe, TokenSignIn,
};
use super::scratch::{self, SCRATCH_CAP_BYTES, Scratch};
use super::seal::CredentialKeys;
use super::sign_in::{self, Caught, KeptNote};
use super::store::{Depot, Installed, Reservation};
use super::{DEPOT_CONFIG_DST, DepotMount};

mod changes;

use changes::diff;
pub use changes::{Change, ConfigChange, ConfigChanges, Omitted, Unchecked};
/// The directory of a pending configuration, beside the depots.
const PENDING_SUFFIX: &str = "config-pending";

/// Where a configuration run's copy is gathered before it becomes the
/// pending proposal with one `rename` (HUM-521): a restart in the middle of
/// the copy leaves only this, never a partial proposal.
const STAGING_SUFFIX: &str = "config-staging";
/// The most entries the configuration copy may hold to be laid aside.
const CONFIG_ENTRIES_CAP: usize = 10_000;

/// A prepared login or configuration run.
#[derive(Debug)]
pub struct AgentRun {
    agent: &'static KnownAgent,
    recipe: DepotRecipe,
    task: MaintenanceTask,
    session: SessionId,
    depot: Depot,
    installed: Installed,
    paths: Paths,
    work: PathBuf,
    copy: Scratch,
    /// The key of a sealed depot (HUM-523), for the copy and the guard.
    keys: Option<CredentialKeys>,
    /// One run or switch per agent at a time.
    _lock: Reservation,
}

/// What a finished login took over.
#[derive(Debug)]
pub struct LoginDone {
    /// The guard's answer: [`Taken::Stored`], or [`Taken::Nothing`] when the
    /// stored login is unchanged.
    pub taken: Taken,
    /// The named fields taken over.
    pub named: Vec<String>,
}

/// A failed login.
#[derive(Debug)]
pub struct LoginFailed {
    /// `AGENT_014` with the reason.
    pub found: Diagnostic,
    /// The guard's refusal, for the audit log, when it was the reason.
    pub refused: Option<Refused>,
    /// A credential file stored before a later step failed, for the audit
    /// log: every change of the stored file gets its record.
    pub stored: Option<Taken>,
    /// The earlier credential file put back after that failure (a login is
    /// all or nothing), for the audit log; `new` is empty when there was
    /// none before and the new file was removed.
    pub restored: Option<Taken>,
}

/// What a configuration run laid aside for confirmation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConfigProposal {
    /// The changed files, and the identifier a consent to them names.
    pub changes: ConfigChanges,
    /// What the guard said about the credential file of the run, if it
    /// changed.
    pub credential: Option<Result<Taken, Refused>>,
}

/// Prepares a login or configuration run of `agent`.
///
/// # Errors
///
/// `AGENT_015` for an agent without a depot recipe or a configuration run
/// of an agent whose configuration no variable moves, `AGENT_014` for a login
/// the adapter cannot do yet (no login run, no credential format, an API key
/// only), `AGENT_008` without an installed version, `AGENT_013` for a depot
/// that fails its checks, `AGENT_011` while another run of the agent is
/// prepared.
pub fn prepare(
    paths: &Paths,
    agent: &'static KnownAgent,
    task: MaintenanceTask,
    session: SessionId,
    keys: Option<CredentialKeys>,
) -> Result<AgentRun, Diagnostic> {
    prepare_in(
        paths,
        agent,
        task,
        session,
        Depot::of(paths, agent.id),
        keys,
    )
}

pub(crate) fn prepare_in(
    paths: &Paths,
    agent: &'static KnownAgent,
    task: MaintenanceTask,
    session: SessionId,
    depot: Depot,
    keys: Option<CredentialKeys>,
) -> Result<AgentRun, Diagnostic> {
    let recipe = agent.recipe.ok_or_else(|| {
        Diagnostic::builder(AGENT_015, Severity::Error)
            .why(format!(
                "the adapter of {} brings no recipe for the isolated installation yet",
                agent.display_name
            ))
            .build()
    })?;
    if !task.runs_agent() {
        return Err(Diagnostic::builder(AGENT_015, Severity::Error)
            .why(format!("a {} run is no run of the agent", task.as_str()))
            .build());
    }
    if task == MaintenanceTask::Login {
        login_possible(agent, &recipe)?;
    }
    if task == MaintenanceTask::Config && recipe.config_env.is_none() {
        // Nothing points the agent at the copy (`agy`, HUM-517): what the
        // run wrote would never be read by a session.
        return Err(Diagnostic::builder(AGENT_015, Severity::Error)
            .why(format!(
                "{} keeps its configuration in the session's own home; no variable points it \
                 at a copy from the isolated installation, so a configuration run would change nothing a \
                 session reads",
                agent.display_name
            ))
            .fix(FixAction::CopyCommand(format!(
                "humanitl agents status {}",
                agent.id
            )))
            .build());
    }
    if task == MaintenanceTask::Config
        && let Some(reason) = recipe.config_refused
    {
        return Err(Diagnostic::builder(AGENT_015, Severity::Error)
            .why(format!(
                "{} has no configuration run: {reason}",
                agent.display_name
            ))
            .fix(FixAction::CopyCommand(format!(
                "humanitl agents status {}",
                agent.id
            )))
            .build());
    }
    let installed = depot.installed().map_err(|found| {
        if found.code == AGENT_008 {
            Diagnostic::builder(AGENT_008, Severity::Error)
                .why(format!(
                    "the isolated installation holds no version of {} to {} with",
                    agent.display_name,
                    if task == MaintenanceTask::Login {
                        "log in"
                    } else {
                        "configure"
                    }
                ))
                .fix(FixAction::CopyCommand(format!(
                    "humanitl agents install {}",
                    agent.id
                )))
                .build()
        } else {
            found
        }
    })?;
    let lock = maintenance::maintenance_lock(&depot)?;
    // Ein Rest aus einem abgebrochenen Konfigurationslauf (HUM-521): unter
    // der Wartungssperre läuft keine Kopie dorthin, er kann weg.
    let _ = std::fs::remove_dir_all(staging_dir(paths, agent.id));
    let reservation = depot.reserve_for_session()?;
    let work = maintenance::work_dir(paths, agent.id, session);
    let _ = std::fs::remove_dir_all(&work);
    for dir in [work.parent().map(Path::to_path_buf), Some(work.clone())]
        .into_iter()
        .flatten()
    {
        super::adopt::make_dir(&dir).map_err(|err| {
            Diagnostic::builder(AGENT_011, Severity::Error)
                .why(format!(
                    "its own working folder {} of the session cannot be created ({err})",
                    dir.display()
                ))
                .build()
        })?;
    }
    let copy = scratch::create(paths, session, &depot, Some(reservation), keys.as_ref())?;
    Ok(AgentRun {
        agent,
        recipe,
        task,
        session,
        depot,
        installed,
        paths: paths.clone(),
        work,
        copy,
        keys,
        _lock: lock,
    })
}

/// What [`logout`] removed (GitHub #191).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoggedOut {
    /// The token of a sign-in from the keyring, with its record.
    pub token: bool,
    /// Credential files of the depot.
    pub file: bool,
    /// An earlier entry that stays in the keyring ([`sign_in::Forgotten`]).
    pub leftover: Option<Diagnostic>,
}

/// Removes the stored sign-in of `agent` (GitHub #191): the token of a
/// sign-in that ends in one ([`sign_in::forget`]) and every credential file
/// of its depot, under the depot's credential lock. The next session starts
/// without it; a running one keeps what it has. Nothing stored is no error.
///
/// # Errors
///
/// `AGENT_014` when the keyring entry, its record or a credential file
/// stays; the findings of the credential lock.
pub fn logout(
    paths: &Paths,
    agent: &KnownAgent,
    store: &KeyStore,
) -> Result<LoggedOut, Diagnostic> {
    let sign_in::Forgotten {
        removed: token,
        leftover,
    } = sign_in::forget(paths, store, agent.id)?;
    let depot = Depot::of(paths, agent.id);
    let mut file = false;
    if depot.logged_in() {
        let _held = credential::lock(&depot)?;
        let entries = std::fs::read_dir(depot.credentials_dir()).map_err(|err| {
            logout_failed(
                agent,
                &format!("its credential files cannot be read ({err})"),
            )
        })?;
        for entry in entries.flatten() {
            let path = entry.path();
            if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file()) {
                std::fs::remove_file(&path).map_err(|err| {
                    logout_failed(agent, &format!("{} stays ({err})", path.display()))
                })?;
                file = true;
            }
        }
    }
    Ok(LoggedOut {
        token,
        file,
        leftover,
    })
}

fn logout_failed(agent: &KnownAgent, why: &str) -> Diagnostic {
    Diagnostic::builder(AGENT_014, Severity::Error)
        .why(format!(
            "the login of {} was not removed: {why}",
            agent.display_name
        ))
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents logout {}",
            agent.id
        )))
        .build()
}

/// Whether the adapter of `agent` declares everything a login run needs; the
/// status offers `login` only then (HUM-521).
#[must_use]
pub fn login_declared(agent: &KnownAgent) -> bool {
    agent
        .recipe
        .as_ref()
        .is_some_and(|recipe| login_possible(agent, recipe).is_ok())
}

/// Whether the adapter can log in at all, `AGENT_014` otherwise.
fn login_possible(agent: &KnownAgent, recipe: &DepotRecipe) -> Result<(), Diagnostic> {
    // A sign-in that ends in a token needs no credential file and no
    // format of one (GitHub #191).
    let token = recipe.login_run.is_some_and(|login| login.token.is_some());
    let why = if recipe.login == LoginFlow::ApiKeyOnly {
        Some(format!(
            "{} takes an API key from Humanitl's keyring in the isolated installation; there is no login to \
             store, and the host's keyring and session bus never reach a sandbox",
            agent.display_name
        ))
    } else if !token && (recipe.credential_file.is_none() || recipe.credential_format.is_none()) {
        Some(format!(
            "the adapter of {} declares no format of its credential file yet, so the guard \
             would take nothing back; nothing is guessed",
            agent.display_name
        ))
    } else if recipe.login_run.is_none() {
        Some(format!(
            "the adapter of {} declares no login run yet",
            agent.display_name
        ))
    } else {
        None
    };
    // An agent that only takes a key gets the command that stores one;
    // every other refusal points at the status.
    let fix = if recipe.login == LoginFlow::ApiKeyOnly {
        "humanitl llm key set".to_owned()
    } else {
        format!("humanitl agents status {}", agent.id)
    };
    match why {
        None => Ok(()),
        Some(why) => Err(Diagnostic::builder(AGENT_014, Severity::Error)
            .why(why)
            .fix(FixAction::CopyCommand(fix))
            .build()),
    }
}

impl AgentRun {
    /// The agent.
    #[must_use]
    pub fn agent(&self) -> &'static KnownAgent {
        self.agent
    }

    /// The recipe of the agent.
    #[must_use]
    pub fn recipe(&self) -> DepotRecipe {
        self.recipe
    }

    /// Login or configuration.
    #[must_use]
    pub fn task(&self) -> MaintenanceTask {
        self.task
    }

    /// The work directory on the host, the run's `HOME` at
    /// [`maintenance::MAINTENANCE_HOME_DST`].
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.work
    }

    /// The login recipe; `None` for a configuration run.
    #[must_use]
    pub fn login(&self) -> Option<&LoginRecipe> {
        match self.task {
            MaintenanceTask::Login => self.recipe.login_run.as_ref(),
            _ => None,
        }
    }

    /// The mount of the depot program and the configuration copy.
    #[must_use]
    pub fn mount(&self) -> DepotMount {
        let mut env: Vec<(String, String)> = self
            .recipe
            .config_env
            .map(|key| (key.to_owned(), DEPOT_CONFIG_DST.to_owned()))
            .into_iter()
            .collect();
        env.extend(
            self.recipe
                .update_off
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned())),
        );
        DepotMount {
            agent: self.agent.id.to_owned(),
            version: self.installed.version.clone(),
            program_dir: self.installed.dir.clone(),
            program: self.recipe.program.to_owned(),
            scratch: Some(self.copy.path().to_path_buf()),
            env,
        }
    }

    /// The command: the depot program, with the login words for a login and
    /// the recipe's words ([`super::ConfigRun::args`]) for a configuration run.
    /// A login whose installed version exports its credentials (GitHub
    /// #266, [`CredentialExport`]) starts behind the recipe's launcher:
    /// `/bin/sh -c <launcher> <program name> <program> <login words>`.
    #[must_use]
    pub fn command(&self) -> Vec<OsString> {
        let program = self.mount().program_dst().into_os_string();
        let mut command = match self.export() {
            Some(export) => vec![
                OsString::from("/bin/sh"),
                OsString::from("-c"),
                OsString::from(export.launcher),
                OsString::from(self.recipe.program),
                program,
            ],
            None => vec![program],
        };
        let args = match self.login() {
            Some(login) => login.args,
            None => self.recipe.config_run.args,
        };
        command.extend(args.iter().map(OsString::from));
        command
    }

    /// The export of this login run (GitHub #266): the recipe's, when the
    /// installed version keeps its credentials outside the credential file.
    #[must_use]
    pub fn export(&self) -> Option<&'static CredentialExport> {
        self.login()
            .and_then(|login| login.export)
            .filter(|export| export.applies_to(&self.installed.version))
    }

    /// The variables of the run besides the mount's: `HOME`.
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        vec![(
            "HOME".to_owned(),
            maintenance::MAINTENANCE_HOME_DST.to_owned(),
        )]
    }

    /// The `allow` rules of a login: one per login host, HTTPS on port 443,
    /// every method (a login posts), valid only for this session. None for a
    /// configuration run: the agent's traffic is held like in any session.
    #[must_use]
    pub fn session_rules(&self) -> Vec<Rule> {
        let Some(login) = self.login() else {
            return Vec::new();
        };
        login
            .hosts
            .iter()
            .filter_map(|host| {
                let name = HostName::parse(host.host).ok()?;
                Some(
                    Rule::new(
                        RuleId::new(),
                        Action::Allow,
                        Matcher::host(HostPattern::Exact(name))
                            .with_scheme(Scheme::Https)
                            .with_port(443),
                    )
                    .with_expiry(Expiry::Session(self.session))
                    .with_note(format!(
                        "Login of {} into the depot, this run only. Source: {}",
                        self.agent.display_name, host.evidence
                    )),
                )
            })
            .collect()
    }

    /// The form of the token this login ends in (GitHub #191); `None` for
    /// a login that leaves a credential file, and for a configuration run.
    #[must_use]
    pub fn token_form(&self) -> Option<TokenSignIn> {
        self.login().and_then(|login| login.token)
    }

    /// Takes a sign-in that ends in a token over (GitHub #191): exactly one
    /// token of the declared form from the run's output (`caught`), stored
    /// in `store` under the agent's own name with `now`. Nothing of the
    /// run's configuration copy goes anywhere; it goes with the copy.
    ///
    /// # Errors
    ///
    /// `AGENT_014` for a run that failed, no token, two different tokens or
    /// one out of its form, and when the keyring or the record does not
    /// take it. The text names counts and the form, never the token.
    pub fn commit_token(
        self,
        succeeded: bool,
        own_loopback: bool,
        caught: &Caught,
        store: &KeyStore,
        now: std::time::SystemTime,
    ) -> Result<KeptNote, Diagnostic> {
        let agent = self.agent;
        let Some(form) = self.token_form() else {
            return Err(login_failed(
                agent,
                &self.recipe,
                "the adapter declares no token for this sign-in",
                own_loopback,
            ));
        };
        if !succeeded {
            return Err(login_failed(
                agent,
                &self.recipe,
                "the sign-in ended with an error; its output in the terminal names the cause",
                own_loopback,
            ));
        }
        let token = caught
            .token(&form)
            .map_err(|found| login_failed(agent, &self.recipe, &found.why, own_loopback))?;
        sign_in::keep(&self.paths, store, agent.id, &token, now)
    }

    /// Takes the login over: the credential file through the guard, then the
    /// named fields. Every other change of the run goes with the copy.
    ///
    /// `succeeded` is whether the login command ended with status 0 and the
    /// guarantees held; `own_loopback` whether the backend gives the sandbox
    /// a loopback of its own (for the reason of a failure).
    ///
    /// # Errors
    ///
    /// `AGENT_014` for a failed login, no credential file, or a file the
    /// guard refused (then with [`LoginFailed::refused`]). While the stored
    /// login is damaged, trying again ends the same way, so the finding then
    /// offers the logout (GitHub #304).
    pub fn commit_login(
        self,
        succeeded: bool,
        own_loopback: bool,
    ) -> Result<LoginDone, LoginFailed> {
        self.take_login(succeeded, own_loopback)
            .map_err(|mut failed| {
                if let (Some(file), Some(format)) =
                    (self.recipe.credential_file, self.recipe.credential_format)
                    && credential::stored_is_damaged(&self.depot, file, &format, self.keys.as_ref())
                {
                    let (why, fix) = credential::damaged_login(self.agent);
                    failed.found = Diagnostic::builder(AGENT_014, Severity::Error)
                        .why(format!("no login was stored: {why}"))
                        .fix(fix)
                        .build();
                }
                failed
            })
    }

    /// The body of [`AgentRun::commit_login`].
    fn take_login(&self, succeeded: bool, own_loopback: bool) -> Result<LoginDone, LoginFailed> {
        let agent = self.agent;
        let failed = |why: String| LoginFailed {
            found: login_failed(agent, &self.recipe, &why, own_loopback),
            refused: None,
            stored: None,
            restored: None,
        };
        if !succeeded {
            // An export a failed run left goes at once, not with the copy.
            if let Some(export) = self.export() {
                credential_export::discard(self.copy.path(), export);
            }
            return Err(failed(
                "the login ended with an error; its output in the terminal names the cause"
                    .to_owned(),
            ));
        }
        let (Some(file), Some(format)) =
            (self.recipe.credential_file, self.recipe.credential_format)
        else {
            return Err(failed(
                "the adapter declares no credential format".to_owned(),
            ));
        };
        // An agent that keeps its logins elsewhere left an export: it
        // becomes the credential file of the copy, which the guard below
        // judges like any login's (GitHub #266).
        if let Some(export) = self.export() {
            credential_export::take_over(self.copy.path(), export, file).map_err(&failed)?;
        }
        // Everything is checked before anything is written: named fields
        // out of their form leave the stored login as it was.
        let named = self.recipe.login_run.and_then(|login| login.named);
        let update = match &named {
            Some(named) => credential::prepare_named_fields(self.copy.path(), &self.depot, named)
                .map_err(|found| failed(found.why))?,
            None => None,
        };
        let request = TakeBack {
            depot: &self.depot,
            file,
            format: &format,
            session: self.session,
            base: self.copy.base(file),
            origin: Origin::Login,
            keys: self.keys.as_ref(),
        };
        // One lock across storing, writing the named fields and, should the
        // latter fail, putting the earlier login back: all or nothing.
        let held = credential::lock(&self.depot).map_err(|found| failed(found.why))?;
        let before = credential::snapshot(&self.depot, file, self.keys.as_ref(), &held)
            .map_err(|found| failed(found.why))?;
        let taken = match credential::take_back_held(self.copy.path(), &request, &held) {
            Ok(Taken::Nothing) if !self.depot.logged_in() => {
                return Err(failed(format!(
                    "the login left no credential file {file} in its configuration directory"
                )));
            }
            Ok(taken) => taken,
            Err(refused) => {
                return Err(LoginFailed {
                    found: login_failed(
                        agent,
                        &self.recipe,
                        &format!(
                            "the guard refused its credential file: {}",
                            refused.found.why
                        ),
                        own_loopback,
                    ),
                    refused: Some(refused),
                    stored: None,
                    restored: None,
                });
            }
        };
        let named = match (named, update) {
            (Some(named), Some(update)) => {
                match credential::write_named_fields(&self.depot, &named, &update, &held) {
                    Ok(keys) => keys,
                    Err(found) => {
                        return Err(self.undo(&taken, &before, &held, &found.why, own_loopback));
                    }
                }
            }
            _ => Vec::new(),
        };
        Ok(LoginDone { taken, named })
    }

    /// After the named fields could not be written: the credential file this
    /// login stored is replaced by the earlier one again, so no later session
    /// gets the new login without its account fields.
    fn undo(
        &self,
        taken: &Taken,
        before: &credential::Snapshot,
        held: &credential::CredentialLock,
        why: &str,
        own_loopback: bool,
    ) -> LoginFailed {
        let Taken::Stored { new, .. } = taken else {
            return LoginFailed {
                found: login_failed(self.agent, &self.recipe, why, own_loopback),
                refused: None,
                stored: None,
                restored: None,
            };
        };
        let file = self.recipe.credential_file.unwrap_or_default();
        match credential::restore(&self.depot, file, before, held) {
            Ok(()) => LoginFailed {
                found: login_failed(
                    self.agent,
                    &self.recipe,
                    &format!("{why}; the earlier login was put back"),
                    own_loopback,
                ),
                refused: None,
                stored: Some(taken.clone()),
                restored: Some(Taken::Stored {
                    old: Some(new.clone()),
                    new: before.sha256().unwrap_or_default(),
                    account: None,
                    warning: None,
                }),
            },
            Err(what) => LoginFailed {
                found: login_failed(
                    self.agent,
                    &self.recipe,
                    &format!(
                        "{why}; putting the earlier login back failed too ({}), so the new \
                         credential file stays without its account fields",
                        what.why
                    ),
                    own_loopback,
                ),
                refused: None,
                stored: Some(taken.clone()),
                restored: None,
            },
        }
    }

    /// Lays the run's configuration aside for confirmation and lists what
    /// changed against `config/` of the depot. The credential file is not
    /// part of it; a renewal of it goes through the guard.
    ///
    /// # Errors
    ///
    /// `AGENT_019` for a run that failed, a copy with something else than
    /// regular files and directories, above its caps, or one that cannot be
    /// laid aside.
    pub fn finish_config(self, succeeded: bool) -> Result<ConfigProposal, Diagnostic> {
        let agent = self.agent.id;
        if !succeeded {
            return Err(config_failed(
                agent,
                "the configuration run ended with an error; nothing of it is kept",
            ));
        }
        let credential = match (self.recipe.credential_file, self.recipe.credential_format) {
            (Some(file), Some(format)) => {
                let request = TakeBack {
                    depot: &self.depot,
                    file,
                    format: &format,
                    session: self.session,
                    base: self.copy.base(file),
                    origin: Origin::Session,
                    keys: self.keys.as_ref(),
                };
                match credential::take_back(self.copy.path(), &request) {
                    Ok(Taken::Nothing) => None,
                    other => Some(other),
                }
            }
            _ => None,
        };
        let staged = self.stage_config()?;
        let changes = diff(
            &self.depot.config_dir(),
            &staged,
            self.recipe.command_keys,
            &never_taken(&self.recipe),
        );
        if changes.is_empty() {
            let _ = std::fs::remove_dir_all(&staged);
            let _ = std::fs::remove_dir_all(pending_dir(&self.paths, agent));
        } else {
            publish_config(&self.paths, agent, &staged)?;
        }
        Ok(ConfigProposal {
            changes,
            credential,
        })
    }

    /// Copies the run's copy into the staging place, never into the pending
    /// proposal itself; [`publish_config`] makes it the proposal afterwards.
    /// Returns the staging directory.
    pub(crate) fn stage_config(&self) -> Result<PathBuf, Diagnostic> {
        let agent = self.agent.id;
        let staged = staging_dir(&self.paths, agent);
        let _ = std::fs::remove_dir_all(&staged);
        let mut budget = (SCRATCH_CAP_BYTES, CONFIG_ENTRIES_CAP);
        let skip = never_taken(&self.recipe);
        copy_config(agent, self.copy.path(), &staged, &skip, &mut budget).inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&staged);
        })?;
        Ok(staged)
    }
}

/// Makes the complete copy in `staged` the pending proposal of `agent`: the
/// tree is synced, an older proposal goes, and one `rename` puts the new
/// one in place, so `pending` never sees a partial proposal (HUM-521).
fn publish_config(paths: &Paths, agent: &str, staged: &Path) -> Result<(), Diagnostic> {
    let pending = pending_dir(paths, agent);
    let failed = |what: &str, err: std::io::Error| {
        let _ = std::fs::remove_dir_all(staged);
        config_failed(agent, &format!("the proposal {what} ({err})"))
    };
    super::adopt::sync_dir(staged).map_err(|err| failed("cannot be synced", err))?;
    let _ = std::fs::remove_dir_all(&pending);
    std::fs::rename(staged, &pending).map_err(|err| failed("cannot be put in place", err))?;
    if let Some(parent) = pending.parent() {
        super::adopt::sync_dir(parent).map_err(|err| failed("cannot be synced", err))?;
    }
    Ok(())
}

impl Drop for AgentRun {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work);
    }
}

/// `AGENT_014` for a failed login. Where the backend shares the host's
/// loopback and the adapter's callback cannot be delivered, the device flow
/// is the only way, and the sentence names where the vendor turns it on.
#[must_use]
pub fn login_failed(
    agent: &KnownAgent,
    recipe: &DepotRecipe,
    why: &str,
    own_loopback: bool,
) -> Diagnostic {
    let device_only = !own_loopback
        && recipe
            .login_run
            .is_some_and(|login| login.callback.is_some());
    let setting = recipe
        .login_run
        .and_then(|login| login.device_flow_setting)
        .filter(|_| device_only);
    let device = setting.map_or_else(String::new, |setting| {
        format!(
            "; on this backend the sandbox shares the host's loopback, so only the device flow \
             works, and it may be off at the vendor: turn on \"{setting}\""
        )
    });
    let text = format!(
        "the login of {} was not stored: {why}{device}",
        agent.display_name
    );
    Diagnostic::builder(AGENT_014, Severity::Error)
        .why(text)
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents login {}",
            agent.id
        )))
        .build()
}

/// `agents/.maintenance/<id>.config-staging/`, where a configuration run's
/// copy is gathered (HUM-521).
#[must_use]
pub fn staging_dir(paths: &Paths, agent: &str) -> PathBuf {
    let data = std::fs::canonicalize(paths.data_dir()).unwrap_or_else(|_| paths.data_dir());
    data.join("agents")
        .join(".maintenance")
        .join(format!("{agent}.{STAGING_SUFFIX}"))
}

/// `agents/.maintenance/<id>.config-pending/`.
#[must_use]
pub fn pending_dir(paths: &Paths, agent: &str) -> PathBuf {
    let data = std::fs::canonicalize(paths.data_dir()).unwrap_or_else(|_| paths.data_dir());
    data.join("agents")
        .join(".maintenance")
        .join(format!("{agent}.{PENDING_SUFFIX}"))
}

/// The changes a pending configuration holds against `config/`; `None`
/// without one, and for one that no longer differs from `config/`: There is
/// nothing to decide about it.
#[must_use]
pub fn pending(paths: &Paths, agent: &KnownAgent) -> Option<ConfigChanges> {
    let dir = pending_dir(paths, agent.id);
    if !std::fs::symlink_metadata(&dir).ok()?.is_dir() {
        return None;
    }
    let changes = pending_changes(&Depot::of(paths, agent.id), &dir, agent.recipe.as_ref());
    (!changes.is_empty()).then_some(changes)
}

/// What the pending configuration in `dir` changes in `depot`.
fn pending_changes(depot: &Depot, dir: &Path, recipe: Option<&DepotRecipe>) -> ConfigChanges {
    let keys = recipe.map_or(&[][..], |recipe| recipe.command_keys);
    let left = recipe.map(never_taken).unwrap_or_default();
    diff(&depot.config_dir(), dir, keys, &left)
}

/// What a configuration run never takes over: the credential file and what
/// the recipe leaves out.
fn never_taken(recipe: &DepotRecipe) -> Vec<&'static Path> {
    (recipe.credential_file.into_iter())
        .chain(recipe.config_run.leave_out.iter().copied())
        .map(Path::new)
        .collect()
}

/// Takes a pending configuration over, after the person confirmed it:
/// `config/` is replaced with one `rename`, under the agent's maintenance
/// lock. `shown` is the [`ConfigChanges::id`] of the list the person saw. A
/// pending configuration that no longer differs from `config/` is cleared
/// away; there is nothing to agree to.
///
/// # Errors
///
/// `AGENT_019` without a pending configuration, for changes other than the
/// ones shown, for changes whose list leaves out keys that run commands, with
/// their file or in a listed one, while a run holds the lock, or when the swap fails; `config/` is
/// then as it was.
pub fn accept_config(paths: &Paths, agent: &str, shown: &str) -> Result<ConfigChanges, Diagnostic> {
    let depot = Depot::of(paths, agent);
    let _lock = maintenance::maintenance_lock(&depot)?;
    let _hold = depot.reserve_for_session()?;
    let pending = pending_dir(paths, agent);
    if !std::fs::symlink_metadata(&pending).is_ok_and(|meta| meta.is_dir()) {
        return Err(config_failed(
            agent,
            "no configuration run is waiting for a confirmation",
        ));
    }
    depot.check()?;
    let recipe = super::recipe::known(agent).and_then(|known| known.recipe);
    let changes = pending_changes(&depot, &pending, recipe.as_ref());
    if changes.is_empty() {
        let _ = std::fs::remove_dir_all(&pending);
        return Ok(changes);
    }
    if shown != changes.id {
        return Err(not_shown(agent, shown));
    }
    if changes.hides_commands() {
        return Err(too_many(agent, &changes, &pending));
    }
    let config = depot.config_dir();
    let old = depot.root().join(".config-old");
    let _ = std::fs::remove_dir_all(&old);
    let had = std::fs::symlink_metadata(&config).is_ok();
    if had {
        std::fs::rename(&config, &old)
            .map_err(|err| config_failed(agent, &format!("config/ cannot be moved ({err})")))?;
    }
    if let Err(err) = std::fs::rename(&pending, &config) {
        if had {
            let _ = std::fs::rename(&old, &config);
        }
        return Err(config_failed(
            agent,
            &format!("the new configuration cannot be put in place ({err})"),
        ));
    }
    let _ = std::fs::remove_dir_all(&old);
    for dir in [config.as_path(), depot.root()] {
        super::adopt::sync_dir(dir).map_err(|err| {
            config_failed(
                agent,
                &format!("{} cannot be synced ({err})", dir.display()),
            )
        })?;
    }
    Ok(changes)
}

/// Discards a pending configuration; `config/` stays.
pub fn discard_config(paths: &Paths, agent: &str) {
    let _ = std::fs::remove_dir_all(pending_dir(paths, agent));
}

/// The files of `config/` as they are now, for `agents config <id> --show`:
/// every file as "added" against nothing, with the keys that run commands.
#[must_use]
pub fn show_config(paths: &Paths, agent: &KnownAgent) -> ConfigChanges {
    let keys = agent.recipe.map_or(&[][..], |recipe| recipe.command_keys);
    let empty = paths
        .data_dir()
        .join("agents")
        .join(".maintenance")
        .join(".none");
    diff(&empty, &Depot::of(paths, agent.id).config_dir(), keys, &[])
}

/// Whether the recipe's entry `left` means `path`: the path itself, or for
/// one that starts with `*` every name at the top that ends like it.
fn left_out(left: &Path, path: &Path) -> bool {
    if left == path {
        return true;
    }
    let ending = left.to_str().and_then(|left| left.strip_prefix('*'));
    match (ending, path.to_str()) {
        (Some(ending), Some(name)) => !name.contains('/') && name.ends_with(ending),
        _ => false,
    }
}

/// Copies the run's copy into `to`: only regular files and directories, the
/// paths in `skip` (the credential file and what the recipe leaves out)
/// passed over, within the caps. The walk goes by
/// descriptors and never follows a link (`O_NOFOLLOW` on every directory and
/// file it opens), so a process of the run that outlives it cannot swap an
/// entry for a link to a file of the host between a look and the read.
fn copy_config(
    agent: &str,
    from: &Path,
    to: &Path,
    skip: &[&Path],
    budget: &mut (u64, usize),
) -> Result<(), Diagnostic> {
    let root = super::adopt::open_dir(from).map_err(|err| {
        config_failed(
            agent,
            &format!("{} cannot be opened ({err})", from.display()),
        )
    })?;
    copy_config_at(agent, root.as_fd(), to, Path::new(""), skip, budget)
}

fn copy_config_at(
    agent: &str,
    dir: std::os::fd::BorrowedFd<'_>,
    to: &Path,
    rel: &Path,
    skip: &[&Path],
    budget: &mut (u64, usize),
) -> Result<(), Diagnostic> {
    use rustix::fs::{AtFlags, FileType, Mode, OFlags};
    use std::io::Read as _;

    let refuse =
        |child: &Path, what: &str| config_failed(agent, &format!("{} {what}", child.display()));
    super::adopt::make_dir(to).map_err(|err| refuse(rel, &format!("cannot be created ({err})")))?;
    let (names, _) = crate::worktree::dir_names(dir, CONFIG_ENTRIES_CAP + 1)
        .map_err(|err| refuse(rel, &format!("cannot be listed ({err})")))?;
    for name in names {
        // The credential file, at the top of the copy or one directory
        // deeper (OpenCode's `opencode/auth.json`, #110), never goes this way.
        let path = rel.join(&name);
        if skip.iter().any(|left| left_out(left, &path)) {
            continue;
        }
        budget.1 = budget.1.checked_sub(1).ok_or_else(|| {
            config_failed(
                agent,
                &format!("the copy holds more than {CONFIG_ENTRIES_CAP} entries"),
            )
        })?;
        let child = rel.join(&name);
        let target = to.join(&name);
        let stat = rustix::fs::statat(dir, name.as_os_str(), AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|err| refuse(&child, &format!("cannot be read ({err})")))?;
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => {
                let sub = super::adopt::open_dir_at(dir, &name)
                    .map_err(|err| refuse(&child, &format!("cannot be opened ({err})")))?;
                copy_config_at(agent, sub.as_fd(), &target, &child, skip, budget)?;
            }
            FileType::RegularFile => {
                let fd = rustix::fs::openat(
                    dir,
                    name.as_os_str(),
                    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|err| refuse(&child, &format!("cannot be opened ({err})")))?;
                let opened = rustix::fs::fstat(&fd)
                    .map_err(|err| refuse(&child, &format!("cannot be read ({err})")))?;
                if FileType::from_raw_mode(opened.st_mode) != FileType::RegularFile {
                    return Err(refuse(&child, "changed while it was read"));
                }
                let size = u64::try_from(opened.st_size).unwrap_or(u64::MAX);
                budget.0 = budget.0.checked_sub(size).ok_or_else(|| {
                    config_failed(
                        agent,
                        &format!(
                            "the copy is larger than {} MiB",
                            SCRATCH_CAP_BYTES / (1024 * 1024)
                        ),
                    )
                })?;
                let mut bytes = Vec::new();
                std::fs::File::from(fd)
                    .take(size)
                    .read_to_end(&mut bytes)
                    .map_err(|err| refuse(&child, &format!("cannot be read ({err})")))?;
                write_private(&target, &bytes)
                    .map_err(|err| refuse(&child, &format!("cannot be written ({err})")))?;
            }
            _ => {
                return Err(refuse(
                    &child,
                    "is neither a regular file nor a directory; a configuration holds only those",
                ));
            }
        }
    }
    Ok(())
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// `AGENT_019` for a consent that does not name the pending changes: another
/// run replaced the ones the person saw, or the client did not say which ones
/// it showed.
fn not_shown(agent: &str, shown: &str) -> Diagnostic {
    let what = if shown.is_empty() {
        "the request does not say which changes a person saw; the program that sent it may be \
         older than the background service"
    } else {
        "the waiting changes are not the ones that were shown; look at the new list and decide \
         again"
    };
    Diagnostic::builder(AGENT_019, Severity::Error)
        .why(format!(
            "the changed configuration of {agent} was not taken over: {what}; config/ of the \
             isolated installation is as it was"
        ))
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents config {agent} --accept"
        )))
        .build()
}

/// `AGENT_019` for changes whose list has no room for every key that runs
/// commands: Nobody was shown the others, whoever says yes.
fn too_many(agent: &str, changes: &ConfigChanges, pending: &Path) -> Diagnostic {
    let keys_that_run = |keys: usize| {
        if keys == 1 {
            "1 key that runs commands".to_owned()
        } else {
            format!("{keys} keys that run commands")
        }
    };
    let verb = |count: usize| if count == 1 { "is" } else { "are" };
    let mut missing = Vec::new();
    let omitted = changes.omitted;
    if omitted.command_files > 0 {
        let files = omitted.command_files;
        missing.push(format!(
            "{files} changed file{} with {} {} not in it",
            if files == 1 { "" } else { "s" },
            keys_that_run(omitted.command_keys),
            verb(files),
        ));
    }
    let keys = changes.commands_left_out();
    if keys > 0 {
        missing.push(format!(
            "{} of the files in it {} not shown",
            keys_that_run(keys),
            verb(keys),
        ));
    }
    Diagnostic::builder(AGENT_019, Severity::Error)
        .why(format!(
            "the changed configuration of {agent} was not taken over: the list of the changes is \
             too long, and {}. The files wait in {}; discard them and change less in one configuration run. \
             config/ of the isolated installation is as it was",
            missing.join("; "),
            pending.display()
        ))
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents config {agent} --discard"
        )))
        .build()
}

fn config_failed(agent: &str, what: &str) -> Diagnostic {
    Diagnostic::builder(AGENT_019, Severity::Error)
        .why(format!(
            "the configuration run of {agent} was not taken over: {what}; config/ of the isolated installation \
             is as it was"
        ))
        .fix(FixAction::CopyCommand(format!(
            "humanitl agents config {agent}"
        )))
        .build()
}

#[cfg(test)]
mod tests;
