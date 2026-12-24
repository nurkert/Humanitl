//! `LlmServers`: die gespeicherten Modellserver (HUM-289).
//!
//! Sechs Operationen über `[llm.servers.<name>]` in `config.toml`: auflisten,
//! anlegen, umbenennen, entfernen, aktivieren und, seit HUM-405, Endpunkt
//! und Modelle eines Servers ändern, ohne ihn zum Standard zu machen. Dazu
//! zwei, die `config.toml` nicht berühren: einem Profil der Sitzung oder
//! einem Projekt einen Server zuordnen, und die Wahl eines Projekts für
//! seinen Ordner bestätigen ([`humanitl_config::assign`]). Was sich an der Datei ändert,
//! rechnet [`humanitl_config::servers`] aus; geschrieben wird in einem Zug
//! über [`humanitl_config::edit::edit_with`], mit derselben Gegenprobe wie
//! bei `SetConfig` (die Nebendatei muss laden, wie der nächste Start lädt).
//!
//! Keine Antwort trägt einen Schlüssel, nur den Verweis darauf. Den
//! Schlüssel eines Servers setzt `LlmKey` mit dessen Namen
//! ([`crate::llm_key`]). Beim Entfernen löscht der Dienst auf Wunsch den
//! Eintrag im Schlüsselbund, und zwar erst, nachdem die Datei geschrieben ist:
//! Scheitert das Schreiben, bleibt der Server samt Schlüssel, wie er war;
//! scheitert das Löschen, ist der Server weg und die Antwort sagt, welcher
//! Eintrag stehen blieb.
//!
//! Ein Wechsel des aktiven Servers gilt ab der nächsten Sitzung: Jeder Start
//! löst die Konfiguration neu auf (HUM-277), eine laufende Sitzung behält,
//! womit sie gestartet ist.

use humanitl_config::Paths;
use humanitl_config::edit::Edit;
use humanitl_config::secret::{KeyRef, KeyStore};
use humanitl_config::servers::{self, ServerList};
use humanitl_core::diagnostics::codes::{CONFIG_001, CONFIG_021};
use humanitl_core::{Diagnostic, FixAction, Severity};

use crate::{convert, v1};

/// Was ein Auftrag an der Datei ändert und was danach zu tun bleibt.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// Die Änderungen für [`humanitl_config::edit::edit_with`].
    pub edits: Vec<Edit>,
    /// Der Schlüssel, der nach dem Schreiben gelöscht werden soll: beim
    /// Entfernen mit `delete_key` und beim Bearbeiten, das die Herkunft des
    /// Endpunkts ändert, und nur, wenn kein anderer Server ihn trägt.
    pub delete_key: Option<KeyRef>,
    /// Die Servernamen, deren Bestätigungen in Projekten nach dem Schreiben
    /// wegfallen (HUM-405): Ein Name, der danach einen anderen Server meint,
    /// erbt keine Bestätigung.
    pub forget: Vec<String>,
}

/// Rechnet aus, was ein Auftrag an der Tabelle `table` ändert.
///
/// Der Fake nimmt denselben Weg über seiner Tabelle im Speicher; so lehnen
/// beide Dienste denselben Auftrag mit demselben Befund ab.
///
/// # Errors
///
/// `CONFIG_021` ohne Operation und für alles, was
/// [`humanitl_config::servers`] ablehnt; `CONFIG_003` für einen Endpunkt, der
/// keiner ist.
pub fn plan(table: &toml::Table, request: &v1::LlmServersRequest) -> Result<Planned, Diagnostic> {
    use v1::llm_servers_request::Op;

    let plain = |edits| Planned {
        edits,
        delete_key: None,
        forget: Vec::new(),
    };
    match &request.op {
        Some(Op::List(_)) => Ok(plain(Vec::new())),
        Some(Op::Add(add)) => servers::add(
            table,
            add.name.trim(),
            &add.endpoint,
            &add.models,
            add.activate,
            add.local,
        )
        .map(|edits| Planned {
            forget: vec![add.name.trim().to_owned()],
            ..plain(edits)
        }),
        Some(Op::Rename(rename)) => {
            servers::rename(table, rename.name.trim(), rename.new_name.trim()).map(|edits| {
                Planned {
                    forget: vec![
                        rename.name.trim().to_owned(),
                        rename.new_name.trim().to_owned(),
                    ],
                    ..plain(edits)
                }
            })
        }
        Some(Op::Remove(remove)) => {
            let replacement = remove.replacement.trim();
            let removal = servers::remove(
                table,
                remove.name.trim(),
                (!replacement.is_empty()).then_some(replacement),
            )?;
            Ok(Planned {
                edits: removal.edits,
                delete_key: removal.orphaned_key.filter(|_| remove.delete_key),
                forget: vec![remove.name.trim().to_owned()],
            })
        }
        Some(Op::Activate(activate)) => servers::activate(table, activate.name.trim()).map(plain),
        Some(Op::Edit(edit)) => {
            let edited = servers::edit(
                table,
                edit.name.trim(),
                edit.endpoint.as_deref(),
                edit.models.as_ref().map(|models| models.names.as_slice()),
                edit.local,
            )?;
            // Eine neue Herkunft: Der Schlüssel der alten Adresse geht mit
            // (HUM-405, Review), und eine Bestätigung galt der alten.
            Ok(Planned {
                edits: edited.edits,
                delete_key: edited.orphaned_key,
                forget: if edited.origin_changed {
                    vec![edit.name.trim().to_owned()]
                } else {
                    Vec::new()
                },
            })
        }
        // Zuordnung und Bestätigung ändern `config.toml` nicht; sie prüfen
        // nur den Namen gegen die gespeicherten Server (HUM-405).
        Some(Op::Assign(assign)) => {
            let server = assign.server.trim();
            if !server.is_empty() {
                servers::require_saved(table, server)?;
            }
            target(assign)?;
            Ok(plain(Vec::new()))
        }
        Some(Op::ConfirmProject(confirm)) => {
            servers::require_saved(table, confirm.server.trim())?;
            Ok(plain(Vec::new()))
        }
        None => Err(Diagnostic::builder(CONFIG_021, Severity::Error)
            .why(
                "LlmServers changed nothing: the request names no operation (list, add, rename, \
                 remove, activate, edit, assign or confirm_project)"
                    .to_owned(),
            )
            .build()),
    }
}

/// Wem eine Zuordnung gilt (HUM-405).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target<'a> {
    /// Einem Profil der Sitzung, mit seinem Namen.
    Profile(&'a str),
    /// Einem Projektordner.
    Project(&'a std::path::Path),
}

/// Das Ziel einer Zuordnung.
///
/// # Errors
///
/// `CONFIG_021`, wenn die Zuordnung weder ein Profil noch einen
/// Projektordner nennt.
pub fn target(assign: &v1::llm_servers_request::Assign) -> Result<Target<'_>, Diagnostic> {
    use v1::llm_servers_request::assign::Target as Wire;
    match &assign.target {
        Some(Wire::Profile(name)) if !name.trim().is_empty() => Ok(Target::Profile(name.trim())),
        Some(Wire::ProjectDir(dir)) if !dir.trim().is_empty() => {
            Ok(Target::Project(std::path::Path::new(dir.trim())))
        }
        _ => Err(Diagnostic::builder(CONFIG_021, Severity::Error)
            .why(
                "the assignment names neither a profile nor a project folder; nothing \
                 was assigned"
                    .to_owned(),
            )
            .fix(FixAction::CopyCommand(
                "humanitl llm server assign NAME --profile PROFILE".to_owned(),
            ))
            .build()),
    }
}

/// Wie ein Auftrag erfährt, ob gerade eine Sitzung die Sandbox hält.
///
/// Der Dienst gibt eine Funktion, die die übergebene Arbeit nur ausführt,
/// solange keine Sitzung läuft oder startet, und dabei jeden neuen Start
/// zurückhält (`SandboxService::while_idle`); sie sagt `false`, wenn sie
/// nicht ausgeführt hat. Ohne Sandbox und in Tests führt sie immer aus.
pub type IdleGate<'a> = &'a (dyn Fn(&mut dyn FnMut()) -> bool + Sync);

/// Führt immer aus: für einen Dienst ohne Sandbox.
pub fn always_idle(work: &mut dyn FnMut()) -> bool {
    work();
    true
}

/// Die beiden Schranken eines Auftrags (HUM-289, Review).
#[derive(Clone, Copy)]
pub struct Gates<'a> {
    /// Keine Sitzung läuft und kein Start hält seinen Anspruch: für das
    /// Entfernen des aktiven Servers.
    pub idle: IdleGate<'a>,
    /// Kein Start hält seinen Anspruch: für jedes Aktivieren und jedes
    /// Entfernen mit `delete_key`. Ein Start, der seine Konfiguration schon
    /// aufgelöst, den Schlüssel aber noch nicht geholt hat, fände sonst einen
    /// anderen Server aktiv oder seinen Schlüssel gelöscht. Eine laufende
    /// Sitzung hält ihren Schlüssel schon als Datei; für sie gilt ein
    /// Wechsel ab der nächsten.
    pub no_start: IdleGate<'a>,
}

/// Beide Schranken offen: für einen Dienst ohne Sandbox und für Tests.
pub const OPEN: Gates<'static> = Gates {
    idle: &always_idle,
    no_start: &always_idle,
};

/// Beantwortet einen Auftrag an `LlmServers`.
///
/// Blockiert: Es liest und schreibt `config.toml` und startet zum Löschen
/// eines Schlüssels das Werkzeug des Schlüsselbunds. Der Dienst ruft es in
/// [`tokio::task::spawn_blocking`].
///
/// Bis auf `List` steht der ganze Ablauf unter [`servers::lock`]: das Lesen des Stands, das
/// Schreiben und das Löschen des Schlüssels, damit kein `LlmKey` dazwischen
/// einen Schlüssel an einen Eintrag hängt, der gerade geht. Hinter der
/// Schranke steht davon nur das Schreiben: Das Löschen wartet womöglich
/// minutenlang auf ein Fenster des Schlüsselbunds, und die Schranke hält
/// solange jeden Start und jeden Stand auf (GitHub #334). Den aktiven
/// Server entfernt er nur über `idle`, also nie, während eine Sitzung ihn
/// benutzt oder ein Start ihn gleich auflöst: Sitzungen benutzen nur den
/// aktiven Server.
///
/// # Errors
///
/// Wie [`plan`], dazu `CONFIG_001` für eine `config.toml`, die sich nicht
/// lesen lässt, `CONFIG_021`, wenn der aktive Server entfernt werden soll,
/// während eine Sitzung läuft, und die Befunde von
/// [`humanitl_config::edit::edit_with`], wenn die Datei nicht geschrieben
/// wurde.
pub fn answer(
    paths: &Paths,
    keys: &KeyStore,
    gates: &Gates<'_>,
    request: &v1::LlmServersRequest,
) -> Result<v1::LlmServerList, Diagnostic> {
    use v1::llm_servers_request::Op;

    // Die Liste ändert nichts, und `config.toml` wird im Ganzen ersetzt: Sie
    // wartet nicht hinter einem Schlüssel, der gerade abgelegt wird und dabei
    // auf ein Fenster des Schlüsselbunds wartet (GitHub #334).
    if matches!(request.op, Some(Op::List(_))) {
        return Ok(listing(
            &servers::list(&read_table(paths)?),
            &humanitl_config::profile_servers(paths),
            &uses_of(paths),
            Vec::new(),
        ));
    }
    // Entschieden wird unter der Sperre, am Stand, den der Auftrag ändert.
    let _order = servers::lock(paths)?;
    // Mit `llm.cloud = "block"` kein Server außerhalb (GitHub #113), vor
    // jedem anderen Weg, auch vor Zuordnung und Bestätigung.
    if let Some(by) = cloud_lock(paths) {
        refuse_outside(&read_table(paths)?, request, &by)?;
    }
    let (gate, why): (Option<IdleGate<'_>>, &str) = match &request.op {
        Some(Op::Remove(remove))
            if servers::active_name(&read_table(paths)?).as_deref() == Some(remove.name.trim()) =>
        {
            (
                Some(gates.idle),
                "the active server is in use by a running or starting session, and sessions use \
                 only the active server; remove it once the session has ended, or make another \
                 one active first",
            )
        }
        Some(Op::Remove(remove)) if remove.delete_key => (
            Some(gates.no_start),
            "a session is starting, and its key must not go away under it; try again once it \
             runs",
        ),
        Some(Op::Activate(_)) => (
            Some(gates.no_start),
            "a session is starting with the active server; switch once it runs, the switch then \
             applies to the next session",
        ),
        Some(Op::Edit(_)) => (
            Some(gates.no_start),
            "a session is starting and resolves its server now; change the server once it runs, \
             the change then applies to the next session",
        ),
        Some(Op::Assign(assign)) => return assign_and_list(paths, assign),
        Some(Op::ConfirmProject(confirm)) => return confirm_and_list(paths, confirm),
        _ => (None, ""),
    };
    let Some(gate) = gate else {
        return delete_unused(paths, keys, change(paths, request)?);
    };
    let mut outcome = None;
    let ran = gate(&mut || outcome = Some(change(paths, request)));
    match outcome {
        Some(outcome) if ran => delete_unused(paths, keys, outcome?),
        _ => Err(Diagnostic::builder(CONFIG_021, Severity::Error)
            .why(format!("the model servers were not changed: {why}"))
            .fix(FixAction::CopyCommand("humanitl llm server ls".to_owned()))
            .build()),
    }
}

/// Die Ebene, die `llm.cloud = "block"` gesetzt hat, wie der Daemon die
/// Konfiguration ohne Projekt jetzt liest (GitHub #113); `None` ohne Sperre.
///
/// Lässt sich die Konfiguration nicht laden, gilt, was `config.toml` selbst
/// sagt: Eine Datei, die gerade nicht lädt, hebt die Sperre nicht auf.
///
/// Ohne Projekt: Eine Sperre, die nur ein Projekt setzt, sieht diese Prüfung
/// nicht. Das öffnet nichts, denn der Start im Projekt verweigert einen
/// Server außerhalb dann mit `LLM_014`.
fn cloud_lock(paths: &Paths) -> Option<humanitl_config::Origin> {
    match humanitl_config::resolve(
        &humanitl_config::ProfileSelection::default(),
        None,
        paths.env(),
        &[],
    ) {
        Ok(resolved) => humanitl_config::inference::lock_of(&resolved),
        Err(_) => read_table(paths)
            .ok()
            .and_then(|table| {
                table
                    .get("llm")
                    .and_then(toml::Value::as_table)
                    .and_then(|llm| llm.get("cloud"))
                    .and_then(toml::Value::as_str)
                    .map(ToOwned::to_owned)
            })
            .filter(|value| value == humanitl_config::LlmCloud::Block.as_str())
            .map(|_| humanitl_config::Origin::Global),
    }
}

/// `LLM_014`, wenn der Auftrag einen Server außerhalb dieses Rechners
/// anlegen, auf einen solchen Endpunkt ändern oder einen solchen wählen
/// würde (GitHub #113): anlegen (`humanitl llm server add`), zum Standard
/// machen (`use`), einem Projekt oder Profil zuordnen, eine Wahl bestätigen.
/// Umbenennen, Entfernen und Auflisten bringen keine Inferenz hinaus.
///
/// Lokal ist, was auch beim Start lokal ist
/// ([`humanitl_config::servers::endpoint_outside`]).
///
/// # Errors
///
/// `LLM_014` mit dem Server, seinem Anbieter und der Ebene der Sperre.
pub fn refuse_outside(
    table: &toml::Table,
    request: &v1::LlmServersRequest,
    by: &humanitl_config::Origin,
) -> Result<(), Diagnostic> {
    use v1::llm_servers_request::Op;

    let (name, provider) = match &request.op {
        Some(Op::Add(add)) => (
            add.name.trim(),
            servers::endpoint_outside(add.endpoint.trim(), add.local),
        ),
        // Ein Auftrag, der nur die Markierung herausnimmt, wählt nichts; die
        // Sperre greift beim nächsten Wählen oder Start (GitHub #115).
        Some(Op::Edit(edit)) => (
            edit.name.trim(),
            edit.endpoint.as_deref().and_then(|endpoint| {
                servers::edited_outside(table, edit.name.trim(), Some(endpoint), edit.local)
            }),
        ),
        Some(Op::Activate(activate)) => (
            activate.name.trim(),
            servers::saved_outside(table, activate.name.trim()),
        ),
        Some(Op::Assign(assign)) => (
            assign.server.trim(),
            servers::saved_outside(table, assign.server.trim()),
        ),
        Some(Op::ConfirmProject(confirm)) => (
            confirm.server.trim(),
            servers::saved_outside(table, confirm.server.trim()),
        ),
        Some(Op::List(_) | Op::Rename(_) | Op::Remove(_)) | None => return Ok(()),
    };
    let Some(provider) = provider else {
        return Ok(());
    };
    let mut refused = humanitl_config::inference::locked(
        &format!("The model server {name} would send the inference to"),
        &provider,
        by,
    );
    refused.fix = Some(FixAction::CopyCommand("humanitl llm server ls".to_owned()));
    Err(refused)
}

/// Schreibt einen Auftrag und nennt den Schlüssel, der danach gelöscht
/// werden soll ([`delete_unused`]); unter [`servers::lock`]. Fragt nie den
/// Schlüsselbund.
fn change(paths: &Paths, request: &v1::LlmServersRequest) -> Result<Option<KeyRef>, Diagnostic> {
    let file = paths.config_path();
    // Bestätigungen fallen vor dem Schreiben weg, nicht danach: Scheitert
    // das, ändert sich nichts; scheitert danach das Schreiben, fragt der
    // nächste Start nur einmal mehr. Umgekehrt erbte ein umbenannter Server
    // eine Bestätigung, wenn das Löschen nach dem Schreiben scheiterte
    // (HUM-405, Review).
    let forget = plan(&read_table(paths)?, request)?.forget;
    if !forget.is_empty() {
        humanitl_config::assign::forget(paths, &forget)?;
    }
    let mut delete_key = None;
    humanitl_config::edit::edit_with(
        &file,
        |old| {
            let planned = plan(old, request)?;
            delete_key = planned.delete_key;
            Ok(planned.edits)
        },
        |candidate| crate::config_rpc::probe(paths, &file, candidate, servers::SERVERS),
    )?;
    Ok(delete_key)
}

/// Löscht den Schlüssel `delete_key` eines entfernten oder umgezogenen
/// Servers, wenn ihn niemand sonst trägt, und antwortet mit der Liste; unter
/// [`servers::lock`] und nie hinter einer Schranke: Es wartet womöglich auf
/// ein Fenster des Schlüsselbunds. Ein Start, der jetzt beginnt, liest die
/// geschriebene Datei und kennt den Verweis nicht mehr.
fn delete_unused(
    paths: &Paths,
    keys: &KeyStore,
    delete_key: Option<KeyRef>,
) -> Result<v1::LlmServerList, Diagnostic> {
    let table = read_table(paths)?;
    let mut notes = Vec::new();
    // Noch einmal am geschriebenen Stand: Trägt inzwischen ein anderer
    // Eintrag denselben Verweis, bleibt der Schlüssel.
    if let Some(key_ref) =
        delete_key.filter(|key_ref| !servers::shared_by_other(&table, key_ref, ""))
    {
        // Der Server ist schon weg; der Schlüssel oder ein früherer Eintrag
        // desselben Namens blieb. Das ist kein Fehlschlag des Auftrags, aber
        // der Mensch soll wissen, was liegt.
        let left = match keys.clear(&key_ref) {
            Ok(()) => keys.clear_leftover(&key_ref),
            Err(mut left) => {
                left.severity = Severity::Warning;
                left.fix = keys.manual_clear(&key_ref);
                Some(left)
            }
        };
        notes.extend(left.iter().map(convert::diagnostic_to_proto));
    }
    Ok(listing(
        &servers::list(&table),
        &humanitl_config::profile_servers(paths),
        &uses_of(paths),
        notes,
    ))
}

/// Schreibt eine Zuordnung in die Profildatei oder das Projekt-Profil und
/// antwortet mit der Liste danach (HUM-405); unter [`servers::lock`].
///
/// Die Zuordnung eines Projekts zu einem Server über den Daemon ist die Wahl
/// des Menschen und gilt für diesen Ordner zugleich als bestätigt
/// ([`humanitl_config::assign::confirm`]).
fn assign_and_list(
    paths: &Paths,
    assign: &v1::llm_servers_request::Assign,
) -> Result<v1::LlmServerList, Diagnostic> {
    let table = read_table(paths)?;
    plan(
        &table,
        &v1::LlmServersRequest {
            op: Some(v1::llm_servers_request::Op::Assign(assign.clone())),
        },
    )?;
    let server = Some(assign.server.trim()).filter(|server| !server.is_empty());
    match target(assign)? {
        Target::Profile(name) => humanitl_config::assign::assign_profile(paths, name, server)?,
        Target::Project(dir) => {
            let dir = humanitl_config::assign::assign_project(dir, server)?;
            if let Some(server) = server {
                humanitl_config::assign::confirm(paths, &dir, server)?;
            }
        }
    }
    Ok(listing(
        &servers::list(&table),
        &humanitl_config::profile_servers(paths),
        &uses_of(paths),
        Vec::new(),
    ))
}

/// Merkt die Bestätigung der Wahl eines Projekts und antwortet mit der
/// Liste (HUM-405); unter [`servers::lock`].
fn confirm_and_list(
    paths: &Paths,
    confirm: &v1::llm_servers_request::ConfirmProject,
) -> Result<v1::LlmServerList, Diagnostic> {
    let table = read_table(paths)?;
    servers::require_saved(&table, confirm.server.trim())?;
    humanitl_config::assign::confirm(
        paths,
        std::path::Path::new(confirm.project_dir.trim()),
        confirm.server.trim(),
    )?;
    Ok(listing(
        &servers::list(&table),
        &humanitl_config::profile_servers(paths),
        &uses_of(paths),
        Vec::new(),
    ))
}

/// Wer welchen Server nutzt, für die Antwort (HUM-405).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Users {
    /// Jedes Profil der Sitzung außer `default`.
    pub profiles: Vec<humanitl_config::assign::ProfileUse>,
    /// Der Projektordner der Konfiguration, wenn es einen gibt.
    pub project: Option<humanitl_config::assign::ProjectUse>,
}

/// Wer welchen Server nutzt, von der Platte gelesen.
fn uses_of(paths: &Paths) -> Users {
    Users {
        profiles: humanitl_config::assign::profile_uses(paths),
        project: humanitl_config::assign::project_use(paths),
    }
}

/// Die Antwort aus einer Liste.
///
/// `uses` nennt je Server die Profile, die ihn mit `llm.server` wählen
/// (HUM-400, [`humanitl_config::profile_servers`]).
#[must_use]
pub fn listing(
    list: &ServerList,
    uses: &std::collections::BTreeMap<String, Vec<String>>,
    who: &Users,
    diagnostics: Vec<v1::Diagnostic>,
) -> v1::LlmServerList {
    v1::LlmServerList {
        servers: list
            .servers
            .iter()
            .map(|entry| v1::LlmServer {
                name: entry.name.clone(),
                endpoint: entry.endpoint.clone().unwrap_or_default(),
                models: entry.models.clone(),
                key_ref: entry.api_key_ref.clone().unwrap_or_default(),
                active: list.active.as_deref() == Some(entry.name.as_str()),
                profiles: uses.get(&entry.name).cloned().unwrap_or_default(),
                local: entry.local,
            })
            .collect(),
        active: list.active.clone().unwrap_or_default(),
        implicit: list.implicit,
        diagnostics,
        project: who.project.as_ref().map(|project| v1::LlmProjectUse {
            dir: project.dir.display().to_string(),
            server: project.server.clone().unwrap_or_default(),
            confirmed: project.confirmed,
            effective_server: project.effective.clone().unwrap_or_default(),
            via_profile: project.via_profile.clone().unwrap_or_default(),
        }),
        profiles: who
            .profiles
            .iter()
            .map(|profile| v1::LlmProfileUse {
                name: profile.name.clone(),
                server: profile.server.clone().unwrap_or_default(),
                builtin: profile.builtin,
                description: profile.description.clone().unwrap_or_default(),
            })
            .collect(),
    }
}

/// `config.toml` als Tabelle; eine fehlende Datei ist leer.
///
/// # Errors
///
/// `CONFIG_001`, wenn die Datei da ist und sich nicht lesen oder nicht als
/// TOML lesen lässt.
pub fn read_table(paths: &Paths) -> Result<toml::Table, Diagnostic> {
    let file = paths.config_path();
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(toml::Table::new()),
        Err(error) => {
            return Err(Diagnostic::builder(CONFIG_001, Severity::Error)
                .why(format!("cannot read {}: {error}", file.display()))
                .build());
        }
    };
    text.trim_start_matches('\u{feff}')
        .parse()
        .map_err(|error: toml::de::Error| {
            Diagnostic::builder(CONFIG_001, Severity::Error)
                .why(format!("{} is not valid TOML: {error}", file.display()))
                .build()
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::Path;

    use humanitl_config::Env;

    use super::*;

    fn paths_in(dir: &Path) -> Paths {
        Paths::new(Env::from_pairs([
            ("HOME", dir.display().to_string()),
            ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
            ("XDG_DATA_HOME", dir.join("data").display().to_string()),
        ]))
    }

    fn op(op: v1::llm_servers_request::Op) -> v1::LlmServersRequest {
        v1::LlmServersRequest { op: Some(op) }
    }

    fn add(name: &str, endpoint: &str) -> v1::LlmServersRequest {
        op(v1::llm_servers_request::Op::Add(
            v1::llm_servers_request::Add {
                name: name.to_owned(),
                endpoint: endpoint.to_owned(),
                models: vec!["m".to_owned()],
                activate: false,
                local: false,
            },
        ))
    }

    fn write_config(paths: &Paths, text: &str) {
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(paths.config_path(), text).unwrap();
    }

    /// Mit `llm.cloud = "block"` (GitHub #113) lehnen Anlegen, Bearbeiten,
    /// Wählen, Zuordnen und Bestätigen einen Server außerhalb mit `LLM_014`
    /// ab, und `config.toml` bleibt, wie sie war; ein lokaler Server und
    /// Umbenennen gehen wie ohne Sperre.
    ///
    /// Mutationsbeweis: Ohne den Aufruf von `refuse_outside` in [`answer`]
    /// legte das erste `add` den Server an, und der Test wird rot.
    #[test]
    fn the_cloud_lock_refuses_a_server_outside() {
        use v1::llm_servers_request::{Activate, Assign, ConfirmProject, Edit, Rename, assign};

        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        let config = "[llm]\ncloud = \"block\"\nactive = \"home\"\n\n\
                      [llm.servers.home]\nendpoint = \"http://192.168.1.20:11434\"\n\n\
                      [llm.servers.lan]\nendpoint = \"http://models.home.arpa:11434\"\n\n\
                      [llm.servers.cloud]\nendpoint = \"https://api.example.com/v1\"\n";
        write_config(&paths, config);
        let refused = |request: &v1::LlmServersRequest| {
            let found = answer(&paths, &keys, &OPEN, request).unwrap_err();
            assert_eq!(found.code.as_str(), "LLM_014", "{request:?}: {found:?}");
            assert!(found.why.contains("config.toml"), "{}", found.why);
            assert_eq!(
                std::fs::read_to_string(paths.config_path()).unwrap(),
                config,
                "nothing written"
            );
        };
        refused(&add("openai", "https://api.openai.com/v1"));
        refused(&op(v1::llm_servers_request::Op::Activate(Activate {
            name: "cloud".to_owned(),
        })));
        refused(&op(v1::llm_servers_request::Op::Edit(Edit {
            name: "home".to_owned(),
            endpoint: Some("https://api.openai.com/v1".to_owned()),
            models: None,
            local: None,
        })));
        refused(&op(v1::llm_servers_request::Op::Assign(Assign {
            server: "cloud".to_owned(),
            target: Some(assign::Target::Profile("work".to_owned())),
        })));
        refused(&op(v1::llm_servers_request::Op::ConfirmProject(
            ConfirmProject {
                server: "cloud".to_owned(),
                ..ConfirmProject::default()
            },
        )));

        // Lokal geht es wie ohne Sperre.
        answer(&paths, &keys, &OPEN, &add("lab", "http://lab.lan:11434")).expect("local");
        answer(
            &paths,
            &keys,
            &OPEN,
            &op(v1::llm_servers_request::Op::Activate(Activate {
                name: "lan".to_owned(),
            })),
        )
        .expect("a name of the own network");
        answer(
            &paths,
            &keys,
            &OPEN,
            &op(v1::llm_servers_request::Op::Rename(Rename {
                name: "cloud".to_owned(),
                new_name: "remote".to_owned(),
            })),
        )
        .expect("a rename sends nothing anywhere");
    }

    /// Ein Server im eigenen Netz, dessen Name öffentlich aussieht, lässt
    /// sich unter `llm.cloud = "block"` markieren, wählen und starten
    /// (GitHub #115); ohne die Markierung ist er außerhalb.
    ///
    /// Mutationsbeweis: Lehnt `check_entry_shape` `local` wieder mit
    /// `CONFIG_002` ab, schreibt das markierte `add` nichts (die Gegenprobe
    /// lädt nicht), und der Test wird rot.
    #[test]
    fn a_marked_server_is_local_under_the_cloud_lock() {
        use v1::llm_servers_request::{Activate, Add, Edit, Op};

        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        write_config(
            &paths,
            "[llm]\ncloud = \"block\"\nactive = \"home\"\n\n\
             [llm.servers.home]\nendpoint = \"http://192.168.1.20:11434\"\n",
        );
        let run = |op: Op| {
            answer(
                &paths,
                &keys,
                &OPEN,
                &v1::LlmServersRequest { op: Some(op) },
            )
        };
        let mark = |local: bool| {
            Op::Edit(Edit {
                name: "office".to_owned(),
                endpoint: None,
                models: None,
                local: Some(local),
            })
        };
        let activate = || {
            Op::Activate(Activate {
                name: "office".to_owned(),
            })
        };

        let listed = run(Op::Add(Add {
            name: "office".to_owned(),
            endpoint: "https://llm.example.org/v1".to_owned(),
            models: vec!["m".to_owned()],
            activate: false,
            local: true,
        }))
        .expect("a marked server is local");
        let office = listed.servers.iter().find(|s| s.name == "office").unwrap();
        assert!(office.local);

        // Ohne Markierung ist derselbe Server außerhalb und lässt sich nicht
        // wählen; mit ihr wieder.
        let cleared = run(mark(false)).expect("clearing the mark selects nothing");
        assert!(
            !cleared
                .servers
                .iter()
                .any(|s| s.name == "office" && s.local)
        );
        assert_eq!(run(activate()).unwrap_err().code.as_str(), "LLM_014");
        run(mark(true)).expect("mark");
        run(activate()).expect("a marked server can be selected");

        // Und gestartet: Die Datei lädt, und die Sperre lässt den Start durch.
        let resolved = humanitl_config::load(&humanitl_config::Sources {
            global_toml: Some(paths.config_path()),
            ..humanitl_config::Sources::empty()
        })
        .expect("a marked server loads");
        assert_eq!(resolved.config.llm.active.as_deref(), Some("office"));
        crate::cloud::lock(&resolved).expect("a marked server starts under the lock");
    }

    /// Anlegen, aktivieren, umbenennen, entfernen: jede Antwort ist die Liste
    /// danach, und die Datei trägt sie.
    #[test]
    fn the_operations_round_trip_through_config_toml() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        write_config(
            &paths,
            "# my config\n[llm]\nendpoint = \"http://home.lan:11434/\"\napi_key_ref = \"file:llm\"\n",
        );

        let listed = answer(
            &paths,
            &keys,
            &OPEN,
            &op(v1::llm_servers_request::Op::List(
                v1::llm_servers_request::List {},
            )),
        )
        .unwrap();
        assert!(listed.implicit);
        assert_eq!(listed.active, "default");

        let added = answer(
            &paths,
            &keys,
            &OPEN,
            &add("cloud", "https://api.example.com/v1"),
        )
        .unwrap();
        assert!(!added.implicit);
        assert_eq!(added.servers.len(), 2);
        assert_eq!(added.active, "default");

        let activated = answer(
            &paths,
            &keys,
            &OPEN,
            &op(v1::llm_servers_request::Op::Activate(
                v1::llm_servers_request::Activate {
                    name: "cloud".to_owned(),
                },
            )),
        )
        .unwrap();
        assert_eq!(activated.active, "cloud");
        let text = std::fs::read_to_string(paths.config_path()).unwrap();
        assert!(text.starts_with("# my config"), "{text}");

        let resolved = humanitl_config::resolve(
            &humanitl_config::ProfileSelection::default(),
            None,
            paths.env(),
            &[],
        )
        .unwrap();
        assert_eq!(
            resolved.config.llm.endpoint.as_ref().map(url::Url::as_str),
            Some("https://api.example.com/v1")
        );
        assert_eq!(resolved.config.llm.api_key_ref, None);

        let renamed = answer(
            &paths,
            &keys,
            &OPEN,
            &op(v1::llm_servers_request::Op::Rename(
                v1::llm_servers_request::Rename {
                    name: "default".to_owned(),
                    new_name: "home".to_owned(),
                },
            )),
        )
        .unwrap();
        let home = renamed
            .servers
            .iter()
            .find(|server| server.name == "home")
            .unwrap();
        assert_eq!(home.key_ref, "file:llm");

        // Das Formular schreibt den flachen Schlüssel; der aktive Eintrag
        // bekommt denselben Wert, sonst setzte der nächste Start den alten
        // wieder ein.
        crate::config_rpc::set_expecting(
            &paths,
            "llm.endpoint",
            "https://api.example.com/v2",
            "cloud",
        )
        .expect("SetConfig writes");
        let table = read_table(&paths).unwrap();
        let list = servers::list(&table);
        let cloud = list
            .servers
            .iter()
            .find(|server| server.name == "cloud")
            .unwrap();
        assert_eq!(
            cloud.endpoint.as_deref(),
            Some("https://api.example.com/v2")
        );
    }

    /// Mit `delete_key` verschwindet der Schlüssel des entfernten Servers,
    /// ohne bleibt er; und der aktive geht nur mit Nachfolger.
    #[test]
    fn remove_deletes_the_key_only_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        let key = humanitl_config::secret::ApiKey::new("sk-0123456789abcdef").unwrap();
        keys.store_named("llm", &key).unwrap();
        write_config(
            &paths,
            "[llm]\nendpoint = \"http://home.lan:11434/\"\napi_key_ref = \"file:llm\"\n",
        );
        answer(
            &paths,
            &keys,
            &OPEN,
            &add("cloud", "https://api.example.com/v1"),
        )
        .unwrap();

        let remove = |name: &str, replacement: &str, delete_key: bool| {
            op(v1::llm_servers_request::Op::Remove(
                v1::llm_servers_request::Remove {
                    name: name.to_owned(),
                    delete_key,
                    replacement: replacement.to_owned(),
                },
            ))
        };
        let refused = answer(&paths, &keys, &OPEN, &remove("default", "", true)).unwrap_err();
        assert_eq!(refused.code, CONFIG_021);
        assert!(
            keys.file_path("llm").exists(),
            "a refused removal deleted the key"
        );

        let after = answer(&paths, &keys, &OPEN, &remove("default", "cloud", true)).unwrap();
        assert_eq!(after.active, "cloud");
        assert!(
            !keys.file_path("llm").exists(),
            "the key of the removed server stayed"
        );
    }

    /// Mit dem Schlüssel eines entfernten Servers nennt die Antwort den
    /// früheren Eintrag, der im gesperrten Schlüsselbund bleibt
    /// (GitHub #334).
    ///
    /// Mutationsbeweis: `Ok(()) => None` statt `clear_leftover` sagt nichts.
    #[test]
    fn a_removed_server_names_an_entry_left_in_a_locked_keyring() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let script = dir.path().join("secret-tool-locked");
        crate::test_support::write_executable(
            &script,
            "#!/bin/sh\ncase \"$1\" in\n  search) printf '[/1]\\nlabel = x\\n'; \
             echo 'secret-tool: Cannot get secret of a locked object' >&2 ;;\n  \
             *) exit 1 ;;\nesac\n",
        );
        let keys = KeyStore::for_paths(&paths).with_secret_tool(Some(
            humanitl_config::system_tool::SystemTool::stand_in(script),
        ));
        std::fs::create_dir_all(paths.config_path().parent().unwrap()).unwrap();
        write_config(
            &paths,
            "[llm]\nendpoint = \"http://home.lan:11434/\"\napi_key_ref = \"file:llm\"\n",
        );
        answer(
            &paths,
            &keys,
            &OPEN,
            &add("cloud", "https://api.example.com/v1"),
        )
        .unwrap();
        let after = answer(
            &paths,
            &keys,
            &OPEN,
            &op(v1::llm_servers_request::Op::Remove(
                v1::llm_servers_request::Remove {
                    name: "default".to_owned(),
                    delete_key: true,
                    replacement: "cloud".to_owned(),
                },
            )),
        )
        .unwrap();
        assert!(
            after
                .diagnostics
                .iter()
                .any(|found| found.code == "CONFIG_026" && found.why.contains("humanitl/llm")),
            "{:?}",
            after.diagnostics
        );
    }

    /// Endpunkt und Modelle eines Servers ändern sich, ohne dass er Standard
    /// wird; eine Zuordnung oder Bestätigung mit einem Namen ohne Server
    /// ändert nichts und ist `CONFIG_021` (HUM-405).
    #[test]
    fn an_edit_keeps_the_default_and_unknown_names_are_refused() {
        use v1::llm_servers_request::{Assign, ConfirmProject, Edit, Op, assign, edit};

        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        write_config(&paths, "[llm]\nendpoint = \"http://home.lan:11434/\"\n");
        answer(
            &paths,
            &keys,
            &OPEN,
            &add("cloud", "https://api.example.com/v1"),
        )
        .unwrap();

        let edited = answer(
            &paths,
            &keys,
            &OPEN,
            &op(Op::Edit(Edit {
                name: "cloud".to_owned(),
                endpoint: Some("https://api.example.org/v2".to_owned()),
                models: Some(edit::Models {
                    names: vec!["big".to_owned()],
                }),
                local: None,
            })),
        )
        .unwrap();
        assert_eq!(edited.active, "default");
        let cloud = edited
            .servers
            .iter()
            .find(|server| server.name == "cloud")
            .unwrap();
        assert_eq!(cloud.endpoint, "https://api.example.org/v2");
        assert_eq!(cloud.models, vec!["big".to_owned()]);
        assert!(!cloud.active);

        let before = std::fs::read_to_string(paths.config_path()).unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        for request in [
            Op::Assign(Assign {
                server: "gone".to_owned(),
                target: Some(assign::Target::ProjectDir(project.display().to_string())),
            }),
            Op::Assign(Assign {
                server: "cloud".to_owned(),
                target: None,
            }),
            Op::ConfirmProject(ConfirmProject {
                project_dir: project.display().to_string(),
                server: "gone".to_owned(),
            }),
        ] {
            let refused = answer(&paths, &keys, &OPEN, &op(request)).unwrap_err();
            assert_eq!(refused.code, CONFIG_021);
        }
        assert_eq!(
            std::fs::read_to_string(paths.config_path()).unwrap(),
            before
        );
        assert!(!project.join(".humanitl").exists());
        assert!(!paths.project_servers_path().exists());
    }

    /// Bekommt ein Server eine Adresse mit anderer Herkunft, verliert er
    /// seinen Verweis, und sein Schlüssel wird gelöscht; derselbe Ursprung
    /// behält beides (HUM-405, Review).
    #[test]
    fn an_edit_to_another_origin_takes_the_key_away() {
        use v1::llm_servers_request::{Edit, Op};

        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        let key = humanitl_config::secret::ApiKey::new("sk-0123456789abcdef").unwrap();
        keys.store_named("llm", &key).unwrap();
        write_config(
            &paths,
            "[llm]\nendpoint = \"http://home.lan:11434/\"\napi_key_ref = \"file:llm\"\n",
        );
        answer(
            &paths,
            &keys,
            &OPEN,
            &add("cloud", "https://api.example.com/v1"),
        )
        .unwrap();
        let edit = |endpoint: &str| {
            op(Op::Edit(Edit {
                name: "default".to_owned(),
                endpoint: Some(endpoint.to_owned()),
                models: None,
                local: None,
            }))
        };
        let same = answer(&paths, &keys, &OPEN, &edit("http://home.lan:11434/v1")).unwrap();
        let home = same.servers.iter().find(|s| s.name == "default").unwrap();
        assert_eq!(home.key_ref, "file:llm");
        assert!(keys.file_path("llm").exists());

        let moved = answer(&paths, &keys, &OPEN, &edit("https://api.example.com/v1")).unwrap();
        let home = moved.servers.iter().find(|s| s.name == "default").unwrap();
        assert!(home.key_ref.is_empty(), "the key reference went along");
        assert!(
            !keys.file_path("llm").exists(),
            "the key of the old address was left behind"
        );
        let table = read_table(&paths).unwrap();
        assert!(
            servers::list(&table)
                .servers
                .iter()
                .all(|entry| entry.api_key_ref.is_none())
        );
    }

    /// Ein Auftrag ohne Operation ändert nichts.
    #[test]
    fn no_operation_is_config_021() {
        let table = toml::Table::new();
        let refused = plan(&table, &v1::LlmServersRequest::default()).unwrap_err();
        assert_eq!(refused.code, CONFIG_021);
    }

    /// Den aktiven Server entfernt der Dienst nicht, solange eine Sitzung die
    /// Sandbox hält; einen anderen schon (HUM-289, Review E).
    #[test]
    fn the_active_server_is_not_removed_while_a_session_holds_the_sandbox() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        write_config(
            &paths,
            "[llm]\nendpoint = \"http://home.lan:11434/\"\napi_key_ref = \"file:llm\"\n",
        );
        answer(
            &paths,
            &keys,
            &OPEN,
            &add("cloud", "https://api.example.com/v1"),
        )
        .unwrap();
        let busy_fn = |_: &mut dyn FnMut()| false;
        let busy = Gates {
            idle: &busy_fn,
            no_start: &always_idle,
        };
        let remove = |name: &str, replacement: &str| {
            op(v1::llm_servers_request::Op::Remove(
                v1::llm_servers_request::Remove {
                    name: name.to_owned(),
                    delete_key: true,
                    replacement: replacement.to_owned(),
                },
            ))
        };
        let before = std::fs::read_to_string(paths.config_path()).unwrap();
        let refused = answer(&paths, &keys, &busy, &remove("default", "cloud")).unwrap_err();
        assert_eq!(refused.code, CONFIG_021);
        assert_eq!(
            std::fs::read_to_string(paths.config_path()).unwrap(),
            before
        );
        let other = answer(&paths, &keys, &busy, &remove("cloud", "")).unwrap();
        assert_eq!(other.servers.len(), 1);
    }

    /// Ein Wert, getippt für die Ansicht eines Servers, landet nach einem
    /// Wechsel nicht im anderen (HUM-289, Review).
    #[test]
    fn a_form_value_for_the_previous_server_is_refused_after_a_switch() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        write_config(&paths, "[llm]\nendpoint = \"http://home.lan:11434/\"\n");
        answer(
            &paths,
            &keys,
            &OPEN,
            &add("cloud", "https://api.example.com/v1"),
        )
        .unwrap();
        crate::config_rpc::set_expecting(
            &paths,
            "llm.endpoint",
            "http://home.lan:8080/",
            "default",
        )
        .expect("the expected server is active");
        let switched = op(v1::llm_servers_request::Op::Activate(
            v1::llm_servers_request::Activate {
                name: "cloud".to_owned(),
            },
        ));
        answer(&paths, &keys, &OPEN, &switched).unwrap();
        let before = std::fs::read_to_string(paths.config_path()).unwrap();
        let refused = crate::config_rpc::set_expecting(
            &paths,
            "llm.endpoint",
            "http://home.lan:9090/",
            "default",
        )
        .unwrap_err();
        assert_eq!(refused.code, CONFIG_021);
        assert_eq!(
            std::fs::read_to_string(paths.config_path()).unwrap(),
            before
        );
    }

    /// Gibt es gespeicherte Server, schreibt `SetConfig` die Ansicht des
    /// aktiven nur mit dessen Namen (HUM-289, Review).
    #[test]
    fn a_form_value_without_a_server_name_is_refused_when_servers_exist() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        write_config(&paths, "[llm]\nendpoint = \"http://home.lan:11434/\"\n");
        crate::config_rpc::set_expecting(&paths, "llm.endpoint", "http://home.lan:8080/", "")
            .expect("without saved servers no name is needed");
        answer(
            &paths,
            &keys,
            &OPEN,
            &add("cloud", "https://api.example.com/v1"),
        )
        .unwrap();
        let before = std::fs::read_to_string(paths.config_path()).unwrap();
        let refused =
            crate::config_rpc::set_expecting(&paths, "llm.endpoint", "http://home.lan:9090/", "")
                .unwrap_err();
        assert_eq!(refused.code, CONFIG_021);
        assert_eq!(
            std::fs::read_to_string(paths.config_path()).unwrap(),
            before
        );
        crate::config_rpc::set_expecting(&paths, "hold.timeout_secs", "42", "")
            .expect("other settings need no name");
    }
}
