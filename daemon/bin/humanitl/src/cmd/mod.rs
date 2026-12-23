//! Die Unterkommandos und was sie sich teilen.
//!
//! Ein Unterkommando bekommt einen [`Context`] und gibt entweder einen
//! Exit-Code oder einen [`Failure`] zurück. Ein `Failure` ist ein
//! [`Diagnostic`] plus die Zahl, mit der der Prozess endet
//! (`backlog/CONVENTIONS.md` 3.8); die Zuordnung steht an genau einer Stelle,
//! [`exit_code`], damit derselbe Befund überall dieselbe Zahl ergibt.
//!
//! Fachlogik steht hier nicht (ADR-018): `daemon status`, `flows list`,
//! `flows show`, `sessions summary` und die sieben `rules`-Kommandos sind
//! gRPC-Aufrufe, `config get` und `config schema` lesen die Konfiguration, und
//! die drei `sandbox`-Kommandos rufen `humanitl-sandbox` auf, bis die
//! `Sandbox`-RPC sie ablöst (siehe [`sandbox`]). `config set`, `config edit`
//! und `audit verify --file` sind die zweite Ausnahme: Sie arbeiten auf einer
//! Datei des Menschen, und der Weg dorthin führt nicht durch einen Dienst, der
//! gerade nicht laufen muss (HUM-070).

pub mod agents;
pub mod app;
pub mod attach;
pub mod audit;
pub mod backends;
pub mod changes;
pub mod cloud;
pub mod config;
pub mod daemon;
pub mod doctor;
pub mod egress;
pub mod exec;
pub mod flows;
pub mod go;
pub mod hold;
pub mod intercept;
pub mod llm;
pub mod moderate;
pub mod plan;
pub mod projects;
pub mod rules;
pub mod run;
pub mod sandbox;
pub mod sessions;
pub mod settings;
pub mod setup;
pub mod unit;
pub mod update;

use std::path::{Path, PathBuf};

use humanitl_config::{Env, Paths, ProfileSelection, Resolved, Sources};
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_ipc::client::Client;
use humanitl_ipc::{client, diagnostic_from_status};
use tonic::{Code, Status};

use crate::render::Renderer;

/// Alles ging gut.
pub const EXIT_OK: u8 = 0;

/// Ein Fehler des Aufrufers, mit einem Befund, der sagt welcher.
pub const EXIT_USER: u8 = 1;

/// Der Daemon ist nicht erreichbar.
pub const EXIT_DAEMON: u8 = 2;

/// Eine der drei Isolations-Garantien gilt nicht.
pub const EXIT_CHECK: u8 = 3;

/// Eine Sicherheitsverletzung, zum Beispiel ein Authority-Mismatch.
pub const EXIT_SECURITY: u8 = 4;

/// `rules test`: Die Anfrage würde blockiert (CONVENTIONS 3.8).
///
/// Ein Verdikt ist kein Befund. Diese Zahl kommt deshalb nie aus
/// [`exit_code`], sondern als `Ok(EXIT_BLOCK)` aus dem Kommando selbst; sonst
/// wäre ein blockiertes Ziel ein Fehler des Aufrufers.
pub const EXIT_BLOCK: u8 = 10;

/// `rules test`: Die Anfrage würde gehalten und einem Menschen vorgelegt.
///
/// Wie [`EXIT_BLOCK`] ein Ergebnis und kein Fehlschlag. `redact` endet
/// ebenfalls hier: Der Proxy hält eine solche Anfrage an
/// (`daemon/crates/proxy/src/pipeline.rs`).
pub const EXIT_ASK: u8 = 11;

/// Ein Fehlschlag: der Befund und die Zahl, mit der der Prozess endet.
#[derive(Debug, Clone)]
pub struct Failure {
    /// Was schiefging, mit Grund und wenn möglich Behebung.
    pub diagnostic: Diagnostic,
    /// Der Exit-Code nach `backlog/CONVENTIONS.md` 3.8.
    pub exit: u8,
}

impl Failure {
    /// Ein Fehlschlag mit dem Exit-Code, den sein Code vorgibt.
    #[must_use]
    pub fn new(diagnostic: Diagnostic) -> Self {
        let exit = exit_code(&diagnostic);
        Self { diagnostic, exit }
    }

    /// Ein Fehlschlag mit einem ausdrücklichen Exit-Code.
    ///
    /// Nur, wo die Zahl nicht aus dem Code folgt: `sandbox check` endet mit
    /// [`EXIT_CHECK`], auch wenn der Befund von der Sandbox selbst kommt.
    #[must_use]
    pub const fn with_exit(diagnostic: Diagnostic, exit: u8) -> Self {
        Self { diagnostic, exit }
    }
}

impl From<Diagnostic> for Failure {
    fn from(diagnostic: Diagnostic) -> Self {
        Self::new(diagnostic)
    }
}

/// Der Exit-Code zu einem Befund (`backlog/CONVENTIONS.md` 3.8).
///
/// Nicht erreichbar heißt 2, auch wenn das Token fehlt oder die Proto-Version
/// nicht passt: In allen drei Fällen ist kein brauchbarer Daemon da, und ein
/// Skript, das darauf wartet, will genau das wissen. Eine Garantie, die nicht
/// gilt, heißt 3, ein Authority-Mismatch 4; alles andere ist ein Fehler des
/// Aufrufers und heißt 1.
#[must_use]
pub fn exit_code(diagnostic: &Diagnostic) -> u8 {
    match diagnostic.code.as_str() {
        "DAEMON_001" | "DAEMON_002" | "IPC_001" => EXIT_DAEMON,
        // `SANDBOX_055` ist ein fehlender Bericht wie `SANDBOX_013`, mit dem
        // stummen vsock-Gerät der Kernel-Stufe als benannter Ursache (HUM-486).
        "SANDBOX_004" | "SANDBOX_013" | "SANDBOX_014" | "SANDBOX_015" | "SANDBOX_016"
        | "SANDBOX_055" => EXIT_CHECK,
        "PROXY_002" => EXIT_SECURITY,
        _ => EXIT_USER,
    }
}

/// Gibt einem Aufruf mit leerer Umgebung die genannten Variablen von `env`.
fn hand_on(command: &mut std::process::Command, env: &Env, keys: &[&str]) {
    for key in keys {
        if let Some(value) = env.non_empty(key) {
            command.env(key, value);
        }
    }
}

/// An executable script for a search in a test. It fails when it runs.
#[cfg(test)]
#[allow(clippy::expect_used)]
fn test_program(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;

    std::fs::write(path, "#!/bin/sh\nexit 1\n").expect("the script");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("0755");
}

/// Was jedes Unterkommando kennt.
#[derive(Debug)]
pub struct Context {
    /// Die Umgebung, genau einmal gelesen.
    pub env: Env,
    /// Die Pfade nach XDG.
    pub paths: Paths,
    /// Das Arbeitsverzeichnis.
    pub cwd: PathBuf,
    /// Die Konfigurations-Flags der Kommandozeile als `(Pfad, Text)`.
    pub cli_config: Vec<(String, String)>,
    /// Eine ausdrücklich genannte `config.toml` (`--config`).
    pub config_file: Option<PathBuf>,
    /// Der Name aus `--profile`, falls einer dasteht.
    pub profile: Option<String>,
    /// Was `--profile` in diesem Aufruf benennt.
    pub profile_means: ProfileMeaning,
    /// Wie ausgegeben wird.
    pub render: Renderer,
    /// Die Sperre der Quelle der Agenten durch eine Firmenvorgabe (HUM-518);
    /// [`humanitl_config::agents::SourceLock::of_policy`], Tests setzen eine.
    pub source_lock: humanitl_config::agents::SourceLock,
}

/// Was `--profile` benennt.
///
/// `backlog/CONVENTIONS.md` 3.8 führt `--profile NAME` für `humanitl run`
/// (Sitzungsprofil aus HUM-066) und für `humanitl sandbox run|argv`
/// (bwrap-Profil unter `profiles/sandbox/`). Welches gemeint ist, entscheidet
/// das Unterkommando und sonst nichts — insbesondere nicht, welche Dateien
/// gerade auf der Platte liegen: Eine Bedeutung, die davon abhinge, kippte
/// lautlos, sobald jemand ein gleichnamiges Profil anlegt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileMeaning {
    /// Das Profil der Sitzung (HUM-066). Der Regelfall.
    Session,
    /// Das bwrap-Profil unter `profiles/sandbox/`. Nur unter `humanitl sandbox`.
    Sandbox,
}

impl Context {
    /// Baut den Kontext aus der Umgebung des Prozesses.
    #[must_use]
    pub fn new(
        cli_config: Vec<(String, String)>,
        config_file: Option<PathBuf>,
        profile: Option<String>,
        profile_means: ProfileMeaning,
        render: Renderer,
    ) -> Self {
        let env = Env::from_process();
        let paths = Paths::new(env.clone());
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let source_lock = humanitl_config::agents::SourceLock::of_policy(&paths);
        Self {
            env,
            paths,
            cwd,
            cli_config,
            config_file,
            profile,
            profile_means,
            render,
            source_lock,
        }
    }

    /// Der Name aus `--profile`, falls einer dasteht.
    #[must_use]
    pub fn profile_flag(&self) -> Option<&str> {
        self.profile.as_deref()
    }

    /// Die Profilauswahl der Kommandozeile.
    ///
    /// Leer unter `humanitl sandbox`: Dort benennt `--profile` das bwrap-Profil.
    #[must_use]
    pub fn selection(&self) -> ProfileSelection {
        ProfileSelection {
            name: match self.profile_means {
                ProfileMeaning::Session => self.profile.clone(),
                ProfileMeaning::Sandbox => None,
            },
        }
    }

    /// Die Konfigurations-Flags, unter `humanitl sandbox` um `sandbox.profile`
    /// ergänzt.
    #[must_use]
    pub fn cli_pairs(&self) -> Vec<(String, String)> {
        let mut pairs = self.cli_config.clone();
        if let (ProfileMeaning::Sandbox, Some(name)) = (self.profile_means, self.profile_flag())
            && !pairs.iter().any(|(key, _)| key == "sandbox.profile")
        {
            pairs.push(("sandbox.profile".to_owned(), name.to_owned()));
        }
        pairs
    }

    /// Das Projektverzeichnis dieses Aufrufs und woher es kommt (HUM-293).
    ///
    /// `sandbox.work_dir` aus der Auflösung — `--work`, eine Variable
    /// `HUMANITL_*`, ein Profil oder die `config.toml`, in die die Oberfläche
    /// den gewählten Ordner schreibt —, und nur wenn dort nichts steht, das
    /// aktuelle Verzeichnis. Die Quelle reist mit, damit ein `SANDBOX_006`
    /// sagt, wo der Pfad herkam, und nicht `sandbox.work_dir` nennt, wenn er
    /// aus dem aktuellen Verzeichnis kam.
    #[must_use]
    pub fn work_dir(&self, resolved: &Resolved) -> (PathBuf, humanitl_sandbox::WorkDirSource) {
        let Some(dir) = resolved.config.sandbox.work_dir.clone() else {
            return (
                self.cwd.clone(),
                humanitl_sandbox::WorkDirSource::CurrentDir,
            );
        };
        // Absolut, damit der Daemon die Datei nicht gegen sein eigenes
        // Arbeitsverzeichnis deutet (HUM-296): `--config other.toml` heißt
        // die Datei im aktuellen Verzeichnis dieses Aufrufs.
        let file = self
            .config_file
            .as_ref()
            .map_or_else(|| self.paths.config_path(), |file| self.cwd.join(file));
        let source = humanitl_sandbox::WorkDirSource::from_origin(
            resolved.origin(humanitl_sandbox::WORK_DIR_KEY),
            &file,
        );
        (dir, source)
    }

    /// Lädt die Konfiguration und meldet, was das Laden überlebt hat.
    ///
    /// Streng: Ein `--profile`, das ein Sitzungsprofil benennt, muss eines
    /// benennen, das es gibt. Ein Tippfehler ist `CONFIG_001` und kein stiller
    /// Start mit dem Vorgabeprofil; ein Profil, das da ist, sich aber nicht
    /// lesen lässt, ebenso.
    ///
    /// # Errors
    ///
    /// `CONFIG_001`, `CONFIG_002` oder `CONFIG_003`, wenn eine Datei, ein
    /// Profil oder ein Flag nicht stimmt.
    pub fn config(&self) -> Result<Resolved, Failure> {
        let sources = self.sources(&self.cli_pairs()).map_err(Failure::new)?;
        let mut resolved = humanitl_config::load(&sources).map_err(Failure::new)?;
        // `depot` für einen Agenten ohne Rezept: ein Hinweis beim Laden
        // (HUM-518).
        resolved
            .diagnostics
            .extend(humanitl_sandbox::agent::depot::load_notices(
                &resolved.config,
            ));
        Ok(self.report(resolved))
    }

    /// Die Quellen, aus denen die Konfiguration dieses Aufrufs entsteht: die
    /// Ebenen auf der Platte, die Umgebung und die übergebenen Flags.
    ///
    /// `config set` ruft das ohne Flags: Es prüft einen Wert gegen das, was
    /// der nächste Start lädt, und ein Flag gilt nur für einen Aufruf.
    ///
    /// # Errors
    ///
    /// Der Befund von [`humanitl_config::sources_for`], wenn schon die Ebenen
    /// sich nicht zusammenstellen lassen.
    pub fn sources(&self, cli: &[(String, String)]) -> Result<Sources, Diagnostic> {
        match self.config_file.as_ref() {
            Some(file) => self.sources_with_global(cli, Some(file.clone())),
            None => {
                humanitl_config::sources_for(&self.selection(), Some(&self.cwd), &self.env, cli)
            }
        }
    }

    /// Wie [`Context::sources`], aber mit dieser Datei als globaler
    /// `config.toml`, und zwar schon in der Vorabrunde, die das Projekt
    /// bestimmt ([`humanitl_config::sources_with_global`]).
    ///
    /// # Errors
    ///
    /// Wie [`Context::sources`].
    pub fn sources_with_global(
        &self,
        cli: &[(String, String)],
        global: Option<PathBuf>,
    ) -> Result<Sources, Diagnostic> {
        humanitl_config::sources_with_global(
            &self.selection(),
            Some(&self.cwd),
            &self.env,
            cli,
            global,
        )
    }

    /// Schreibt die Befunde einer Auflösung und gibt sie weiter.
    fn report(&self, resolved: Resolved) -> Resolved {
        for diagnostic in &resolved.diagnostics {
            self.render
                .note(&crate::render::diagnostic_block(diagnostic));
        }
        if let Some(diagnostic) = self.paths.runtime_dir().diagnostic {
            self.render
                .detail(&crate::render::diagnostic_block(&diagnostic));
        }
        resolved
    }

    /// Verbindet sich mit dem Daemon.
    ///
    /// # Errors
    ///
    /// `DAEMON_001`, wenn Token oder Socket fehlen, mit Exit-Code
    /// [`EXIT_DAEMON`].
    pub async fn connect(&self) -> Result<Client, Failure> {
        client::connect(&self.paths).await.map_err(Failure::new)
    }

    /// Verbindet sich nur mit einem Daemon, der schon läuft, und weckt keinen
    /// hinter `humanitld.socket` (HUM-164, `client::connect_running`).
    ///
    /// # Errors
    ///
    /// `DAEMON_001`, wenn kein Daemon läuft, mit Exit-Code [`EXIT_DAEMON`].
    pub async fn connect_running(&self) -> Result<Client, Failure> {
        client::connect_running(&self.paths)
            .await
            .map_err(Failure::new)
    }
}

/// Ein `Status` vom Daemon als Befund.
///
/// Trägt der `Status` einen Befund in seinen Details, gilt der: er kommt aus
/// dem Register und weiß mehr als der gRPC-Code. Sonst wird der Code
/// übersetzt; `what` benennt den Aufruf, damit im `why` steht, was
/// fehlgeschlagen ist.
///
/// Nur `Unavailable` heißt „Daemon nicht erreichbar" (`DAEMON_001`, Exit 2),
/// und `Unauthenticated` heißt „kein brauchbarer Daemon" (`IPC_001`, ebenfalls
/// Exit 2). Jede andere Antwort kommt von einem laufenden Daemon und ist ein
/// Fehler des Aufrufs: `CLI_001` mit Exit 1 (`backlog/CONVENTIONS.md` 3.8).
#[must_use]
pub fn status_diagnostic(status: &Status, what: &str) -> Diagnostic {
    if let Some(diagnostic) = diagnostic_from_status(status)
        && let Some(rebuilt) = from_proto(&diagnostic)
    {
        return rebuilt;
    }
    match status.code() {
        Code::Unauthenticated => Diagnostic::builder(codes::IPC_001, Severity::Blocking)
            .why(format!(
                "{what} was refused: {}; the session token does not match the running background service",
                status.message()
            ))
            .fix(FixAction::CopyCommand("humanitld".to_owned()))
            .build(),
        Code::Unavailable => Diagnostic::builder(codes::DAEMON_001, Severity::Blocking)
            .why(format!("{what} failed: {}", status.message()))
            .fix(humanitl_ipc::auth::no_daemon_fix_here())
            .build(),
        // Der Daemon hat geantwortet, also ist er erreichbar. Ein
        // `InvalidArgument` oder `FailedPrecondition` ist ein Fehler des
        // Aufrufs, kein fehlender Dienst: `DAEMON_001` und damit
        // [`EXIT_DAEMON`] wäre hier eine falsche Auskunft an jedes Skript, das
        // auf den Daemon wartet. `DAEMON_001` bleibt `Unavailable` und dem
        // Verbindungsaufbau vorbehalten.
        other => Diagnostic::builder(codes::CLI_001, Severity::Error)
            .why(format!(
                "{what} failed with {}: {}",
                other.description(),
                status.message()
            ))
            .build(),
    }
}

/// Baut aus dem Befund der Wire-Form wieder einen [`Diagnostic`].
///
/// Nur der Code, die Stufe, der Grund und die Adresse reisen zurück; die
/// Überschrift kommt aus dem Register des Clients, damit sie in der Sprache
/// dieser Installation steht. Ein Code, den das Register nicht kennt, ergibt
/// `None`: dann ist der Daemon neuer als der Client, und der `Status` selbst
/// sagt mehr als ein erfundener Befund.
#[must_use]
pub fn from_proto(diagnostic: &humanitl_ipc::v1::Diagnostic) -> Option<Diagnostic> {
    let info = humanitl_core::diagnostics::lookup_str(&diagnostic.code)?;
    let severity = match diagnostic.severity {
        1 => Severity::Info,
        2 => Severity::Warning,
        4 => Severity::Blocking,
        _ => Severity::Error,
    };
    let mut builder = Diagnostic::builder(info.code, severity).why(diagnostic.why.clone());
    if !diagnostic.docs_url.is_empty() {
        builder = builder.docs(diagnostic.docs_url.clone());
    }
    if let Some(fix) = diagnostic.fix.as_ref().and_then(fix_from_proto) {
        builder = builder.fix(fix);
    }
    Some(builder.build())
}

/// Der Behebungsvorschlag aus der Wire-Form, soweit er ohne Regel auskommt.
///
/// `add_rule` bleibt aus: der Vorschlag trägt eine ganze Regel, und die gehört
/// in eine Zeile, die man abtippen kann. Sie hier halb zu übersetzen wäre
/// schlechter, als sie wegzulassen; wer die Regel sehen will, liest sie mit
/// `--json` aus dem Befund.
fn fix_from_proto(fix: &humanitl_ipc::v1::FixAction) -> Option<FixAction> {
    use humanitl_ipc::v1::fix_action::Action;

    match fix.action.as_ref()? {
        Action::SetEnv(set) => Some(FixAction::SetEnv {
            key: set.key.clone(),
            value: set.value.clone(),
        }),
        Action::InstallService(()) => Some(FixAction::InstallService),
        // Ein Daemon vor 1.50 schickte für ein Feld, das der Mensch füllt,
        // ein `ChangeSetting` mit leerem Wert (HUM-507); es liest sich wie
        // das `EditSetting` von heute.
        Action::ChangeSetting(change) if change.value.is_empty() => Some(FixAction::EditSetting {
            key: change.key.clone(),
        }),
        Action::ChangeSetting(change) => Some(FixAction::ChangeSetting {
            key: change.key.clone(),
            value: change.value.clone(),
        }),
        Action::EditSetting(edit) => Some(FixAction::EditSetting {
            key: edit.key.clone(),
        }),
        Action::CopyCommand(command) => Some(FixAction::CopyCommand(command.clone())),
        Action::OpenUrl(url) => Some(FixAction::OpenUrl(url.clone())),
        Action::RemountReadOnly(path) => Some(FixAction::RemountReadOnly(PathBuf::from(path))),
        Action::AddRule(_) => None,
    }
}

/// Prüft, ob ein Pfad auf eine ausführbare Datei zeigt.
#[must_use]
pub fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;

    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_core::diagnostics::codes::{
        CONFIG_002, DAEMON_001, IPC_001, PROXY_002, SANDBOX_011, SANDBOX_014, SANDBOX_055,
    };
    use humanitl_core::{Diagnostic, FixAction, Severity};
    use humanitl_ipc::diagnostic_to_proto;
    use tonic::{Code, Status};

    use super::{
        EXIT_CHECK, EXIT_DAEMON, EXIT_SECURITY, EXIT_USER, exit_code, fix_from_proto, from_proto,
        status_diagnostic,
    };

    /// Ein Daemon vor 1.50 schickte für ein Feld, das der Mensch füllt, ein
    /// leeres `ChangeSetting`; die Kommandozeile liest es als `EditSetting`
    /// und druckt so den Befehl dafür, nie `config set KEY ''` (HUM-507).
    #[test]
    fn an_empty_change_of_an_older_daemon_reads_as_a_field_to_fill_in() {
        use humanitl_ipc::v1::fix_action::{Action, ChangeSetting, EditSetting};
        let wire = |action| humanitl_ipc::v1::FixAction {
            action: Some(action),
        };
        let edit = Some(FixAction::EditSetting {
            key: "sandbox.work_dir".to_owned(),
        });
        assert_eq!(
            fix_from_proto(&wire(Action::ChangeSetting(ChangeSetting {
                key: "sandbox.work_dir".to_owned(),
                value: String::new(),
            }))),
            edit
        );
        assert_eq!(
            fix_from_proto(&wire(Action::EditSetting(EditSetting {
                key: "sandbox.work_dir".to_owned(),
            }))),
            edit
        );
    }

    fn diagnostic(code: humanitl_core::DiagnosticCode) -> Diagnostic {
        Diagnostic::builder(code, Severity::Blocking)
            .why("because")
            .build()
    }

    #[test]
    fn every_exit_code_of_conventions_38_has_a_diagnostic_that_reaches_it() {
        assert_eq!(exit_code(&diagnostic(DAEMON_001)), EXIT_DAEMON);
        assert_eq!(exit_code(&diagnostic(IPC_001)), EXIT_DAEMON);
        assert_eq!(exit_code(&diagnostic(SANDBOX_014)), EXIT_CHECK);
        assert_eq!(exit_code(&diagnostic(SANDBOX_055)), EXIT_CHECK);
        assert_eq!(exit_code(&diagnostic(PROXY_002)), EXIT_SECURITY);
        assert_eq!(exit_code(&diagnostic(CONFIG_002)), EXIT_USER);
        assert_eq!(exit_code(&diagnostic(SANDBOX_011)), EXIT_USER);
    }

    #[test]
    fn a_status_without_details_is_translated_from_its_code() {
        let refused = status_diagnostic(&Status::unauthenticated("no token"), "GetInfo");
        assert_eq!(refused.code.as_str(), "IPC_001");
        assert!(refused.why.contains("GetInfo"));

        let gone = status_diagnostic(&Status::unavailable("socket closed"), "ListFlows");
        assert_eq!(gone.code.as_str(), "DAEMON_001");
        assert_eq!(exit_code(&gone), EXIT_DAEMON);

        let other = status_diagnostic(&Status::internal("boom"), "GetFlow");
        assert_eq!(other.code.as_str(), "CLI_001");
        assert_eq!(other.title, "Call refused by the background service");
    }

    /// Ein `Unavailable` heißt „kein Daemon", und der Vorschlag richtet den
    /// Dienst ein oder startet ihn, statt `humanitld` im Vordergrund eines
    /// offenen Terminals anzubieten (HUM-189). Welcher der drei es ist, hängt
    /// von den Units auf dem Rechner ab; `humanitld` ist keiner davon.
    #[test]
    fn an_unavailable_status_proposes_a_lasting_start() {
        let gone = status_diagnostic(&Status::unavailable("socket closed"), "ListFlows");
        let fix = gone.fix.expect("a fix");
        assert_ne!(fix, FixAction::CopyCommand("humanitld".to_owned()));
        match fix {
            FixAction::InstallService => {}
            FixAction::CopyCommand(command) => assert!(
                command.starts_with("systemctl --user start humanitld."),
                "{command}"
            ),
            other => panic!("unexpected fix {other:?}"),
        }
    }

    #[test]
    fn a_daemon_that_answers_is_never_a_daemon_that_is_missing() {
        // Der Daemon läuft und hat geantwortet; nur der Aufruf passt nicht.
        // Exit 2 hieße „Daemon nicht erreichbar" und wäre gelogen.
        for status in [
            Status::failed_precondition("no session is running"),
            Status::invalid_argument("hold.timeout_secs is not a number"),
            Status::unimplemented("Sandbox arrives in HUM-040"),
            Status::not_found("no flow with that id"),
        ] {
            let diagnostic = status_diagnostic(&status, "Sandbox");
            assert_eq!(diagnostic.code.as_str(), "CLI_001", "{status:?}");
            assert_eq!(exit_code(&diagnostic), EXIT_USER, "{status:?}");
        }

        // Und umgekehrt: nur diese beiden bleiben bei Exit 2.
        for status in [
            Status::unavailable("socket closed"),
            Status::unauthenticated("no token"),
        ] {
            assert_eq!(
                exit_code(&status_diagnostic(&status, "GetInfo")),
                EXIT_DAEMON,
                "{status:?}"
            );
        }
    }

    #[test]
    fn a_status_with_details_keeps_the_code_of_the_daemon() {
        let original = Diagnostic::builder(CONFIG_002, Severity::Warning)
            .why("hold.timeuot_secs is not a key")
            .build();
        let status = humanitl_ipc::diagnostic_to_status(&original);
        assert_eq!(status.code(), Code::InvalidArgument);

        let back = status_diagnostic(&status, "SetConfig");
        assert_eq!(back.code.as_str(), "CONFIG_002");
        assert_eq!(back.why, original.why);
        assert_eq!(back.severity, Severity::Warning);
    }

    #[test]
    fn an_unknown_code_from_the_wire_is_not_invented() {
        let mut proto = diagnostic_to_proto(&diagnostic(DAEMON_001));
        proto.code = "FUTURE_042".to_owned();
        assert!(from_proto(&proto).is_none());
    }

    /// Woher `humanitl run` und `humanitl sandbox run` ihr Projekt nehmen
    /// (HUM-293): `--work` vor der Umgebung vor der Datei, und das aktuelle
    /// Verzeichnis nur, wenn nichts davon etwas nennt. Jede Quelle nennt sich.
    #[test]
    fn the_work_dir_comes_from_the_stored_folder_before_the_current_directory() {
        use std::path::PathBuf;

        use humanitl_config::Env;
        use humanitl_sandbox::WorkDirSource;

        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let cwd = root.path().join("work");
        let thesis = home.join("Masterthesis");
        std::fs::create_dir_all(&thesis).unwrap();
        std::fs::create_dir_all(&cwd).unwrap();
        let context = |pairs: &[(&str, String)], cli: Vec<(String, String)>| {
            let mut all = vec![
                ("HOME", home.display().to_string()),
                (
                    "XDG_CONFIG_HOME",
                    home.join(".config").display().to_string(),
                ),
            ];
            all.extend(pairs.iter().cloned());
            let env = Env::from_pairs(all);
            super::Context {
                paths: humanitl_config::Paths::new(env.clone()),
                env,
                cwd: cwd.clone(),
                cli_config: cli,
                config_file: None,
                profile: None,
                profile_means: super::ProfileMeaning::Session,
                render: crate::render::Renderer::new(false, 0, true),
                source_lock: humanitl_config::agents::SourceLock::none(),
            }
        };
        let picked = |ctx: &super::Context| ctx.work_dir(&ctx.config().expect("resolves"));

        let bare = context(&[], Vec::new());
        assert_eq!(picked(&bare), (cwd.clone(), WorkDirSource::CurrentDir));

        let file = bare.paths.config_path();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            format!("[sandbox]\nwork_dir = {:?}\n", thesis.display().to_string()),
        )
        .unwrap();
        assert_eq!(
            picked(&bare),
            (thesis.clone(), WorkDirSource::ConfigFile(file.clone())),
            "the stored folder, not the current directory"
        );

        let other = home.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let env = context(
            &[("HUMANITL_SANDBOX__WORK_DIR", other.display().to_string())],
            Vec::new(),
        );
        assert_eq!(
            picked(&env),
            (
                other.clone(),
                WorkDirSource::Env("HUMANITL_SANDBOX__WORK_DIR".to_owned())
            )
        );

        let flag = context(
            &[],
            vec![("sandbox.work_dir".to_owned(), other.display().to_string())],
        );
        assert_eq!(picked(&flag), (PathBuf::from(&other), WorkDirSource::Flag));

        // `--config other.toml` nennt die Datei im aktuellen Verzeichnis des
        // Aufrufs, absolut, damit der Daemon sie nicht gegen sein eigenes
        // deutet (HUM-296).
        let resolved = bare.config().expect("resolves");
        let mut named = context(&[], Vec::new());
        named.config_file = Some(PathBuf::from("other.toml"));
        assert_eq!(
            named.work_dir(&resolved),
            (thesis, WorkDirSource::ConfigFile(cwd.join("other.toml")))
        );
    }
}
