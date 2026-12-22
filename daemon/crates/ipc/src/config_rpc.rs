//! `GetConfig` und `SetConfig`: die Konfiguration lesen und die Einstellungen
//! des Formulars schreiben (HUM-151, geweitet in HUM-069).
//!
//! `SetConfig` nimmt zwei Arten Auftrag an, und sonst keinen:
//!
//! - **Die Einstellungen des Formulars** ([`FORM_KEYS`]): die wenigen Werte,
//!   die ein Mensch im MVP in der Oberfläche ändert (zweite
//!   Umfangsentscheidung vom 2026-09-18 in `backlog/sprint-4.md`). Der Wert
//!   kommt als Text, so wie `humanitl config set KEY VALUE` ihn bekommt, und
//!   wird mit derselben Lesart gelesen und geprüft
//!   ([`humanitl_config::value`]). Alles andere bleibt in `config.toml`.
//! - **Eine CA-Variable unter `sandbox.env`**, deren Wert das Zertifikat ist,
//!   das Humanitl in der Sandbox einhängt — der Vorschlag eines `TLS_001`
//!   (HUM-151). Ein Client ändert damit keine Einhängung, keinen Befehl und
//!   kein Ziel des Verkehrs; warum das nicht in seine Hand gehört, steht an
//!   [`crate::session::check_override_key`].
//!
//! Geschrieben wird in beiden Fällen über [`humanitl_config::edit::set_value`],
//! den einen Weg in `config.toml`: nur der eine Wert ändert sich, Kommentare und
//! Reihenfolge bleiben, nie eine halbe Datei. Vor dem Ersetzen lädt die
//! Gegenprobe die Nebendatei mit allen übrigen Ebenen (`probe`).
//!
//! The running daemon uses a written value without a restart (HUM-277):
//! every sandbox start resolves its configuration afresh (passthrough rule,
//! key mask, hold mode), `Sandbox(Plan)` refreshes while no session holds the
//! sandbox, and `Doctor` reads the file again. A running session keeps the
//! configuration it started with. Only what the daemon builds once at its own
//! start (the proxy's TLS stack, hence `tls.trust_system_store`, limits,
//! recording) waits for its next start; the settings form says so. General
//! live reload stays deferred (BACKLOG.md section 9, item 17).

use std::path::{Path, PathBuf};

use humanitl_config::agents::SourceLock;
use humanitl_config::catalog;
use humanitl_config::value::{check_value, parse_value, to_toml};
use humanitl_config::{Language, Origin, Paths, PolicyLocks, ProfileSelection, Resolved, schema};
use humanitl_core::diagnostics::codes::{CONFIG_003, CONFIG_014};
use humanitl_core::{Diagnostic, Severity};
use humanitl_sandbox::profile::CA_CERT_DST;
use humanitl_sandbox::{AdapterRegistry, WORK_DIR_KEY, WorkDirSource};

use crate::{convert, v1};

/// Der Anfang jedes Schlüssels einer Variable der Sandbox.
pub const SANDBOX_ENV_PREFIX: &str = "sandbox.env.";

/// Die Schlüssel, die das Formular der Oberfläche schreibt (HUM-069).
///
/// Der Zugangsschlüssel steht nicht darin: Er geht nie durch `SetConfig` und
/// nie in `config.toml`, sondern über `LlmKey` in den Schlüsselbund
/// ([`crate::llm_key`]); in der Datei steht nur sein Verweis
/// `llm.api_key_ref`, und den schreibt `LlmKey` selbst.
pub const FORM_KEYS: &[&str] = &[
    "hold.timeout_secs",
    "hold.ask_mode",
    "ui.language",
    "ui.theme",
    "ui.notifications",
    "sandbox.work_dir",
    "llm.endpoint",
    "llm.models",
    // Das Opt-out des Vertrauens in die Zertifikatsablage des Systems
    // (HUM-257). Im Projekt-Profil gesperrt, hier schreibt nur der Mensch.
    "tls.trust_system_store",
    // The agent of the next session (HUM-274); only ids of the registry.
    AGENT_ADAPTER_KEY,
    // Where the agent's changes go (HUM-357): `auto`, `direct` or
    // `disposable`. Closed to project profiles; here only the human writes.
    "sandbox.mode",
    // Whether the daemon asks GitHub once a day for a newer release
    // (HUM-382). Closed to project profiles; here only the human writes.
    "update.check",
    // The sandbox backend of the next sessions (HUM-440): `auto` or one of
    // the names `SandboxBackends` lists. Closed to project profiles; here
    // only the human writes.
    "sandbox.backend",
    // The decision proxy behind Humanitl (HUM-511, ADR-0022): address, CA
    // file and who resolves. Closed to project profiles; here only the human
    // writes. The credentials go through `Egress`, never through this form.
    "egress.proxy",
    "egress.proxy_ca",
    "egress.proxy_resolve",
    // The cloud lock (GitHub #113): `allow` or `block`. Written here into
    // `config.toml`; over all levels the strictest value applies, so a
    // global `block` stays whatever another level says.
    "llm.cloud",
    // Whether the daemon keeps agents installed in isolation up to date
    // (GitHub #203): `off`, `notify` or `install`. Closed to project
    // profiles; here only the human writes.
    "agents.auto_update",
    // Whether Setup contacts the saved model server by itself when it opens
    // (GitHub #206); off waits for a click. Closed to project profiles; here
    // only the human writes.
    "llm.check_on_setup",
];

/// The key of the agent choice in the form (HUM-274).
pub const AGENT_ADAPTER_KEY: &str = "agent.adapter";

/// So viele Zeichen eines abgelehnten Schlüssels stehen im Befund. Der Text
/// reist im Status mit, und ein Client bestimmt die Länge des Schlüssels.
const SHOWN_KEY_CHARS: usize = 80;

/// Setzt den Wert und antwortet mit der Konfiguration, wie sie danach gilt.
///
/// Blockiert, weil es eine Datei liest und schreibt; der Dienst ruft es in
/// [`tokio::task::spawn_blocking`].
///
/// # Errors
///
/// `CONFIG_014` für einen Schlüssel, den `SetConfig` nicht schreibt,
/// `CONFIG_003` für einen Wert, den das Schema oder die Prüfung ablehnt, und
/// die Befunde von [`humanitl_config::edit::set_value`], wenn die Datei nicht
/// geändert wurde. Geschrieben ist in keinem der Fälle etwas.
pub fn set(paths: &Paths, key: &str, value: &str) -> Result<v1::ConfigSnapshot, Diagnostic> {
    set_expecting(paths, key, value, "")
}

/// Wie [`set`]; für `llm.endpoint` und `llm.models` mit dem gespeicherten
/// Server, dessen Ansicht der Client bearbeitet hat (HUM-289,
/// `SetConfigRequest.expected_server`). Ist ein anderer aktiv, wird nichts
/// geschrieben.
///
/// # Errors
///
/// Wie [`set`], dazu `CONFIG_021`, wenn `expected_server` nicht mehr der
/// aktive Server ist.
pub fn set_expecting(
    paths: &Paths,
    key: &str,
    value: &str,
    expected_server: &str,
) -> Result<v1::ConfigSnapshot, Diagnostic> {
    set_locked(
        paths,
        key,
        value,
        expected_server,
        &SourceLock::of_policy(paths),
        &PolicyLocks::of_policy(paths),
    )
}

/// Wie [`set_expecting`], mit der Sperre der Quelle der Agenten, die der
/// Daemon hält (HUM-518), und den Sperren einer Firmenvorgabe (HUM-534).
/// Jeder Schreibweg von `agents.source` und `agents.<id>.source` endet hier
/// oder in `humanitl config set`, und beide fragen
/// [`humanitl_config::agents::refuse_locked_write`]; ein Schlüssel, den die
/// Vorgabe sperrt, wird mit keinem Wert geschrieben.
///
/// `SetConfig` schreibt nur die globale `config.toml`, nie eine Projektwahl:
/// Die schreibt allein `Projects.save_choice` (HUM-534, Spezifikation 2b).
///
/// # Errors
///
/// Wie [`set_expecting`], dazu `AGENT_010` für `host` unter einer Sperre der
/// Quelle und für jeden Schlüssel, den die Vorgabe sperrt.
pub fn set_locked(
    paths: &Paths,
    key: &str,
    value: &str,
    expected_server: &str,
    lock: &SourceLock,
    policy: &PolicyLocks,
) -> Result<v1::ConfigSnapshot, Diagnostic> {
    // Jeder Schlüssel, den das Schreiben berührt (Review HUM-534): Endpunkt
    // und Modelle des aktiven Servers gehen auch in seinen Eintrag unter
    // `llm.servers` (`servers::mirror_of`), eine Sperre dort gilt also auch
    // hier. Sperren eines Vorfahren decken die Kinder (`PolicyLocks::covering`).
    let mirrored = humanitl_config::servers::is_server_setting(key)
        .then_some(humanitl_config::servers::SERVERS);
    humanitl_config::policy::refuse_locked_keys(std::iter::once(key).chain(mirrored), policy)?;
    humanitl_config::agents::refuse_locked_write(key, Some(value.trim()), lock)?;
    if key.starts_with(SANDBOX_ENV_PREFIX) {
        let name = accepted(key, value)?;
        humanitl_config::edit::set_sandbox_env(&paths.config_path(), name, value)?;
    } else if is_form_key(key) {
        // Endpunkt und Modelle sind die Ansicht des aktiven Servers: Sie
        // ändern sich nie, während `LlmKey` einen Schlüssel ablegt (HUM-289).
        let _order = humanitl_config::servers::is_server_setting(key)
            .then(|| humanitl_config::servers::lock(paths))
            .transpose()?;
        set_form_value(paths, key, value, expected_server.trim())?;
    } else {
        return Err(refused(&format!(
            "{} is not one of the settings of the form",
            shown(key)
        )));
    }
    Ok(snapshot_with(paths, policy))
}

/// Liest und prüft einen Wert des Formulars nach dem Schema, ohne zu
/// schreiben.
///
/// Der Fake (`humanitld --fake`) nimmt denselben Weg und hält das Ergebnis im
/// Speicher; so antworten beide Dienste auf denselben falschen Wert mit
/// demselben Befund.
///
/// # Errors
///
/// `CONFIG_014`, wenn `key` keine Einstellung des Formulars ist, und
/// `CONFIG_003` für einen Text, der kein Wert des Feldes ist oder außerhalb
/// seines Bereichs liegt.
pub fn form_value(
    key: &str,
    text: &str,
) -> Result<(&'static schema::Field, serde_json::Value), Diagnostic> {
    if !is_form_key(key) {
        return Err(refused(&format!(
            "{} is not one of the settings of the form",
            shown(key)
        )));
    }
    let field = schema::field(key).ok_or_else(|| {
        refused(&format!(
            "{key} is not in the schema of this background service"
        ))
    })?;
    let value = parse_value(field, text)?;
    check_value(field, &value)?;
    if key == AGENT_ADAPTER_KEY {
        known_adapter(&value)?;
    }
    Ok((field, value))
}

/// Ob `SetConfig` diesen Schlüssel schreibt: eine Einstellung aus
/// [`FORM_KEYS`] oder eine der Quelle eines Agenten (HUM-518):
/// `agents.source`, `agents.<id>.source`, `agents.<id>.credential_writeback`,
/// `agents.<id>.inference` (GitHub #112, #131) und `agents.<id>.auto_update`
/// (GitHub #203) für jeden Agenten, den
/// `agents` kennt. Die Oberfläche (HUM-521, die geführte Einrichtung #111) und
/// ein `ChangeSetting`-Fix schreiben sie hierüber; den Wert prüft das Schema.
#[must_use]
pub fn is_form_key(key: &str) -> bool {
    if FORM_KEYS.contains(&key) || key == "agents.source" {
        return true;
    }
    // Auch ein Name, den der Adapter nicht erklärt: `SetConfig` nimmt den
    // Schlüssel an und lehnt ihn in [`check_declared_option`] mit Grund ab.
    if option_key(key).is_some() {
        return true;
    }
    key.strip_prefix("agents.")
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(agent, leaf)| {
            humanitl_config::agents::KNOWN_AGENTS.contains(&agent)
                && matches!(
                    leaf,
                    "source" | "credential_writeback" | "inference" | "auto_update"
                )
        })
}

/// Der Adapter und der Name hinter `key` (`agents.<id>.options.<name>`,
/// GitHub #199); `None` für jeden anderen Schlüssel und für einen Agenten,
/// den das Register nicht kennt.
fn option_key(key: &str) -> Option<(&'static humanitl_sandbox::AgentDescriptor, &str)> {
    let (agent, rest) = key.strip_prefix("agents.")?.split_once('.')?;
    let name = rest.strip_prefix("options.")?;
    let descriptor = AdapterRegistry::builtin()
        .descriptors()
        .find(|descriptor| descriptor.id() == agent)?;
    Some((descriptor, name))
}

/// Prüft den Wert einer eigenen Option gegen ihre Erklärung (GitHub #199),
/// bevor er in `config.toml` geht: dieselbe Prüfung wie beim Start
/// ([`humanitl_sandbox::agent::descriptor::check_options`]). Ein Name, den
/// der Adapter nicht erklärt, wird abgelehnt und nicht geschrieben: Sonst
/// scheiterte danach jeder Start des Agenten an einem Tippfehler.
///
/// # Errors
///
/// `CONFIG_003` von [`humanitl_sandbox::agent::descriptor::check_options`].
pub fn check_declared_option(key: &str, value: &serde_json::Value) -> Result<(), Diagnostic> {
    let Some((descriptor, name)) = option_key(key) else {
        return Ok(());
    };
    let value = match value {
        serde_json::Value::Bool(flag) => humanitl_config::AgentOptionValue::Bool(*flag),
        serde_json::Value::Number(number) => number.as_i64().map_or_else(
            || humanitl_config::AgentOptionValue::Text(number.to_string()),
            humanitl_config::AgentOptionValue::Integer,
        ),
        other => humanitl_config::AgentOptionValue::Text(
            other
                .as_str()
                .map_or_else(|| other.to_string(), ToOwned::to_owned),
        ),
    };
    humanitl_sandbox::agent::descriptor::check_options(
        descriptor,
        &std::collections::BTreeMap::from([(name.to_owned(), value)]),
    )
}

/// Refuses an `agent.adapter` that names no built-in adapter (HUM-274).
///
/// The schema knows only "a string"; which ids exist knows the registry of
/// the sandbox. Written anyway, the next session would start without the
/// passthrough rule and every inference would be held (`CONFIG_003` there).
fn known_adapter(value: &serde_json::Value) -> Result<(), Diagnostic> {
    let registry = AdapterRegistry::builtin();
    let id = value.as_str().unwrap_or_default();
    if registry.get(id).is_some() {
        return Ok(());
    }
    Err(Diagnostic::builder(CONFIG_003, Severity::Error)
        .why(format!(
            "agent.adapter = {} names no adapter of this background service; known: {}",
            shown(&value.to_string()),
            registry.ids().join(", ")
        ))
        // Die erste Kennung nur, wenn `config set` sie nimmt; ein leeres
        // Register schlägt nichts vor (HUM-507).
        .maybe_fix(
            registry
                .ids()
                .first()
                .and_then(|id| humanitl_config::value::change_setting(AGENT_ADAPTER_KEY, *id)),
        )
        .build())
}

/// Schreibt eine Einstellung des Formulars.
fn set_form_value(
    paths: &Paths,
    key: &str,
    text: &str,
    expected_server: &str,
) -> Result<(), Diagnostic> {
    let (field, value) = form_value(key, text).map_err(|found| {
        let minimum = crate::agents::configured(paths)
            .map(|config| config.sandbox.min_isolation)
            .unwrap_or_default();
        humanitl_config::value::fix_above_minimum(found, minimum)
    })?;
    check_declared_option(key, &value)?;
    let mut toml_value = to_toml(field, &value)?;
    let file = paths.config_path();
    // Ein gewählter Ordner wird geprüft und in seiner aufgelösten Form
    // geschrieben (HUM-293): Geschrieben wird, was geprüft wurde, und ein
    // Verweis, der später woandershin zeigt, nimmt den Projektordner nicht
    // mit.
    if key == WORK_DIR_KEY
        && let Some(dir) = value.as_str()
    {
        let checked = check_chosen_work_dir(paths, &file, Path::new(dir))?;
        toml_value = Some(toml::Value::String(checked.display().to_string()));
    }
    let segments: Vec<String> = key.split('.').map(ToOwned::to_owned).collect();
    if expected_server.is_empty() {
        // Gibt es gespeicherte Server, nennt ein Client, der die Ansicht des
        // aktiven schreibt, ihn auch (Review): Ohne Namen ließe sich nicht
        // prüfen, ob der Wert für diesen Server getippt wurde.
        if humanitl_config::servers::is_server_setting(key)
            && humanitl_config::servers::has_servers(&crate::llm_servers::read_table(paths)?)
        {
            return Err(humanitl_core::Diagnostic::builder(
                humanitl_core::diagnostics::codes::CONFIG_021,
                Severity::Error,
            )
            .why(format!(
                "{key} was not written: saved model servers exist, and the request names none; \
                 a client writes the active server's view only together with its name \
                 (SetConfigRequest.expected_server)"
            ))
            .fix(humanitl_core::FixAction::CopyCommand(
                "humanitl llm server ls".to_owned(),
            ))
            .build());
        }
        humanitl_config::edit::set_value(&file, &segments, toml_value.as_ref(), |candidate| {
            probe(paths, &file, candidate, key)
        })?;
        return Ok(());
    }
    // Unter der Sperre der Datei: Erst wenn der erwartete Server noch aktiv
    // ist, geht der Wert in die flachen Schlüssel und in seinen Eintrag.
    humanitl_config::edit::edit_with(
        &file,
        |old| {
            let active = humanitl_config::servers::active_name(old).unwrap_or_default();
            if active != expected_server {
                return Err(humanitl_core::Diagnostic::builder(
                    humanitl_core::diagnostics::codes::CONFIG_021,
                    Severity::Error,
                )
                .why(format!(
                    "{key} was not written: it was entered for the server {expected_server}, \
                     and the active server is {} now",
                    if active.is_empty() {
                        "none"
                    } else {
                        active.as_str()
                    }
                ))
                .build());
            }
            let mut edits = vec![humanitl_config::edit::Edit::new(
                segments.clone(),
                toml_value.clone(),
            )];
            edits.extend(humanitl_config::servers::mirror_of(
                old,
                &segments,
                toml_value.as_ref(),
            ));
            Ok(edits)
        },
        |candidate| probe(paths, &file, candidate, key),
    )?;
    Ok(())
}

/// Prüft einen Ordner, der als `sandbox.work_dir` geschrieben werden soll,
/// mit denselben Stufen wie einen Ordner aus `Sandbox(Plan)` (HUM-293,
/// [`crate::work_dir::check_requested`]).
///
/// Ein Ordner, den der nächste Start verweigerte, kommt so nie in die Datei:
/// Sonst stünde dort ein Wert, an dem jede Kommandozeile und jeder Start der
/// Oberfläche scheiterte, und das Setup hätte ihn trotzdem angenommen. Ein
/// Ordner außerhalb des Heimatverzeichnisses geht nur, wenn er schon in
/// `sandbox.work_dir` steht, also von einem Menschen erklärt wurde.
///
/// Ein relativer Pfad ist `CONFIG_003`, und zwar hier und nicht erst in der
/// Gegenprobe: Lädt die Datei schon wegen eines anderen Werts nicht, ließe
/// die Gegenprobe den neuen Wert durch (Review HUM-293).
///
/// # Errors
///
/// `CONFIG_003` für einen relativen Pfad, `SANDBOX_006` mit dem Grund für
/// einen Ordner, der kein Projekt sein darf; geschrieben ist dann nichts.
fn check_chosen_work_dir(paths: &Paths, file: &Path, dir: &Path) -> Result<PathBuf, Diagnostic> {
    if !dir.is_absolute() {
        return Err(Diagnostic::builder(CONFIG_003, Severity::Error)
            .why(format!(
                "{WORK_DIR_KEY} = {} is not an absolute path; a project folder is written out \
                 from the root, such as ~/projects/xyz expanded",
                shown(&dir.display().to_string())
            ))
            .fix(humanitl_sandbox::choose_folder_fix())
            .build());
    }
    let configured = load_with(paths, file.is_file().then(|| file.to_path_buf()))
        .ok()
        .and_then(|resolved| resolved.config.sandbox.work_dir);
    crate::work_dir::check_requested(paths, configured.as_deref(), dir, &WorkDirSource::Chosen)
}

/// Lädt die Konfiguration so, wie der nächste Start sie lädt — mit der
/// Nebendatei an der Stelle von `config.toml` — und entscheidet, ob der Wert
/// geschrieben werden darf: [`humanitl_config::write_check::check_write`],
/// dieselbe Entscheidung wie `humanitl config set` (HUM-562), mit allen
/// Befunden statt nur dem ersten. Ein alter Fehler, den das Formular nicht
/// beheben kann (aus der Umgebung), sperrt es nicht; ein alter Fehler in der
/// Datei, der den Start verhindert, sperrt jeden anderen Schlüssel, und ein
/// Wert, der selbst falsch ist, wird nie geschrieben.
///
/// # Errors
///
/// Der Befund, mit dem das Schreiben abgelehnt wird, mit dem Pfad der
/// Nebendatei durch den von `config.toml` ersetzt.
pub(crate) fn probe(
    paths: &Paths,
    file: &Path,
    candidate: &Path,
    key: &str,
) -> Result<(), Diagnostic> {
    let probe = humanitl_config::write_check::ProbeContext {
        selection: ProfileSelection::default(),
        cwd: None,
        env: paths.env().clone(),
        global: file.to_path_buf(),
    };
    humanitl_config::write_check::check_write(
        &probe,
        key,
        humanitl_config::write_check::Scope::Global,
        file,
        candidate,
    )
    .map(|_| ())
}

/// Die Konfiguration ohne Profilwunsch mit dieser Datei als globaler.
fn load_with(paths: &Paths, global: Option<PathBuf>) -> Result<Resolved, Diagnostic> {
    let sources = humanitl_config::sources_with_global(
        &ProfileSelection::default(),
        None,
        paths.env(),
        &[],
        global,
    )?;
    humanitl_config::load(&sources)
}

/// Der Name der Variable, wenn der Auftrag unter `sandbox.env` angenommen
/// wird.
///
/// # Errors
///
/// `CONFIG_014`, wenn der Schlüssel nicht `sandbox.env.<NAME>` ist, `NAME` nicht
/// aus Großbuchstaben, Ziffern und `_` besteht oder mit einer Ziffer beginnt,
/// `NAME` den dynamischen Loader steuert, oder wenn der Wert nicht das
/// Zertifikat der Sandbox ist.
pub fn accepted<'a>(key: &'a str, value: &str) -> Result<&'a str, Diagnostic> {
    let Some(name) = key.strip_prefix(SANDBOX_ENV_PREFIX) else {
        return Err(refused(&format!(
            "{} is not an environment variable of the sandbox",
            shown(key)
        )));
    };
    if !is_variable_name(name) {
        return Err(refused(&format!(
            "{} is not a name this call writes: upper-case letters, digits and _, not starting \
             with a digit",
            shown(name)
        )));
    }
    if humanitl_config::is_loader_key(name) {
        return Err(refused(&format!("{name} steers the dynamic loader")));
    }
    if value != CA_CERT_DST {
        return Err(refused(&format!(
            "the value for {name} is not {CA_CERT_DST}"
        )));
    }
    Ok(name)
}

/// Ob `name` ein Variablenname ist, wie ihn die CA-Variablen tragen.
fn is_variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_uppercase() || first == '_')
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Der Anfang eines Textes, den ein Client geschickt hat, gekürzt für den
/// Befund.
fn shown(text: &str) -> String {
    if text.chars().count() <= SHOWN_KEY_CHARS {
        return text.to_owned();
    }
    let head: String = text.chars().take(SHOWN_KEY_CHARS).collect();
    format!("{head}…")
}

/// `CONFIG_014` mit dem Grund und dem, was angenommen würde.
fn refused(reason: &str) -> Diagnostic {
    Diagnostic::builder(CONFIG_014, Severity::Error)
        .why(format!(
            "SetConfig did not write this: {reason}. It writes the settings of the form ({}) \
             and sandbox.env.NAME set to {CA_CERT_DST}, the certificate Humanitl mounts in the \
             sandbox. Anything else goes into config.toml by hand (humanitl config edit).",
            FORM_KEYS.join(", ")
        ))
        .build()
}

/// Die Konfiguration ohne Profilwunsch, wie eine Sitzung ohne Wunsch sie
/// bekäme, samt dem Pfad der Datei, die `SetConfig` schreibt.
///
/// Scheitert die Auflösung — ein Profil, das nicht mehr parst, ein anderer
/// Wert außerhalb seines Bereichs —, steht ihr Befund in `diagnostics`, und
/// `toml` bleibt leer. Nach einem `SetConfig` ist trotzdem geschrieben; eine
/// Antwort, die das als Fehler meldete, sagte dem Menschen, sein Klick sei
/// verloren.
#[must_use]
pub fn snapshot(paths: &Paths) -> v1::ConfigSnapshot {
    snapshot_with(paths, &PolicyLocks::of_policy(paths))
}

/// [`snapshot`] mit diesen Sperren einer Firmenvorgabe als oberster Ebene
/// (HUM-534).
#[must_use]
pub fn snapshot_with(paths: &Paths, policy: &PolicyLocks) -> v1::ConfigSnapshot {
    let resolved =
        humanitl_config::sources_for(&ProfileSelection::default(), None, paths.env(), &[])
            .map(|sources| sources.with_policy(policy.clone()))
            .and_then(|sources| humanitl_config::load(&sources));
    finish(paths, resolved, None)
}

/// [`snapshot`] für ein Projekt aus dem Register (HUM-532,
/// `GetConfig.project_id`): sein Ordner wählt das Projekt-Profil, und seine
/// Projektwahl ist die Ebene mit der Herkunft `project-choice`. Lädt die Wahl
/// nicht mehr (`CONFIG_024`), steht ihr Befund in `diagnostics`, und die Werte
/// sind die ohne sie.
#[must_use]
pub fn project_snapshot(
    paths: &Paths,
    locks: &PolicyLocks,
    row: &humanitl_recorder::ProjectRow,
) -> v1::ConfigSnapshot {
    let (resolved, found) =
        crate::projects::resolve_for(paths, locks, &SourceLock::of_policy(paths), row);
    finish(paths, resolved, found)
}

/// [`snapshot`] für einen Ordner, den das Register nicht kennt (HUM-534):
/// wie ein Start dort, mit seinem Projekt-Profil und ohne Projektwahl.
#[must_use]
pub fn folder_snapshot(paths: &Paths, locks: &PolicyLocks, folder: &str) -> v1::ConfigSnapshot {
    finish(
        paths,
        crate::projects::resolve_folder(paths, locks, folder),
        None,
    )
}

fn finish(
    paths: &Paths,
    resolved: Result<Resolved, Diagnostic>,
    found: Option<Diagnostic>,
) -> v1::ConfigSnapshot {
    let mut snapshot =
        match resolved.and_then(|resolved| convert::config_snapshot_to_proto(&resolved, false)) {
            Ok(snapshot) => snapshot,
            Err(diagnostic) => v1::ConfigSnapshot {
                diagnostics: vec![convert::diagnostic_to_proto(&diagnostic)],
                ..v1::ConfigSnapshot::default()
            },
        };
    if let Some(found) = found {
        snapshot
            .diagnostics
            .insert(0, convert::diagnostic_to_proto(&found));
    }
    snapshot.config_path = paths.config_path().display().to_string();
    snapshot
}

/// Was der Katalog einer Antwort außer den Werten braucht (HUM-534).
#[derive(Debug, Clone, Default)]
pub struct CatalogScope {
    /// Die Sperren einer Firmenvorgabe.
    pub policy: PolicyLocks,
    /// Die Sperre der Quelle der Agenten (HUM-518).
    pub source_lock: SourceLock,
    /// Ob der Daemon Wegwerf-Sandboxen kann (`sandbox.disposable`); ohne
    /// steht `sandbox.mode` nicht im Katalog, denn es gäbe nichts zu wählen.
    pub offers_disposable: bool,
}

/// Der Einstellungskatalog zu einer Antwort von `GetConfig` (HUM-534): die
/// Texte in der Sprache der Anfrage, sonst in `ui.language` der Antwort, und
/// je Eintrag die Herkunft aus `snapshot.origins`, die Sperre und ob der
/// Schlüssel auf der Erlaubnisliste der Projektwahl steht.
#[must_use]
pub fn catalog_for(
    snapshot: &v1::ConfigSnapshot,
    asked_language: &str,
    scope: &CatalogScope,
) -> v1::SettingsCatalog {
    let configured = serde_json::from_str::<serde_json::Value>(&snapshot.values_json)
        .ok()
        .and_then(|values| {
            values
                .pointer("/ui/language")
                .and_then(serde_json::Value::as_str)
                .map(|text| catalog::language_of(text, Language::En))
        })
        .unwrap_or(Language::En);
    let language = catalog::language_of(asked_language, configured);
    let built = named_agents(catalog::catalog(language), &AdapterRegistry::builtin());
    let origin_of = |id: &str| {
        snapshot
            .origins
            .iter()
            .find(|origin| origin.key == id)
            .cloned()
            .unwrap_or_default()
    };
    v1::SettingsCatalog {
        language: match language {
            Language::En => "en",
            Language::De => "de",
        }
        .to_owned(),
        categories: built
            .categories
            .into_iter()
            .map(|category| v1::SettingsCategory {
                id: category.id.to_owned(),
                order: category.order,
                title: category.title,
            })
            .collect(),
        entries: built
            .entries
            .into_iter()
            .filter(|entry| entry.id != "sandbox.mode" || scope.offers_disposable)
            .map(|entry| {
                let origin = origin_of(&entry.id);
                let lock = lock_of(&entry.id, scope);
                // Eine gesperrte Zeile zeigt die Ebene der Firma, mit dem,
                // der sperrt (#175); sonst die Herkunft des Werts.
                let (origin_label, origin_short_label) = match &lock {
                    Some(lock) => {
                        let by = Origin::Policy(lock.locked_by.clone());
                        (by.label(), by.short_label().to_owned())
                    }
                    None => (origin.label, origin.short_label),
                };
                v1::SettingsEntry {
                    id: entry.id.clone(),
                    category: entry.category.to_owned(),
                    order: entry.order,
                    origin: origin.origin,
                    origin_label,
                    origin_short_label,
                    lock,
                    in_project_choice: humanitl_config::is_choice_key(&entry.id),
                    title: entry.title,
                    help: entry.help,
                    details: entry.details,
                    keywords: entry.keywords,
                    control: entry.control.as_str().to_owned(),
                    choices: entry
                        .choices
                        .into_iter()
                        .map(|choice| v1::SettingsChoice {
                            value: choice.value,
                            title: choice.title,
                        })
                        .collect(),
                    next_session: entry.next_session,
                    tier: entry.tier.as_str().to_owned(),
                    client: entry.client.as_str().to_owned(),
                }
            })
            .collect(),
    }
}

/// Der Katalog mit den Agenten des Registers als Auswahl von
/// `agent.adapter` (GitHub #197): je Adapter seine Kennung und als Name der
/// Produktname aus seiner Beschreibung, in der Reihenfolge des Registers.
/// Die Sprachdateien nennen keinen Agenten; ein Produktname wird nicht
/// übersetzt.
///
/// Dazu die Zeilen je Agent aus seiner Beschreibung (GitHub #199): wohin er
/// seine Inferenz schickt, für jeden Agenten, dessen Adapter eigene
/// Provider erklärt, und jede eigene Option, die sein Adapter erklärt. Sie
/// stehen am Ende der Kategorie `agents`, in der Reihenfolge des Registers.
#[must_use]
pub fn named_agents(mut built: catalog::Catalog, registry: &AdapterRegistry) -> catalog::Catalog {
    for entry in &mut built.entries {
        if entry.id == catalog::AGENT_ADAPTER_ENTRY {
            entry.choices = registry
                .descriptors()
                .map(|descriptor| catalog::Choice {
                    value: descriptor.id().to_owned(),
                    title: descriptor.display_name().to_owned(),
                })
                .collect();
        }
    }
    let rows = agent_rows(built.language, registry);
    let mut order = built
        .entries
        .iter()
        .filter(|entry| entry.category == AGENTS_CATEGORY)
        .map(|entry| entry.order.saturating_add(1))
        .max()
        .unwrap_or(0);
    let at = built
        .entries
        .iter()
        .rposition(|entry| entry.category == AGENTS_CATEGORY)
        .map_or(built.entries.len(), |last| last.saturating_add(1));
    let rows: Vec<catalog::Entry> = rows
        .into_iter()
        .map(|mut row| {
            row.order = order;
            order = order.saturating_add(1);
            row
        })
        .collect();
    built.entries.splice(at..at, rows);
    built
}

/// Die Kategorie der Zeilen je Agent.
const AGENTS_CATEGORY: &str = "agents";

/// Die Zeilen je Agent aus den Beschreibungen des Registers (GitHub #199).
fn agent_rows(language: Language, registry: &AdapterRegistry) -> Vec<catalog::Entry> {
    use humanitl_sandbox::agent::descriptor::OptionKind;
    let mut rows = Vec::new();
    for id in registry.ids() {
        let Some(adapter) = registry.get(id) else {
            continue;
        };
        let descriptor = adapter.descriptor();
        if adapter.own_inference().is_some() {
            rows.push(catalog::agent_inference_entry(
                language,
                descriptor.id(),
                descriptor.display_name(),
            ));
        }
        for option in descriptor.options {
            let text = |localized: humanitl_sandbox::agent::descriptor::Localized| match language {
                Language::En => localized.en.to_owned(),
                Language::De => localized.de.to_owned(),
            };
            let (control, choices) = match option.kind {
                OptionKind::Switch => (catalog::Control::Switch, Vec::new()),
                OptionKind::Choice(values) => (
                    catalog::Control::Choice,
                    values
                        .iter()
                        .map(|value| catalog::Choice {
                            value: (*value).to_owned(),
                            title: (*value).to_owned(),
                        })
                        .collect(),
                ),
            };
            rows.push(catalog::Entry {
                id: format!("agents.{}.options.{}", descriptor.id(), option.name),
                category: AGENTS_CATEGORY,
                order: 0,
                title: text(option.title),
                help: text(option.help),
                details: String::new(),
                keywords: vec![
                    descriptor.display_name().to_owned(),
                    option.name.replace('_', " "),
                ],
                control,
                choices,
                next_session: true,
                tier: humanitl_config::tier::Tier::Advanced,
                client: catalog::Client::All,
            });
        }
    }
    rows
}

/// Die Sperre eines Eintrags: eine der Firmenvorgabe, sonst die der Quelle
/// eines Agenten (HUM-518), die `agents.source` und `agents.<id>.source`
/// auf `depot` hält.
fn lock_of(id: &str, scope: &CatalogScope) -> Option<v1::SettingLock> {
    // Die Zeilen der Server stehen für alle Schlüssel, die `LlmServers`
    // berührt, auch für die ohne eigene Zeile wie `llm.active`: Ist einer
    // gesperrt, lehnt der Dienst jede Änderung der Server ab, und die Zeile
    // sagt es (Review HUM-534, `policy_guard::SERVER_KEYS`).
    let watched: &[&str] =
        if id == humanitl_config::servers::SERVERS || id == humanitl_config::servers::SERVER {
            &crate::policy_guard::SERVER_KEYS
        } else {
            std::slice::from_ref(&id)
        };
    if let Some((path, locked)) = watched.iter().find_map(|key| scope.policy.covering(key)) {
        let reason = if path == id {
            format!("your company fixes this to {}", locked.value)
        } else {
            format!("your company fixes {path}, which this setting writes")
        };
        return Some(v1::SettingLock {
            locked_by: humanitl_core::block::sanitize_note(&locked.by),
            read_only: true,
            reason: humanitl_core::block::sanitize_note(&reason),
        });
    }
    let agent_lock = if id == "agents.source" {
        humanitl_config::agents::KNOWN_AGENTS
            .iter()
            .find_map(|agent| scope.source_lock.for_agent(agent))
    } else {
        id.strip_prefix("agents.")
            .and_then(|rest| rest.strip_suffix(".source"))
            .and_then(|agent| scope.source_lock.for_agent(agent))
    };
    agent_lock.map(|locked| v1::SettingLock {
        locked_by: humanitl_core::block::sanitize_note(&locked.by),
        read_only: true,
        reason:
            "the company lock fixes the source of this agent to the copy installed in isolation"
                .to_owned(),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_config::Env;

    use super::*;

    const KEY: &str = "sandbox.env.CURL_CA_BUNDLE";

    fn refusal(key: &str, value: &str) -> Diagnostic {
        accepted(key, value).expect_err("must be refused")
    }

    /// Pfade unter einem eigenen Verzeichnis: Kein Test fasst die
    /// Konfiguration des Menschen an.
    fn paths_in(dir: &Path) -> Paths {
        Paths::new(Env::from_pairs([
            ("HOME", dir.display().to_string()),
            ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
            ("XDG_DATA_HOME", dir.join("data").display().to_string()),
        ]))
    }

    #[test]
    fn the_ca_variable_with_the_sandbox_certificate_is_accepted() {
        assert_eq!(accepted(KEY, CA_CERT_DST).unwrap(), "CURL_CA_BUNDLE");
        assert_eq!(
            accepted("sandbox.env.NODE_EXTRA_CA_CERTS", CA_CERT_DST).unwrap(),
            "NODE_EXTRA_CA_CERTS"
        );
    }

    #[test]
    fn another_value_is_config_014() {
        let refused = refusal(KEY, "/tmp/evil.crt");
        assert_eq!(refused.code, CONFIG_014);
        assert!(
            refused.why.contains("is not /etc/humanitl/ca.crt"),
            "{}",
            refused.why
        );
    }

    #[test]
    fn a_key_outside_sandbox_env_is_config_014() {
        for key in [
            "hold.timeout_secs",
            "sandbox.env",
            "sandbox.envX.CURL_CA_BUNDLE",
            "CURL_CA_BUNDLE",
        ] {
            assert_eq!(refusal(key, CA_CERT_DST).code, CONFIG_014, "{key}");
        }
    }

    #[test]
    fn a_name_that_is_not_a_plain_variable_is_config_014() {
        for name in ["", "curl_ca_bundle", "1ST", "A.B", "A B", "A=B", "Ä"] {
            let key = format!("{SANDBOX_ENV_PREFIX}{name}");
            assert_eq!(refusal(&key, CA_CERT_DST).code, CONFIG_014, "{key:?}");
        }
    }

    #[test]
    fn a_loader_variable_is_config_014_even_with_the_certificate() {
        let refused = refusal("sandbox.env.LD_PRELOAD", CA_CERT_DST);
        assert_eq!(refused.code, CONFIG_014);
        assert!(refused.why.contains("dynamic loader"), "{}", refused.why);
    }

    #[test]
    fn a_long_key_is_cut_in_the_finding() {
        let key = "x".repeat(10_000);
        let refused = refusal(&key, CA_CERT_DST);
        assert!(refused.why.len() < 1_000, "{} bytes", refused.why.len());
    }

    /// Jede Einstellung des Formulars landet in `config.toml`, Kommentare und
    /// Reihenfolge bleiben, und die Antwort trägt den Wert (HUM-069).
    #[test]
    fn a_form_setting_is_written_and_the_comment_stays() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let work = dir.path().join("project");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(
            paths.config_path(),
            "# mein Kommentar\n[hold]\ntimeout_secs = 300 # fünf Minuten\n",
        )
        .unwrap();

        let work_text = work.display().to_string();
        for (key, value) in [
            ("hold.timeout_secs", "600"),
            ("hold.ask_mode", "none"),
            ("ui.language", "de"),
            ("ui.theme", "light"),
            ("ui.notifications", "false"),
            ("sandbox.work_dir", work_text.as_str()),
            ("llm.endpoint", "http://192.168.1.20:11434/"),
            ("llm.models", r#"["qwen2.5-coder:14b"]"#),
            ("tls.trust_system_store", "false"),
            ("agent.adapter", "pi"),
            ("sandbox.mode", "disposable"),
            ("sandbox.backend", humanitl_sandbox::PLATFORM_BACKEND_NAME),
        ] {
            set(&paths, key, value).unwrap_or_else(|d| panic!("{key}: {}", d.why));
        }
        let text = std::fs::read_to_string(paths.config_path()).unwrap();
        assert!(
            text.starts_with("# mein Kommentar\n[hold]\ntimeout_secs = 600 # fünf Minuten"),
            "{text}"
        );
        let snapshot = snapshot(&paths);
        let values: serde_json::Value = serde_json::from_str(&snapshot.values_json).unwrap();
        assert_eq!(values["hold"]["timeout_secs"], 600);
        assert_eq!(values["hold"]["ask_mode"], "none");
        assert_eq!(values["ui"]["language"], "de");
        assert_eq!(values["ui"]["theme"], "light");
        assert_eq!(values["ui"]["notifications"], false);
        // Der aufgelöste Ordner (HUM-293).
        assert_eq!(
            values["sandbox"]["work_dir"],
            work.canonicalize().unwrap().display().to_string()
        );
        assert_eq!(values["llm"]["endpoint"], "http://192.168.1.20:11434/");
        assert_eq!(values["llm"]["models"][0], "qwen2.5-coder:14b");
        assert_eq!(values["tls"]["trust_system_store"], false);
        assert_eq!(values["agent"]["adapter"], "pi");
        assert_eq!(values["sandbox"]["mode"], "disposable");
        assert_eq!(
            snapshot.config_path,
            paths.config_path().display().to_string()
        );
    }

    /// Ein Wert außerhalb des Bereichs und ein Wert, den die Prüfung der
    /// Konfiguration ablehnt, kommen nicht in die Datei (HUM-069).
    #[test]
    fn a_wrong_value_is_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        for (key, value) in [
            ("hold.ask_mode", "sometimes"),
            // Without egress.proxy there is no proxy to decide (HUM-512).
            ("hold.ask_mode", "upstream"),
            ("ui.theme", "pink"),
            ("hold.timeout_secs", "0"),
            ("hold.timeout_secs", "soon"),
            ("llm.endpoint", "ftp://model.lan/"),
            ("sandbox.work_dir", "relative/dir"),
            ("tls.trust_system_store", "maybe"),
            // An id the registry does not know (HUM-274).
            ("agent.adapter", "aider"),
            ("agent.adapter", "Pi"),
            // Only the three modes of the schema (HUM-357).
            ("sandbox.mode", "throwaway"),
            // Only the backends of the schema (HUM-440).
            ("sandbox.backend", "docker"),
        ] {
            let refused = set(&paths, key, value).expect_err(key);
            assert_eq!(
                refused.code.as_str(),
                "CONFIG_003",
                "{key} = {value}: {}",
                refused.why
            );
        }
        assert!(!paths.config_path().exists(), "nothing was written");
    }

    /// Ein Ordner, den der Start verweigerte, kommt nicht in die Datei
    /// (HUM-293): das Heimatverzeichnis ist `SANDBOX_006`, die Datei bleibt
    /// Byte für Byte, wie sie war, und ein Projekt darunter wird geschrieben.
    #[test]
    fn home_as_the_project_folder_is_refused_and_the_file_stays() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        let before = "# mein Kommentar\n[hold]\ntimeout_secs = 300\n";
        std::fs::write(paths.config_path(), before).unwrap();

        let home = dir.path().display().to_string();
        let refused = set(&paths, "sandbox.work_dir", &home).expect_err("home is no project");
        assert_eq!(refused.code.as_str(), "SANDBOX_006", "{}", refused.why);
        assert!(
            refused.why.contains("the folder just chosen"),
            "{}",
            refused.why
        );
        assert_eq!(
            std::fs::read_to_string(paths.config_path()).unwrap(),
            before,
            "nothing was written"
        );

        let outside = tempfile::tempdir().unwrap();
        let refused = set(
            &paths,
            "sandbox.work_dir",
            &outside.path().display().to_string(),
        )
        .expect_err("outside home");
        assert_eq!(refused.code.as_str(), "SANDBOX_006", "{}", refused.why);
        assert_eq!(
            std::fs::read_to_string(paths.config_path()).unwrap(),
            before
        );

        let project = dir.path().join("Masterthesis");
        std::fs::create_dir_all(&project).unwrap();
        set(&paths, "sandbox.work_dir", &project.display().to_string()).expect("a project");
        let values: serde_json::Value =
            serde_json::from_str(&snapshot(&paths).values_json).unwrap();
        assert_eq!(
            values["sandbox"]["work_dir"],
            project.canonicalize().unwrap().display().to_string()
        );
    }

    /// Ein relativer Ordner ist `CONFIG_003`, auch wenn die Datei schon wegen
    /// eines anderen Werts nicht lädt und die Gegenprobe deshalb nachsichtig
    /// ist (Review HUM-293); die Datei bleibt, wie sie war.
    #[test]
    fn a_relative_folder_is_refused_beside_an_old_error() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        let before = "[hold]\ntimeout_secs = 0\n";
        std::fs::write(paths.config_path(), before).unwrap();
        for relative in ["relative/dir", "Masterthesis", "./x"] {
            let refused = set(&paths, "sandbox.work_dir", relative).expect_err(relative);
            assert_eq!(refused.code.as_str(), "CONFIG_003", "{}", refused.why);
        }
        assert_eq!(
            std::fs::read_to_string(paths.config_path()).unwrap(),
            before
        );
    }

    /// HUM-562: Ein alter Fehler in `config.toml`, der den Start verhindert,
    /// sperrt jeden anderen Schlüssel des Formulars mit seinem eigenen Befund;
    /// sein eigener Schlüssel repariert ihn. Ein alter Fehler aus der
    /// Umgebung sperrt nicht, das Formular könnte ihn nicht beheben.
    #[test]
    fn an_old_error_in_the_file_blocks_another_key_but_not_its_repair() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        std::fs::create_dir_all(paths.config_dir()).unwrap();

        let relative_root = "[resolver]\ntest_ca = \"ca.pem\"\n";
        std::fs::write(paths.config_path(), relative_root).unwrap();
        let refused = set(&paths, "ui.theme", "dark").expect_err("the file cannot start");
        assert_eq!(refused.code.as_str(), "CONFIG_012", "{}", refused.why);
        assert!(
            refused.why.contains("resolver.test_ca is ca.pem"),
            "{}",
            refused.why
        );
        assert!(
            refused.why.contains("ui.theme is not written"),
            "{}",
            refused.why
        );
        assert_eq!(
            std::fs::read_to_string(paths.config_path()).unwrap(),
            relative_root
        );

        let bad_timeout = "[hold]\ntimeout_secs = 0\n";
        std::fs::write(paths.config_path(), bad_timeout).unwrap();
        let refused = set(&paths, "ui.theme", "dark").expect_err("the file cannot start");
        assert_eq!(refused.code.as_str(), "CONFIG_003", "{}", refused.why);
        assert!(refused.why.contains("hold.timeout_secs"), "{}", refused.why);
        assert_eq!(
            std::fs::read_to_string(paths.config_path()).unwrap(),
            bad_timeout
        );
        set(&paths, "hold.timeout_secs", "300").expect("the repair is written");
        set(&paths, "ui.theme", "dark").expect("and then the rest");

        let env_paths = Paths::new(Env::from_pairs([
            ("HOME", dir.path().display().to_string()),
            (
                "XDG_CONFIG_HOME",
                dir.path().join("config").display().to_string(),
            ),
            (
                "XDG_DATA_HOME",
                dir.path().join("data").display().to_string(),
            ),
            ("HUMANITL_HOLD__TIMEOUT_SECS", "0".to_owned()),
        ]));
        set(&env_paths, "ui.theme", "light").expect("an old error from the environment");
        let text = std::fs::read_to_string(paths.config_path()).unwrap();
        assert!(text.contains("theme = \"light\""), "{text}");
    }

    /// Pfade wie [`paths_in`], dazu Variablen der Umgebung.
    fn paths_with_env(dir: &Path, vars: &[(&str, &str)]) -> Paths {
        let mut pairs = vec![
            ("HOME".to_owned(), dir.display().to_string()),
            (
                "XDG_CONFIG_HOME".to_owned(),
                dir.join("config").display().to_string(),
            ),
            (
                "XDG_DATA_HOME".to_owned(),
                dir.join("data").display().to_string(),
            ),
        ];
        pairs.extend(
            vars.iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
        );
        Paths::new(Env::from_pairs(pairs))
    }

    /// HUM-562, Delta: `SetConfig` sieht alle Befunde wie `config set`, nicht
    /// nur den ersten, und jeden Schlüssel eines Paars.
    #[test]
    fn set_config_sees_every_finding_and_every_key_of_a_pair() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("config/humanitl")).unwrap();
        let config = dir.path().join("config/humanitl/config.toml");

        // Ein Schlüssel, den das Schema nicht kennt: ein Befund ohne
        // Schlüssel, der den Start verhindert.
        let unknown = "[hold]\ntimeout_secz = 5\n";
        std::fs::write(&config, unknown).unwrap();
        let refused = set(&paths_in(dir.path()), "ui.theme", "dark").expect_err("unknown key");
        assert_eq!(refused.code.as_str(), "CONFIG_002", "{}", refused.why);
        assert_eq!(std::fs::read_to_string(&config).unwrap(), unknown);

        // Der erste Befund kommt aus der Umgebung, ein späterer steht in der
        // Datei: Der spätere sperrt.
        let later = "[resolver]\ncache_ttl_secs = 999999999\n";
        std::fs::write(&config, later).unwrap();
        let env = paths_with_env(dir.path(), &[("HUMANITL_HOLD__TIMEOUT_SECS", "0")]);
        let refused = set(&env, "ui.theme", "dark").expect_err("a later finding in the file");
        assert_eq!(refused.code.as_str(), "CONFIG_003", "{}", refused.why);
        assert!(
            refused.why.contains("resolver.cache_ttl_secs"),
            "{}",
            refused.why
        );
        assert_eq!(std::fs::read_to_string(&config).unwrap(), later);

        // Ein Paar: Die Höchstgrenze kommt aus der Umgebung, die Obergrenze
        // eines Bodys steht in der Datei. Ohne sie verschwände der Befund.
        let pair = "[limits]\nhold_body_cap_bytes = 67108864\n";
        std::fs::write(&config, pair).unwrap();
        let env = paths_with_env(
            dir.path(),
            &[("HUMANITL_LIMITS__HOLD_MAX_BYTES", "50331648")],
        );
        let refused = set(&env, "ui.theme", "dark").expect_err("the cap in the file");
        assert_eq!(refused.code.as_str(), "CONFIG_003", "{}", refused.why);
        assert!(
            refused.why.contains("limits.hold_body_cap_bytes"),
            "{}",
            refused.why
        );
        assert_eq!(std::fs::read_to_string(&config).unwrap(), pair);
    }

    /// Geschrieben wird der aufgelöste Ordner, nicht der Verweis (Review
    /// HUM-293): Zeigt der Verweis später woandershin, bleibt das Projekt das
    /// geprüfte.
    #[test]
    fn a_linked_folder_is_stored_as_its_target() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let target = dir.path().join("projects/thesis");
        std::fs::create_dir_all(&target).unwrap();
        let link = dir.path().join("thesis-link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        set(&paths, "sandbox.work_dir", &link.display().to_string()).expect("a project");
        let values: serde_json::Value =
            serde_json::from_str(&snapshot(&paths).values_json).unwrap();
        assert_eq!(
            values["sandbox"]["work_dir"],
            target.canonicalize().unwrap().display().to_string()
        );
    }

    /// Ein Schlüssel außerhalb des Formulars bleibt `CONFIG_014`, auch der
    /// Verweis auf den Zugangsschlüssel: Den schreibt nur `LlmKey`.
    #[test]
    fn a_key_outside_the_form_is_config_014() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        for key in [
            "llm.api_key_ref",
            "sandbox.profile",
            "agent.command",
            "audit.anchor_every",
        ] {
            let refused = set(&paths, key, "x").expect_err(key);
            assert_eq!(refused.code, CONFIG_014, "{key}");
        }
        assert!(!paths.config_path().exists());
    }

    /// GitHub #131: Jede sichtbare Zeile, die über `SetConfig` schreibt,
    /// nimmt der Daemon auch an. `agents.<id>.inference` stand im Katalog und
    /// in der geführten Einrichtung, `is_form_key` kannte es nicht; die Tests
    /// der App liefen gegen einen Fake, der jeden Schlüssel nimmt.
    #[test]
    fn every_visible_row_that_writes_through_set_config_is_admitted() {
        use humanitl_config::catalog::{Client, Control};
        for macos in [false, true] {
            let built = named_agents(
                catalog::catalog_for(Language::En, macos),
                &AdapterRegistry::builtin(),
            );
            for entry in built.entries {
                let writes = matches!(
                    entry.control,
                    Control::Switch
                        | Control::Choice
                        | Control::Text
                        | Control::Number
                        | Control::Path
                );
                // Die Zeile der Backends ist eine besondere, schreibt aber
                // über `SetConfig` (Review #131).
                let writes = writes || entry.id == "sandbox.backend";
                if !writes || entry.client != Client::All {
                    continue;
                }
                assert!(
                    is_form_key(&entry.id) || entry.id.starts_with(SANDBOX_ENV_PREFIX),
                    "{} is a visible row, but SetConfig refuses it",
                    entry.id
                );
            }
        }
    }

    /// GitHub #199, review: an option the adapter does not declare and a
    /// value outside the declared ones are refused and never written; the
    /// declared option is written. Mutation proof: `check_declared_option`
    /// that passes undeclared names writes the typo and turns this red.
    #[test]
    fn an_undeclared_option_is_refused_before_it_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        for (key, value) in [
            ("agents.pi.options.web_acess", "off"),
            ("agents.pi.options.web_access", "of"),
        ] {
            let refused = set(&paths, key, value).unwrap_err();
            assert_eq!(refused.code, CONFIG_003, "{key}");
            assert!(!paths.config_path().exists(), "{key} was written");
        }
        set(&paths, "agents.pi.options.web_access", "off").unwrap();
        let written = std::fs::read_to_string(paths.config_path()).unwrap();
        assert!(written.contains("web_access = \"off\""), "{written}");
    }

    /// GitHub #131: Die eigenen Provider eines Agenten an- und abschalten.
    #[test]
    fn the_inference_of_an_agent_is_written_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        set(&paths, "agents.opencode.inference", "own").unwrap();
        let written = std::fs::read_to_string(paths.config_path()).unwrap();
        let table: toml::Table = written.parse().unwrap();
        assert_eq!(
            table["agents"]["opencode"]["inference"].as_str(),
            Some("own"),
            "{written}"
        );
        set(&paths, "agents.opencode.inference", "model-server").unwrap();
        let table: toml::Table = std::fs::read_to_string(paths.config_path())
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(
            table["agents"]["opencode"]["inference"].as_str(),
            Some("model-server")
        );
        let refused = set(&paths, "agents.opencode.inference", "cloud").unwrap_err();
        assert_eq!(refused.code, CONFIG_003);
        assert!(!is_form_key("agents.unknown.inference"));
    }

    /// GitHub #197: Der Katalog, den `GetConfig` ausliefert, nennt in der
    /// Auswahl von `agent.adapter` je Adapter des Registers dessen
    /// Produktnamen, nicht die Kennung. Ohne [`named_agents`] stünde dort die
    /// Kennung, denn die Sprachdateien nennen keinen Agenten.
    #[test]
    fn the_served_catalog_names_each_agent_by_its_product_name() {
        let wanted: Vec<(String, String)> = AdapterRegistry::builtin()
            .descriptors()
            .map(|descriptor| {
                (
                    descriptor.id().to_owned(),
                    descriptor.display_name().to_owned(),
                )
            })
            .collect();
        assert!(!wanted.is_empty());
        // Ohne einen Produktnamen, der von seiner Kennung abweicht, fiele
        // ein fehlendes `named_agents` nicht auf (`pi` heißt wie seine
        // Kennung).
        assert!(
            wanted.iter().any(|(id, name)| id != name),
            "every product name equals its id: {wanted:?}"
        );
        for language in ["en", "de"] {
            let served = catalog_for(
                &v1::ConfigSnapshot::default(),
                language,
                &CatalogScope::default(),
            );
            let entry = served
                .entries
                .iter()
                .find(|entry| entry.id == catalog::AGENT_ADAPTER_ENTRY)
                .expect("agent.adapter is in the catalog");
            let choices: Vec<(String, String)> = entry
                .choices
                .iter()
                .map(|choice| (choice.value.clone(), choice.title.clone()))
                .collect();
            assert_eq!(choices, wanted, "{language}");
        }
    }
}
