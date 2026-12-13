//! Wertebereiche. Was das Schema nicht ausdrückt, steht hier.
//!
//! Ein Typ sagt „Zahl", nicht „mindestens eine Sekunde". Die Prüfung läuft
//! nach dem Zusammensetzen aller Ebenen, weil erst dann feststeht, was
//! tatsächlich gilt: Ein Profil darf einen Wert setzen, den die globale Datei
//! später wieder heilt.
//!
//! Jeder Verstoß ist ein [`Diagnostic`] mit `CONFIG_003`, dem Pfad, dem
//! gefundenen Wert, dem erlaubten Bereich und einem Vorschlag, der den
//! Vorgabewert einsetzt. Die eine Ausnahme ist `resolver.test_ca` ohne
//! absoluten Pfad: `CONFIG_012`, derselbe Code wie zuvor beim Start.
//!
//! Zwei Prüfungen sehen aufs Dateisystem und aufs Netz, nicht nur auf Zahlen
//! (`backlog/CONVENTIONS.md` 4.11): `llm.endpoint` spricht nur `http` oder
//! `https`, und `sandbox.work_dir` muss ein absolutes, existierendes
//! Verzeichnis ohne `..` sein, das sich kanonisieren lässt.

use std::net::{IpAddr, SocketAddr};
use std::path::{Component, Path};

use humanitl_core::diagnostics::codes::{CONFIG_003, CONFIG_012};
use humanitl_core::shell::shell_path;
use humanitl_core::{Diagnostic, FixAction, Severity};

use crate::agents::AgentsConfig;
use crate::model::{
    AgentRef, AuditConfig, Config, DetachKeys, EgressConfig, FindingsConfig, Limits, LlmConfig,
    PodmanRootfs, RecorderConfig, ResolverConfig, SandboxRef, TerminalConfig,
};
use crate::schema;

/// Ein Tag in Sekunden: die Obergrenze der langen Fristen.
const DAY: u64 = 86_400;

/// Ein Verstoß gegen einen Wertebereich.
fn out_of_range(key: &str, found: &str, allowed: &str) -> Diagnostic {
    let field = schema::field(key);
    let shown = field.map_or_else(|| "-".to_owned(), schema::Field::default_literal);
    // Der Fix trägt den Wert, wie `humanitl config set` ihn nimmt: ohne
    // Anführungszeichen (HUM-503), und nur für einen Schlüssel, den
    // `config set` kennt; ein Eintrag unter `llm.servers.NAME` bekommt keinen
    // (HUM-507).
    Diagnostic::builder(CONFIG_003, Severity::Error)
        .why(format!(
            "{key} = {found} is out of range; allowed is {allowed} (default {shown})"
        ))
        .maybe_fix(crate::value::reset_fix(key))
        .build()
}

fn at_least(key: &str, value: u64, min: u64) -> Result<(), Diagnostic> {
    if value < min {
        return Err(out_of_range(
            key,
            &value.to_string(),
            &format!("{min} or more"),
        ));
    }
    Ok(())
}

fn between(key: &str, value: u64, min: u64, max: u64) -> Result<(), Diagnostic> {
    if value < min || value > max {
        return Err(out_of_range(
            key,
            &value.to_string(),
            &format!("{min} to {max}"),
        ));
    }
    Ok(())
}

/// `sandbox.work_dir` wird als `/work` in die Sandbox eingehängt. Ein relativer
/// Pfad hinge vom Arbeitsverzeichnis des Daemons ab, ein `..` liefe aus dem
/// Verzeichnis hinaus, das der Nutzer meinte; beides ist `CONFIG_003`. Der Pfad
/// muss sich kanonisieren lassen (er existiert, jeder Symlink darin führt
/// irgendwohin) und dahinter ein Verzeichnis sein.
///
/// Fehlt das Verzeichnis, trägt der Befund den Befehl, der es anlegt.
fn work_dir_is_a_directory(work_dir: &Path) -> Result<(), Diagnostic> {
    const KEY: &str = "sandbox.work_dir";
    let shown = work_dir.display().to_string();

    if !work_dir.is_absolute() {
        return Err(out_of_range(KEY, &shown, "an absolute path"));
    }
    if work_dir
        .components()
        .any(|segment| segment == Component::ParentDir)
    {
        return Err(out_of_range(
            KEY,
            &shown,
            "an absolute path without .. segments",
        ));
    }
    let canonical = match std::fs::canonicalize(work_dir) {
        Ok(canonical) => canonical,
        Err(err) => {
            return Err(Diagnostic::builder(CONFIG_003, Severity::Error)
                .why(format!(
                    "{KEY} = {shown} cannot be resolved ({err}); it must be an existing directory"
                ))
                .fix(FixAction::CopyCommand(format!(
                    "mkdir -p {}",
                    shell_path(work_dir)
                )))
                .build());
        }
    };
    if !canonical.is_dir() {
        return Err(out_of_range(
            KEY,
            &format!("{shown} (resolves to {})", canonical.display()),
            "an existing directory, not a file",
        ));
    }
    Ok(())
}

/// `llm.endpoint` spricht nur `http` oder `https`: der Proxy reicht Verkehr
/// dorthin durch, und ein anderes Schema (`file`, `unix`, `ftp`) wäre kein
/// Endpunkt, sondern ein Weg an der Prüfung vorbei. Die Passthrough-Präfixe
/// sind absolute Pfade, und mindestens einer muss da sein.
fn llm_is_well_formed(llm: &LlmConfig) -> Result<(), Diagnostic> {
    if let Some(endpoint) = &llm.endpoint
        && !matches!(endpoint.scheme(), "http" | "https")
    {
        return Err(out_of_range(
            "llm.endpoint",
            &format!("{:?}", endpoint.as_str()),
            "a URL with the scheme http or https",
        ));
    }
    if let Some(reference) = &llm.api_key_ref
        && crate::secret::KeyRef::parse(reference).is_none()
    {
        return Err(out_of_range(
            "llm.api_key_ref",
            &format!("{reference:?}"),
            "secret-service:humanitl/NAME, keychain:humanitl/NAME or file:NAME, NAME of 1 to 32 \
             characters a-z, 0-9, - and _",
        ));
    }
    // Die Einträge unter `llm.servers` werden geprüft wie die flachen
    // Schlüssel, deren Ansicht der aktive ist (HUM-289): Ein Name ist auch
    // der Name seines Schlüssels im Schlüsselbund.
    for (name, server) in &llm.servers {
        if crate::servers::check_name(name).is_err() {
            return Err(out_of_range(
                "llm.servers",
                &format!("{name:?}"),
                "server names of 1 to 32 characters a-z, 0-9, - and _",
            ));
        }
        // Der Endpunkt eines Eintrags bricht das Laden nie ab: Beim Projizieren
        // (`servers::project`) wird er geprüft, und ein abgelehnter macht den
        // Eintrag nur unbrauchbar (HUM-289, Review).
        if let Some(reference) = &server.api_key_ref
            && crate::secret::KeyRef::parse(reference).is_none()
        {
            return Err(out_of_range(
                &format!("llm.servers.{name}.api_key_ref"),
                &format!("{reference:?}"),
                "secret-service:humanitl/NAME, keychain:humanitl/NAME or file:NAME, NAME of 1 to \
                 32 characters a-z, 0-9, - and _",
            ));
        }
    }
    if llm.passthrough_paths.is_empty() {
        return Err(out_of_range(
            "llm.passthrough_paths",
            "[]",
            "at least one path prefix",
        ));
    }
    for path in &llm.passthrough_paths {
        if !path.starts_with('/') {
            return Err(out_of_range(
                "llm.passthrough_paths",
                &format!("{path:?}"),
                "path prefixes that start with /",
            ));
        }
    }
    Ok(())
}

/// Eine ignorierte Prüfsumme ist SHA-256 in Hex; eine freigegebene Domain ist
/// eine Domain, keine Adresse.
fn findings_are_well_formed(findings: &FindingsConfig) -> Result<(), Diagnostic> {
    for hash in &findings.ignored_hashes {
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(out_of_range(
                "findings.ignored_hashes",
                &format!("{hash:?}"),
                "64 hex digits (a SHA-256 checksum)",
            ));
        }
    }
    for domain in &findings.email_allow_domains {
        if domain.is_empty() || domain.contains('@') {
            return Err(out_of_range(
                "findings.email_allow_domains",
                &format!("{domain:?}"),
                "a domain without an @",
            ));
        }
    }
    Ok(())
}

/// Die Obergrenzen und Fristen des Proxys.
fn limits_are_well_formed(limits: &Limits) -> Result<(), Diagnostic> {
    at_least(
        "limits.hold_body_cap_bytes",
        limits.hold_body_cap_bytes,
        1024,
    )?;
    at_least("limits.preview_cap_bytes", limits.preview_cap_bytes, 1024)?;
    at_least(
        "limits.event_buffer",
        u64::try_from(limits.event_buffer).unwrap_or(u64::MAX),
        1,
    )?;
    at_least(
        "limits.max_decompress_ratio",
        u64::from(limits.max_decompress_ratio),
        1,
    )?;
    at_least("limits.hold_max_flows", u64::from(limits.hold_max_flows), 1)?;
    at_least("limits.hold_max_bytes", limits.hold_max_bytes, 1024)?;
    between(
        "limits.connect_timeout_secs",
        limits.connect_timeout_secs,
        1,
        600,
    )?;
    between(
        "limits.header_timeout_secs",
        limits.header_timeout_secs,
        1,
        3600,
    )?;
    between("limits.body_timeout_secs", limits.body_timeout_secs, 1, DAY)?;
    at_least(
        "limits.recorder_max_body_bytes",
        limits.recorder_max_body_bytes,
        1024,
    )?;
    // Die Obergrenze ist grob und soll nur den Tippfehler fangen: Ein Wert über
    // der Zahl der Dateideskriptoren des Prozesses ist keine Grenze mehr.
    between(
        "limits.max_client_connections",
        u64::from(limits.max_client_connections),
        1,
        65_536,
    )?;
    // Unten mindestens ein Flow, damit der gerade abgeschlossene noch zu sehen
    // ist; oben eine Million, nach der Messung von HUM-556 (rund 3,7 KiB je
    // behaltenem Flow samt Luft der Tabelle) gut 3,5 GiB. Darüber wäre die
    // Grenze keine mehr.
    between(
        "limits.registry_max_finished_flows",
        u64::from(limits.registry_max_finished_flows),
        1,
        1_000_000,
    )?;

    if limits.hold_max_bytes < limits.hold_body_cap_bytes {
        return Err(out_of_range(
            "limits.hold_max_bytes",
            &limits.hold_max_bytes.to_string(),
            &format!(
                "at least limits.hold_body_cap_bytes ({}), otherwise not a single body fits into \
                 the total size of all requests waiting for a decision",
                limits.hold_body_cap_bytes
            ),
        ));
    }
    Ok(())
}

/// Der Recorder, gemessen an den Grenzen des Proxys.
fn recorder_is_well_formed(recorder: &RecorderConfig, limits: &Limits) -> Result<(), Diagnostic> {
    at_least("recorder.inline_max_bytes", recorder.inline_max_bytes, 1)?;
    if recorder.inline_max_bytes > limits.recorder_max_body_bytes {
        return Err(out_of_range(
            "recorder.inline_max_bytes",
            &recorder.inline_max_bytes.to_string(),
            &format!(
                "at most limits.recorder_max_body_bytes ({})",
                limits.recorder_max_body_bytes
            ),
        ));
    }
    // 0 heißt nie löschen (HUM-051, `humanitl_recorder::Retention`); bis dahin
    // war die Untergrenze 1.
    between(
        "recorder.retention_days",
        u64::from(recorder.retention_days),
        0,
        3650,
    )
}

/// Die Audit-Kette: Anker und Synchronisation zählen Records, und null Records
/// wären „nie". Nach oben begrenzt, weil ein riesiger Abstand zwischen zwei
/// Ankern das Fenster für ein unbemerkt gekürztes Log so groß macht wie das
/// Log selbst.
fn audit_is_well_formed(audit: &AuditConfig) -> Result<(), Diagnostic> {
    between(
        "audit.anchor_every",
        u64::from(audit.anchor_every),
        1,
        1_000_000,
    )?;
    between(
        "audit.fsync_every",
        u64::from(audit.fsync_every),
        1,
        100_000,
    )?;
    // 0 heißt für immer, wie bei `recorder.retention_days`, und dieselbe
    // Obergrenze von zehn Jahren (HUM-157).
    between(
        "audit.retention_days",
        u64::from(audit.retention_days),
        0,
        3650,
    )?;
    audit_max_bytes_is_well_formed(audit.max_bytes)
}

/// Kleinste Grenze in Bytes für das Audit-Log, die nicht `0` ist: 2 MiB,
/// doppelt so groß wie die längste Zeile, die der Schreiber noch als Record
/// liest (`humanitl_audit::record::MAX_LINE_BYTES`, 1 MiB). Dieselbe Zahl
/// steht als `humanitl_audit::retention::MIN_MAX_BYTES` im Audit-Log; ein Test
/// in `humanitld` hält beide gleich.
const AUDIT_MAX_BYTES_MIN: u64 = 2 * 1024 * 1024;
/// Größte Grenze in Bytes für das Audit-Log: 1 TiB.
const AUDIT_MAX_BYTES_MAX: u64 = 1024 * 1024 * 1024 * 1024;

/// `audit.max_bytes` (HUM-194): `0` heißt keine Grenze. Ab 2 MiB passt der
/// neueste Record (höchstens 1 MiB) samt `audit.pruned` und Anker immer unter
/// die Grenze; darunter könnte das Log nach dem Lauf über ihr bleiben.
fn audit_max_bytes_is_well_formed(max_bytes: u64) -> Result<(), Diagnostic> {
    if max_bytes == 0 || (AUDIT_MAX_BYTES_MIN..=AUDIT_MAX_BYTES_MAX).contains(&max_bytes) {
        return Ok(());
    }
    Err(out_of_range(
        "audit.max_bytes",
        &max_bytes.to_string(),
        &format!("0 (no cap) or {AUDIT_MAX_BYTES_MIN} to {AUDIT_MAX_BYTES_MAX}"),
    ))
}

/// Der Port, den `resolver.nameserver` meint, wenn der Wert nur eine Adresse
/// nennt.
const DNS_PORT: u16 = 53;

/// Der Resolver: die Frist des Caches, der eigene Namensserver, die festen
/// Adressen und der Pfad der Testwurzel.
///
/// Namensserver und Testwurzel prüfte bis HUM-562 erst der Start des Daemons;
/// `humanitl config set` nahm deshalb Werte an, die der nächste Start
/// ablehnte. Beide Regeln stehen jetzt nur hier, und der Start ruft dieselben
/// Funktionen ([`nameserver_address`], [`test_ca_is_absolute`]).
fn resolver_is_well_formed(resolver: &ResolverConfig) -> Result<(), Diagnostic> {
    between("resolver.cache_ttl_secs", resolver.cache_ttl_secs, 0, DAY)?;
    if let Some(value) = resolver.nameserver.as_deref() {
        nameserver_address(value)?;
    }
    if let Some(path) = resolver.test_ca.as_deref() {
        test_ca_is_absolute(path)?;
    }
    for (host, address) in &resolver.overrides {
        if address.parse::<std::net::IpAddr>().is_err() {
            return Err(out_of_range(
                "resolver.overrides",
                &format!("{host} = {address:?}"),
                "an IPv4 or IPv6 address",
            ));
        }
    }
    Ok(())
}

/// Liest `resolver.nameserver`: `IP:Port`, `[IPv6]:Port` oder nur die Adresse,
/// dann mit Port 53. Ein leerer Wert heißt: kein eigener Server.
///
/// Ein Name ist kein zulässiger Wert. Um ihn zu benutzen, müsste der Daemon ihn
/// erst auflösen, und zwar mit einem Namensdienst, den der Schlüssel gerade
/// ersetzen soll.
///
/// Die eine Lesart für das Laden der Konfiguration und für den Resolver des
/// Daemons (HUM-562): Was die Ladung durchlässt, nimmt auch der Start.
///
/// # Errors
///
/// `CONFIG_003`, wenn der Wert weder `IP:Port` noch eine IP-Adresse ist oder
/// Port 0 nennt.
pub fn nameserver_address(value: &str) -> Result<Option<SocketAddr>, Diagnostic> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let server = value
        .parse::<SocketAddr>()
        .or_else(|_| {
            value
                .parse::<IpAddr>()
                .map(|ip| SocketAddr::new(ip, DNS_PORT))
        })
        .map_err(|_| nameserver_refused(value, "which is neither IP:port nor an IP address"))?;
    if server.port() == 0 {
        return Err(nameserver_refused(value, "and port 0 is not a server"));
    }
    Ok(Some(server))
}

/// Der Befund zu einem unbrauchbaren `resolver.nameserver`: `CONFIG_003` mit
/// dem Wert, dem Problem und dem Rat im Satz. Auch der Resolver des Daemons
/// meldet damit, wenn aus einer gültigen Adresse kein Resolver entsteht.
#[must_use]
pub fn nameserver_refused(value: &str, problem: &str) -> Diagnostic {
    Diagnostic::builder(CONFIG_003, Severity::Error)
        // Der Rat ist eine Anleitung und kein Wert, den `config set` nimmt;
        // er steht deshalb im Satz und nicht in einem `ChangeSetting`
        // (HUM-507).
        .why(format!(
            "resolver.nameserver is \"{value}\", {problem}; set it to an address with port, for \
             example 127.0.0.1:5353, or leave it empty for the system resolver"
        ))
        .build()
}

/// `resolver.test_ca` steht als absoluter Pfad da (HUM-087, HUM-562).
///
/// Ein relativer Pfad würde gegen das Arbeitsverzeichnis des Starts
/// aufgelöst, und das ist im Alltag das Projektverzeichnis. Dann entschiede
/// das Verzeichnis mit, welcher Wurzel der Daemon vertraut: Das Flag
/// `--allow-test-ca` bliebe nötig, aber die Datei, die es freischaltet, käme
/// aus dem Projekt (`docs/SECURITY.md` 5). Die Regel gilt schon beim Laden,
/// mit und ohne Flag, damit `humanitl config set` und die App einen solchen
/// Wert gar nicht erst schreiben; der Start ruft dieselbe Funktion, bevor er
/// die Datei liest.
///
/// # Errors
///
/// `CONFIG_012`, wenn der Pfad nicht absolut ist. Ein eigener Code und nicht
/// `CONFIG_010`: Mit der Datei ist womöglich alles in Ordnung, sie steht nur
/// an einer Stelle, die erst der Start festlegt.
pub fn test_ca_is_absolute(path: &Path) -> Result<(), Diagnostic> {
    if path.is_absolute() {
        return Ok(());
    }
    Err(Diagnostic::builder(CONFIG_012, Severity::Error)
        .why(format!(
            "resolver.test_ca is {}, which is not an absolute path; it would be resolved against \
             the directory the background service was started in, so that directory would decide which root \
             is trusted; set an absolute path there, for example /etc/humanitl/test-ca.crt",
            path.display()
        ))
        // Kein `ChangeSetting`: Der Wert wäre eine Anleitung (HUM-507).
        .build())
}

/// Der Entscheidungs-Proxy (ADR-0022, HUM-511): `http://HOST:PORT` ohne
/// Zugangsdaten, Pfad oder Anfrage, die CA als absoluter Pfad, der Verweis
/// auf die Zugangsdaten in der Form von `llm.api_key_ref`, und eine Frist für
/// den Kopf der Antwort zwischen einer Sekunde und einem Tag.
///
/// Zugangsdaten in der Adresse werden abgelehnt, nicht überlesen: Sie stünden
/// im Klartext in `config.toml` und in jeder Ausgabe von `humanitl config
/// get`; ihr Ort ist der Schlüsselbund (`egress.proxy_auth_ref`).
fn egress_is_well_formed(egress: &EgressConfig) -> Result<(), Diagnostic> {
    if let Some(proxy) = &egress.proxy {
        // Zugangsdaten zuerst: Jeder Befund danach zeigt die Adresse, und
        // ein Passwort darin stünde sonst im Klartext in der Meldung, im
        // Log und in der Oberfläche. Auch die gezeigte Adresse trägt sie nie.
        if !proxy.username().is_empty() || proxy.password().is_some() {
            return Err(out_of_range(
                "egress.proxy",
                "a URL with user name or password",
                "http://HOST:PORT without credentials; store them with `humanitl egress auth \
                 set`, which sets egress.proxy_auth_ref",
            ));
        }
        let shown = format!("{:?}", without_credentials(proxy).as_str());
        if proxy.scheme() != "http" {
            return Err(out_of_range(
                "egress.proxy",
                &shown,
                "a URL http://HOST:PORT; the connection to the decision proxy itself is plain \
                 http, TLS to it is not supported yet",
            ));
        }
        if proxy.host_str().is_none_or(str::is_empty) {
            return Err(out_of_range(
                "egress.proxy",
                &shown,
                "a URL http://HOST:PORT",
            ));
        }
        if !matches!(proxy.path(), "" | "/")
            || proxy.query().is_some()
            || proxy.fragment().is_some()
        {
            return Err(out_of_range(
                "egress.proxy",
                &shown,
                "http://HOST:PORT without a path, query or fragment",
            ));
        }
    }
    if let Some(ca) = &egress.proxy_ca
        && !ca.is_absolute()
    {
        return Err(out_of_range(
            "egress.proxy_ca",
            &format!("{:?}", ca.display().to_string()),
            "an absolute path to a PEM file",
        ));
    }
    if let Some(reference) = &egress.proxy_auth_ref
        && crate::secret::KeyRef::parse(reference).is_none()
    {
        return Err(out_of_range(
            "egress.proxy_auth_ref",
            &format!("{reference:?}"),
            "secret-service:humanitl/NAME, keychain:humanitl/NAME or file:NAME, NAME of 1 to 32 \
             characters a-z, 0-9, - and _",
        ));
    }
    between(
        "egress.proxy_response_timeout_secs",
        egress.proxy_response_timeout_secs,
        1,
        DAY,
    )
}

/// `hold.ask_mode = "upstream"` reicht jede Anfrage ohne Regel an den
/// Entscheidungs-Proxy weiter (ADR-0022, HUM-512). Ohne `egress.proxy` gäbe
/// es ihn nicht, und eine solche Anfrage ginge ohne jede Entscheidung direkt
/// hinaus; deshalb verweigert schon das Laden diese Verbindung.
///
/// Der Fix setzt den Frage-Modus auf die Vorgabe zurück, nicht einen Proxy
/// ein: Welchen Proxy der Nutzer meint, weiß nur er.
fn upstream_has_a_proxy(config: &Config) -> Result<(), Diagnostic> {
    if config.hold.ask_mode != crate::model::AskMode::Upstream || config.egress.proxy.is_some() {
        return Ok(());
    }
    Err(Diagnostic::builder(CONFIG_003, Severity::Error)
        .why(
            "hold.ask_mode = \"upstream\" hands every request without a rule to the decision \
             proxy, but egress.proxy is empty; without it such a request would leave with no \
             decision at all. Set egress.proxy to http://HOST:PORT, or choose another ask mode",
        )
        .fix(FixAction::ChangeSetting {
            key: "hold.ask_mode".to_owned(),
            value: "ui".to_owned(),
        })
        .build())
}

/// `url` ohne Nutzername und Passwort, für jede Stelle, die die Adresse
/// zeigt.
fn without_credentials(url: &url::Url) -> url::Url {
    let mut shown = url.clone();
    let _ = shown.set_username("");
    let _ = shown.set_password(None);
    shown
}

/// Die Sandbox: ein Profilname ohne Pfad, ein Arbeitsverzeichnis, das es gibt.
fn sandbox_is_well_formed(sandbox: &SandboxRef) -> Result<(), Diagnostic> {
    if sandbox.profile.is_empty() || sandbox.profile.contains('/') {
        return Err(out_of_range(
            "sandbox.profile",
            &format!("{:?}", sandbox.profile),
            "a profile name without a path separator",
        ));
    }
    if let Some(work_dir) = &sandbox.work_dir {
        work_dir_is_a_directory(work_dir)?;
    }
    // Die Paare aus `sandbox.env` gehen als `--setenv KEY VALUE` an bwrap. Ein
    // leerer Name, ein `=` oder ein Nullbyte darin ergäbe dort kein Paar mehr,
    // sondern eine zweite Variable oder ein abgeschnittenes Wort; das wird hier
    // abgelehnt und nicht erst in der Kommandozeile sichtbar.
    for (key, value) in &sandbox.env {
        if key.is_empty() || key.contains('=') || key.contains('\0') || value.contains('\0') {
            return Err(out_of_range(
                "sandbox.env",
                &format!("{key:?}"),
                "a variable name without \'=\' and without a NUL byte, and a value without a NUL byte",
            ));
        }
        if crate::env::is_loader_key(key) {
            return Err(loader_variable_refused("sandbox.env", key));
        }
    }
    Ok(())
}

/// Eine Linker-Variable in einer Sandbox-Umgebung: abgelehnt, mit Grund.
///
/// Der Weg, den das schließt, ist billig: `sandbox.env` ist gegen das
/// Projekt-Profil gesperrt, aber nicht gegen die Umgebung des Prozesses. Ein
/// `HUMANITL_SANDBOX__ENV='{ LD_PRELOAD = "/work/evil.so" }'` in derselben
/// Shell, in der ein `direnv` das `.envrc` eines geklonten Projekts ausführt,
/// setzt den Schlüssel — und dasselbe Profil behandelt `/work/.envrc`
/// ausdrücklich als angreiferbeeinflusst und überdeckt es
/// (`MANDATORY_MASKED_FILES`).
///
/// `key` ist der Konfigurationsschlüssel (`sandbox.env` oder `[env]` eines
/// Profils), `name` die beanstandete Variable.
#[must_use]
pub fn loader_variable_refused(key: &str, name: &str) -> Diagnostic {
    Diagnostic::builder(CONFIG_003, Severity::Blocking)
        .why(format!(
            "{key} sets {name}; the dynamic linker reads it before main runs, so the code it \
             loads would run in the shim and in the agent before the seccomp filter is installed, \
             and a process forked there would never inherit it. That is the third guarantee, and \
             no setting may take it away. Remove {name} from {key}."
        ))
        // Kein `ChangeSetting`: Den Rest der Tabelle kennt dieser Befund
        // nicht, und `remove NAME` ist kein Wert, den `config set` nimmt
        // (HUM-507). Der Rat steht im Satz.
        .build()
}

/// Der Agent: ein Adapter und, falls gesetzt, ein Befehl mit einem Programm.
fn agent_is_well_formed(agent: &AgentRef) -> Result<(), Diagnostic> {
    if agent.adapter.is_empty() {
        return Err(out_of_range(
            "agent.adapter",
            "\"\"",
            "the id of an adapter",
        ));
    }
    if agent.command.as_ref().is_some_and(Vec::is_empty) {
        return Err(out_of_range(
            "agent.command",
            "[]",
            "at least the program to run, or nothing at all",
        ));
    }
    Ok(())
}

/// Der eigene Schlüssel eines Agenten (`agents.<id>.api_key_ref`,
/// GitHub #199) ist ein Verweis wie `llm.api_key_ref`.
///
/// Anders als dort nennt der Befund den gefundenen Text nicht: Wer statt des
/// Verweises den Schlüssel selbst eingefügt hat, fände ihn sonst in der
/// Meldung, im Log und in der Oberfläche wieder.
fn agent_keys_are_references(agents: &AgentsConfig) -> Result<(), Diagnostic> {
    for agent in crate::agents::KNOWN_AGENTS {
        let Some(reference) = agents
            .settings(agent)
            .and_then(|settings| settings.api_key_ref.as_deref())
        else {
            continue;
        };
        if crate::secret::KeyRef::parse(reference).is_none() {
            return Err(out_of_range(
                &format!("agents.{agent}.api_key_ref"),
                "a text that is not a key reference (not shown, it may be the key itself)",
                "secret-service:humanitl/NAME, keychain:humanitl/NAME or file:NAME; store the \
                 key with `humanitl agents key set`, which sets the reference",
            ));
        }
    }
    Ok(())
}

/// Das Terminal der Kommandozeile: ein Präfix, das [`DetachKeys::parse`]
/// lesen kann (HUM-279). Ein unlesbarer Wert fiele sonst erst beim nächsten
/// `attach` auf, und dann mit einem Terminal, aus dem niemand mehr herausfindet.
fn terminal_is_well_formed(terminal: &TerminalConfig) -> Result<(), Diagnostic> {
    if DetachKeys::parse(&terminal.prefix).is_none() {
        return Err(out_of_range(
            "terminal.prefix",
            &format!("{:?}", terminal.prefix),
            DetachKeys::ALLOWED,
        ));
    }
    Ok(())
}

/// Was der Host an Arbeitsspeicher und CPUs hat, für die Obergrenzen der
/// Ressourcen einer Sandbox (HUM-431).
///
/// `None` heißt: nicht lesbar. Dann gibt es keine Obergrenze aus dem Host,
/// und der Adapter lehnt beim Start ab, was er nicht durchsetzen kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostResources {
    /// `MemTotal` aus `/proc/meminfo`, in MiB.
    pub memory_mib: Option<u64>,
    /// Die CPUs, die dieser Prozess nutzen darf.
    pub cpus: Option<u32>,
}

impl HostResources {
    /// Liest beides vom laufenden System.
    #[must_use]
    pub fn probe() -> Self {
        let memory_mib = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|text| mem_total_mib(&text));
        let cpus = std::thread::available_parallelism()
            .ok()
            .and_then(|count| u32::try_from(count.get()).ok());
        Self { memory_mib, cpus }
    }
}

/// `MemTotal` aus dem Text von `/proc/meminfo`, von KiB in MiB.
fn mem_total_mib(meminfo: &str) -> Option<u64> {
    let line = meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?;
    let kib: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    Some(kib / 1024)
}

/// Die Länge eines SHA-256-Digests in Hex-Ziffern.
const SHA256_HEX: usize = 64;

/// Die Gruppe `sandbox.podman` (HUM-431).
///
/// Jeder gesetzte Wert wird beim Laden gegen seine festen Grenzen geprüft,
/// gleich welches Backend gewählt ist. Die Obergrenzen aus dem Host für
/// Arbeitsspeicher und CPUs prüft erst der Start dieses Backends
/// ([`resources_within_host`], HUM-501): Eine Konfiguration von einem
/// größeren Rechner oder ein Prozess mit weniger CPUs machte sonst jeden
/// Befehl unbenutzbar, auch unter einem anderen Backend. Arbeitsspeicher und
/// CPUs sind ohne Vorgabe: Leer leitet der Start sie vom Host ab, und eine
/// feste Vorgabe könnte auf einem kleinen Rechner über dem Host liegen.
fn podman_is_well_formed(sandbox: &SandboxRef) -> Result<(), Diagnostic> {
    let podman = &sandbox.podman;
    if let Some(program) = &podman.program
        && !program.is_absolute()
    {
        return Err(out_of_range(
            "sandbox.podman.program",
            &program.display().to_string(),
            "an absolute path, or no value for the search in PATH",
        ));
    }
    resources_are_well_formed("sandbox.podman", podman.memory_mib, podman.cpus)?;
    at_least("sandbox.podman.pids_limit", podman.pids_limit, 64)?;
    between(
        "sandbox.podman.start_timeout_secs",
        podman.start_timeout_secs,
        1,
        600,
    )?;
    if let Some(image) = &podman.image {
        let allowed = if !image_pinned_by_digest(image) {
            Some("a reference pinned by digest, NAME@sha256: and 64 hex digits")
        } else if !image_names_registry(image) {
            Some(
                "a name that starts with its registry, for example \
                 docker.io/library/debian@sha256:...",
            )
        } else {
            None
        };
        if let Some(allowed) = allowed {
            return Err(out_of_range(
                "sandbox.podman.image",
                &format!("{image:?}"),
                allowed,
            ));
        }
    }
    if podman.rootfs == PodmanRootfs::Image && podman.image.is_none() {
        return Err(Diagnostic::builder(CONFIG_003, Severity::Error)
            .why(
                "sandbox.podman.rootfs = \"image\" needs sandbox.podman.image, a local image \
                 pinned by digest (NAME@sha256:...); without it there is no root to start from"
                    .to_owned(),
            )
            .fix(FixAction::ChangeSetting {
                key: "sandbox.podman.rootfs".to_owned(),
                value: "host".to_owned(),
            })
            .build());
    }
    Ok(())
}

/// Der kleinste Arbeitsspeicher einer Sandbox, in MiB.
const MIN_MEMORY_MIB: u64 = 256;

/// Die kleinste Zahl der CPUs einer Sandbox.
const MIN_CPUS: u64 = 1;

/// Arbeitsspeicher und CPUs einer Sandbox unter `group` (die Gruppe der
/// Container-Engine oder der Kernel-Stufe) beim Laden: nur die feste
/// Untergrenze. Die Obergrenze aus dem Host prüft der Start
/// ([`resources_within_host`]).
fn resources_are_well_formed(
    group: &str,
    memory_mib: Option<u64>,
    cpus: Option<u32>,
) -> Result<(), Diagnostic> {
    if let Some(memory_mib) = memory_mib {
        at_least(&format!("{group}.memory_mib"), memory_mib, MIN_MEMORY_MIB)?;
    }
    if let Some(cpus) = cpus {
        at_least(&format!("{group}.cpus"), u64::from(cpus), MIN_CPUS)?;
    }
    Ok(())
}

/// Arbeitsspeicher und CPUs, die unter `group` gesetzt sind, gegen die
/// Obergrenzen aus `host` (HUM-501).
///
/// Das ruft der Start des Backends, das die Gruppe nutzt, nicht das Laden:
/// Ein Wert über diesem Rechner hält nur dieses Backend an, nie die
/// Konfiguration und nie ein anderes Backend. Was der Host nicht nennt
/// (`None`), begrenzt nichts. Leere Werte leitet der Start selbst vom Host
/// ab; sie liegen nie darüber und werden hier nicht geprüft.
///
/// # Errors
///
/// `CONFIG_003` für den ersten Wert über dem Host, mit dem größten Wert,
/// den dieser Host annimmt, als Vorschlag.
pub fn resources_within_host(
    group: &str,
    memory_mib: Option<u64>,
    cpus: Option<u32>,
    host: HostResources,
) -> Result<(), Diagnostic> {
    if let (Some(memory_mib), Some(max)) = (memory_mib, host.memory_mib) {
        within_host(
            &format!("{group}.memory_mib"),
            memory_mib,
            MIN_MEMORY_MIB,
            max,
            "the memory of this host",
        )?;
    }
    if let (Some(cpus), Some(max)) = (cpus, host.cpus) {
        within_host(
            &format!("{group}.cpus"),
            u64::from(cpus),
            MIN_CPUS,
            u64::from(max),
            "the CPUs this daemon may use",
        )?;
    }
    Ok(())
}

/// Die Gruppe der Kernel-Stufe (HUM-464).
const KERNEL_LEVEL: &str = "sandbox.qemu";

/// Die Gruppe [`KERNEL_LEVEL`] der Kernel-Stufe (HUM-464).
///
/// Wie die Gruppe der Container-Engine: geprüft beim Laden gegen die festen
/// Grenzen, gleich welches Backend gewählt ist, gegen den Host erst beim
/// Start dieses Backends; Arbeitsspeicher und CPUs ohne feste Vorgabe. Jeder
/// Pfad ist absolut oder leer; ein relativer hinge vom Arbeitsverzeichnis des
/// Daemons ab. Ob es die Dateien gibt, sagt erst die Prüfung der
/// Voraussetzungen (`SANDBOX_045`), denn eine Datei darf auf jedem Rechner
/// gültig bleiben.
fn kernel_level_is_well_formed(sandbox: &SandboxRef) -> Result<(), Diagnostic> {
    let settings = &sandbox.qemu;
    resources_are_well_formed(KERNEL_LEVEL, settings.memory_mib, settings.cpus)?;
    between(
        &format!("{KERNEL_LEVEL}.start_timeout_secs"),
        settings.start_timeout_secs,
        1,
        600,
    )?;
    let program = "an absolute path, or no value for the search in PATH";
    let paths = [
        (
            "kernel",
            &settings.kernel,
            "an absolute path, or no value for the kernel of this host",
        ),
        (
            "modules",
            &settings.modules,
            "an absolute path, or no value for the modules of the kernel",
        ),
        ("qemu", &settings.qemu, program),
        ("virtiofsd", &settings.virtiofsd, program),
        ("vhost_device_vsock", &settings.vhost_device_vsock, program),
    ];
    for (field, path, allowed) in paths {
        if let Some(path) = path
            && !path.is_absolute()
        {
            return Err(out_of_range(
                &format!("{KERNEL_LEVEL}.{field}"),
                &path.display().to_string(),
                allowed,
            ));
        }
    }
    Ok(())
}

/// Eine Obergrenze, die der Host setzt: Der Vorschlag ist der größte Wert,
/// den dieser Host annimmt, nicht die Vorgabe, die darüber liegen kann.
fn within_host(key: &str, value: u64, min: u64, max: u64, what: &str) -> Result<(), Diagnostic> {
    if value <= max {
        return Ok(());
    }
    Err(Diagnostic::builder(CONFIG_003, Severity::Error)
        .why(format!(
            "{key} = {value} is out of range; allowed is {min} to {max}, {what}"
        ))
        .maybe_fix(crate::value::change_setting(key, max.to_string()))
        .build())
}

/// Ob ein Verweis auf ein Abbild einen Digest trägt: ein Name, `@sha256:` und
/// genau 64 Hex-Ziffern in Kleinbuchstaben. Ein Name ohne Digest könnte unter
/// demselben Namen morgen ein anderes Abbild sein. Der Name besteht nur aus
/// den Zeichen eines OCI-Verweises (Buchstaben, Ziffern, `.`, `_`, `-`, `/`,
/// `:`) und beginnt nicht mit `-`, damit er unverändert in einem Befehl zum
/// Kopieren stehen kann, ohne dass eine Shell darin etwas ausführt, und
/// keiner Kommandozeile als Option gilt.
///
/// Dieselbe Regel gilt für das Abbild der Sandbox beim Laden und für den
/// Verweis, den `humanitl sandbox image pull` nennt (HUM-439).
#[must_use]
pub fn image_pinned_by_digest(image: &str) -> bool {
    let Some((name, digest)) = image.rsplit_once("@sha256:") else {
        return false;
    };
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':'))
        && digest.len() == SHA256_HEX
        && digest
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Ob der Name eines Verweises mit einer Registry beginnt: Der erste Teil vor
/// dem ersten `/` enthält einen Punkt oder einen Port oder ist `localhost`.
/// Einen Kurznamen wie `debian` löst Podman über eine Suchliste auf, die der
/// Daemon nicht schreibt; er stünde also je nach Rechner für ein anderes
/// Abbild (HUM-439).
#[must_use]
pub fn image_names_registry(image: &str) -> bool {
    let name = image.rsplit_once('@').map_or(image, |(name, _)| name);
    name.split_once('/').is_some_and(|(first, _)| {
        first.contains('.') || first.contains(':') || first == "localhost"
    })
}

impl Config {
    /// Prüft alle Wertebereiche und Beziehungen zwischen Feldern.
    ///
    /// Gibt den ersten Verstoß zurück, damit die Meldung eine Ursache nennt und
    /// nicht eine Liste. Wer alles sehen will, behebt den ersten und ruft
    /// erneut.
    ///
    /// Nichts davon hängt vom Rechner ab: Die Obergrenzen aus dem Host für
    /// Arbeitsspeicher und CPUs einer Sandbox prüft der Start des Backends,
    /// das sie nutzt ([`resources_within_host`], HUM-501).
    ///
    /// # Errors
    ///
    /// [`Diagnostic`] mit `CONFIG_003`, sobald ein Wert außerhalb seines
    /// Bereichs liegt oder zwei Werte einander widersprechen, und mit
    /// `CONFIG_012` für eine Testwurzel ohne absoluten Pfad
    /// ([`test_ca_is_absolute`]).
    pub fn validate(&self) -> Result<(), Diagnostic> {
        between("hold.timeout_secs", self.hold.timeout_secs, 1, DAY)?;
        limits_are_well_formed(&self.limits)?;
        recorder_is_well_formed(&self.recorder, &self.limits)?;
        audit_is_well_formed(&self.audit)?;
        resolver_is_well_formed(&self.resolver)?;
        egress_is_well_formed(&self.egress)?;
        upstream_has_a_proxy(self)?;
        at_least(
            "pseudonyms.max_response_bytes",
            self.pseudonyms.max_response_bytes,
            1024,
        )?;
        llm_is_well_formed(&self.llm)?;
        findings_are_well_formed(&self.findings)?;
        sandbox_is_well_formed(&self.sandbox)?;
        podman_is_well_formed(&self.sandbox)?;
        kernel_level_is_well_formed(&self.sandbox)?;
        terminal_is_well_formed(&self.terminal)?;
        agent_is_well_formed(&self.agent)?;
        agent_keys_are_references(&self.agents)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::path::{Path, PathBuf};

    use humanitl_core::FixAction;

    use crate::model::Config;

    fn why_of(config: &Config) -> String {
        match config.validate() {
            Ok(()) => panic!("the config was expected to be invalid"),
            Err(diagnostic) => {
                assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
                diagnostic.why
            }
        }
    }

    #[test]
    fn the_defaults_are_valid() {
        assert!(Config::default().validate().is_ok());
    }

    /// HUM-512: `upstream` nur mit `egress.proxy`; ohne ihn verweigert das
    /// Laden, und der Fix setzt den Frage-Modus zurück.
    #[test]
    fn the_upstream_ask_mode_needs_a_decision_proxy() {
        let mut config = Config::default();
        config.hold.ask_mode = crate::model::AskMode::Upstream;
        let why = why_of(&config);
        assert!(why.contains("egress.proxy is empty"), "{why}");
        let refused = config.validate().unwrap_err();
        assert_eq!(
            refused.fix,
            Some(FixAction::ChangeSetting {
                key: "hold.ask_mode".to_owned(),
                value: "ui".to_owned(),
            })
        );

        config.egress.proxy = Some(url::Url::parse("http://127.0.0.1:8080").unwrap());
        assert!(config.validate().is_ok());
    }

    #[test]
    fn the_decision_proxy_is_plain_http_without_credentials() {
        // HUM-511: `egress.proxy` ist `http://HOST:PORT`; Zugangsdaten,
        // Pfad, TLS zum Proxy und ein relativer CA-Pfad werden abgelehnt.
        let mut config = Config::default();
        config.egress.proxy = Some(url::Url::parse("http://127.0.0.1:8080").unwrap());
        config.egress.proxy_ca = Some(PathBuf::from("/home/u/.mitmproxy/mitmproxy-ca-cert.pem"));
        config.egress.proxy_auth_ref = Some("secret-service:humanitl/egress-proxy".to_owned());
        assert!(config.validate().is_ok());

        // Zugangsdaten in der Adresse erscheinen in keinem Befund, gleich
        // welcher Fehler sonst noch darin steckt.
        for leaking in [
            "https://alice:secret@proxy:3128",
            "http://alice:secret@proxy:3128/path?q=1",
            "socks5://alice:secret@proxy:1080",
            "http://alice@proxy:3128",
            "http://:secret@proxy:3128",
        ] {
            let mut bad = config.clone();
            bad.egress.proxy = Some(url::Url::parse(leaking).unwrap());
            let diagnostic = bad.validate().unwrap_err();
            let shown = format!("{diagnostic:?}");
            assert!(
                !shown.contains("secret") && !shown.contains("alice"),
                "{leaking}: {shown}"
            );
            assert!(
                diagnostic.why.contains("user name or password"),
                "{leaking}"
            );
        }
        for refused in [
            "https://127.0.0.1:8080",
            "http://user:pass@127.0.0.1:8080",
            "http://127.0.0.1:8080/path",
            "socks5://127.0.0.1:1080",
        ] {
            let mut bad = config.clone();
            bad.egress.proxy = Some(url::Url::parse(refused).unwrap());
            let why = why_of(&bad);
            assert!(why.contains("egress.proxy"), "{refused}: {why}");
            assert!(
                !why.contains("pass@"),
                "the password must not be echoed: {why}"
            );
        }

        let mut relative = config.clone();
        relative.egress.proxy_ca = Some(PathBuf::from("mitmproxy-ca-cert.pem"));
        assert!(why_of(&relative).contains("egress.proxy_ca"));

        let mut reference = config.clone();
        reference.egress.proxy_auth_ref = Some("user:pass".to_owned());
        assert!(why_of(&reference).contains("egress.proxy_auth_ref"));

        let mut zero = config;
        zero.egress.proxy_response_timeout_secs = 0;
        assert!(why_of(&zero).contains("egress.proxy_response_timeout_secs"));
    }

    #[test]
    fn recording_retention_defaults_to_180_and_takes_zero_as_never() {
        // HUM-051: Vorgabe 180 Tage, 0 heißt nie löschen, mehr als zehn Jahre
        // bleibt außerhalb.
        let mut config = Config::default();
        assert_eq!(config.recorder.retention_days, 180);
        config.recorder.retention_days = 0;
        assert!(config.validate().is_ok(), "0 means never and is valid");
        config.recorder.retention_days = 3651;
        assert!(why_of(&config).contains("recorder.retention_days = 3651"));
    }

    #[test]
    fn audit_retention_defaults_to_forever_and_stops_at_ten_years() {
        // HUM-157: Vorgabe 0 (für immer), dieselbe Obergrenze wie die
        // Aufzeichnung.
        let mut config = Config::default();
        assert_eq!(config.audit.retention_days, 0);
        config.audit.retention_days = 3650;
        assert!(config.validate().is_ok(), "ten years is the limit");
        config.audit.retention_days = 3651;
        assert!(why_of(&config).contains("audit.retention_days = 3651"));
    }

    #[test]
    fn audit_max_bytes_is_zero_or_two_mebibytes_to_one_tebibyte() {
        // HUM-194: Vorgabe 0 (keine Grenze), sonst 2 MiB bis 1 TiB.
        let mut config = Config::default();
        assert_eq!(config.audit.max_bytes, 0);
        assert!(config.validate().is_ok(), "0 means no cap");
        for allowed in [2_097_152, 1_099_511_627_776] {
            config.audit.max_bytes = allowed;
            assert!(config.validate().is_ok(), "{allowed} is allowed");
        }
        for refused in [1, 1_048_576, 2_097_151, 1_099_511_627_777] {
            config.audit.max_bytes = refused;
            assert!(
                why_of(&config).contains(&format!("audit.max_bytes = {refused}")),
                "{refused} is out of range"
            );
        }
    }

    /// `terminal.prefix` nimmt, was `--prefix` und `--detach-keys` nehmen,
    /// mit denselben Ausnahmen wie vor GitHub #10, und ein unlesbarer Wert
    /// nennt Schlüssel, Wert und Vorgabe (HUM-279).
    #[test]
    fn a_prefix_must_be_a_control_key_or_none() {
        let mut config = Config::default();
        assert_eq!(config.terminal.prefix, "ctrl-b");
        for allowed in [
            "ctrl-a", "ctrl-b", "Ctrl-Z", "ctrl-]", "ctrl-\\", "ctrl-_", "none",
        ] {
            config.terminal.prefix = allowed.to_owned();
            assert!(config.validate().is_ok(), "{allowed} is allowed");
        }
        for refused in [
            "ctrl-[", "ctrl-h", "ctrl-i", "ctrl-j", "ctrl-m", "ctrl-1", "alt-a", "ctrl-",
            "ctrl-ab", "", "a",
        ] {
            config.terminal.prefix = refused.to_owned();
            let diagnostic = config.validate().expect_err(refused);
            assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
            assert!(
                diagnostic.why.contains("terminal.prefix"),
                "{}",
                diagnostic.why
            );
            assert!(
                matches!(
                    &diagnostic.fix,
                    Some(FixAction::ChangeSetting { key, value })
                        if key == "terminal.prefix" && value.contains("ctrl-b")
                ),
                "{:?}",
                diagnostic.fix
            );
        }
        // Der Befund nennt den Grund, warum Enter kein Präfix sein kann.
        config.terminal.prefix = "ctrl-m".to_owned();
        assert!(why_of(&config).contains("Backspace, Tab and Enter"));
    }

    #[test]
    fn a_zero_timeout_is_out_of_range() {
        let mut config = Config::default();
        config.hold.timeout_secs = 0;
        let why = why_of(&config);
        assert!(why.contains("hold.timeout_secs = 0"), "{why}");
        assert!(why.contains("default 300"), "{why}");
    }

    #[test]
    fn a_body_cap_below_a_kibibyte_is_out_of_range() {
        let mut config = Config::default();
        config.limits.hold_body_cap_bytes = 512;
        assert!(why_of(&config).contains("limits.hold_body_cap_bytes = 512"));
    }

    #[test]
    fn the_hold_budget_must_hold_one_body() {
        let mut config = Config::default();
        config.limits.hold_max_bytes = 4096;
        let why = why_of(&config);
        assert!(why.contains("limits.hold_max_bytes"), "{why}");
        assert!(why.contains("hold_body_cap_bytes"), "{why}");
    }

    #[test]
    fn a_passthrough_path_needs_a_leading_slash() {
        let mut config = Config::default();
        config.llm.passthrough_paths = vec!["v1/".to_owned()];
        assert!(why_of(&config).contains("start with /"));
    }

    #[test]
    fn an_ignored_hash_is_a_sha256() {
        let mut config = Config::default();
        config.findings.ignored_hashes = vec!["deadbeef".to_owned()];
        assert!(why_of(&config).contains("64 hex digits"));
    }

    #[test]
    fn a_resolver_override_needs_an_address() {
        let mut config = Config::default();
        config
            .resolver
            .overrides
            .insert("api.example.com".to_owned(), "not-an-ip".to_owned());
        let why = why_of(&config);
        assert!(why.contains("api.example.com"), "{why}");
    }

    #[test]
    fn a_nameserver_reads_as_address_and_port_with_53_as_default() {
        let parsed = |text: &str| {
            super::nameserver_address(text)
                .unwrap()
                .map(|addr| addr.to_string())
        };
        assert_eq!(parsed("127.0.0.1:5353").as_deref(), Some("127.0.0.1:5353"));
        assert_eq!(parsed(" 127.0.0.1 ").as_deref(), Some("127.0.0.1:53"));
        assert_eq!(parsed("[::1]:5353").as_deref(), Some("[::1]:5353"));
        assert_eq!(parsed("::1").as_deref(), Some("[::1]:53"));
        // Leer: kein eigener Server, der Namensdienst des Systems bleibt.
        assert_eq!(parsed(""), None);
        assert!(super::nameserver_address("resolver.lan").is_err());
    }

    /// HUM-562: Was erst der Resolver des Daemons ablehnte, lehnt schon das
    /// Laden ab, mit demselben Satz.
    #[test]
    fn a_nameserver_that_is_no_address_does_not_load() {
        let mut config = Config::default();
        for refused in ["resolver.lan", "127.0.0.1:0"] {
            config.resolver.nameserver = Some(refused.to_owned());
            let why = why_of(&config);
            assert!(why.starts_with("resolver.nameserver is"), "{why}");
            assert!(why.contains(refused), "{why}");
        }
        config.resolver.nameserver = Some("127.0.0.1:5353".to_owned());
        assert!(config.validate().is_ok());
        config.resolver.nameserver = Some(String::new());
        assert!(config.validate().is_ok(), "empty means the system resolver");
    }

    /// HUM-562: Eine Testwurzel ohne absoluten Pfad lädt nicht, mit dem Code
    /// des Starts (`CONFIG_012`) und ohne einen Wert als Vorschlag.
    #[test]
    fn a_relative_test_ca_does_not_load() {
        let mut config = Config::default();
        for relative in ["ca.pem", "./ca.pem", "../ca.pem", "certs/ca.pem"] {
            config.resolver.test_ca = Some(PathBuf::from(relative));
            let refused = config.validate().unwrap_err();
            assert_eq!(refused.code.as_str(), "CONFIG_012", "{relative}");
            assert!(refused.why.contains(relative), "{}", refused.why);
            assert!(refused.why.contains("absolute"), "{}", refused.why);
            assert_eq!(refused.fix, None);
        }
        config.resolver.test_ca = Some(PathBuf::from("/etc/humanitl/test-ca.crt"));
        assert!(
            config.validate().is_ok(),
            "whether the file is there decides the start, not the load"
        );
    }

    #[test]
    fn a_profile_is_a_name_not_a_path() {
        let mut config = Config::default();
        config.sandbox.profile = "../../etc/passwd".to_owned();
        assert!(why_of(&config).contains("without a path separator"));
    }

    fn endpoint(text: &str) -> url::Url {
        text.parse().expect("a well-formed URL")
    }

    #[test]
    fn an_endpoint_speaks_http_or_https() {
        for scheme in [
            "ftp://box.lan/v1",
            "file:///etc/passwd",
            "unix:/run/llm.sock",
        ] {
            let mut config = Config::default();
            config.llm.endpoint = Some(endpoint(scheme));
            let why = why_of(&config);
            assert!(why.contains("llm.endpoint"), "{why}");
            assert!(why.contains(scheme), "{why}");
            assert!(why.contains("http or https"), "{why}");
        }
    }

    #[test]
    fn an_http_and_an_https_endpoint_are_accepted() {
        for scheme in ["http://box.lan:8080/v1", "https://box.lan/v1"] {
            let mut config = Config::default();
            config.llm.endpoint = Some(endpoint(scheme));
            assert!(config.validate().is_ok(), "{scheme}");
        }
    }

    #[test]
    fn a_relative_work_dir_is_rejected() {
        let mut config = Config::default();
        config.sandbox.work_dir = Some(PathBuf::from("projects/nordlicht"));
        let why = why_of(&config);
        assert!(why.contains("sandbox.work_dir"), "{why}");
        assert!(why.contains("projects/nordlicht"), "{why}");
        assert!(why.contains("absolute"), "{why}");
    }

    #[test]
    fn a_work_dir_with_a_parent_segment_is_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        // Existiert und ist absolut; nur das `..` stört.
        let name = dir.path().file_name().expect("a tempdir has a name");
        let sneaky = dir.path().join("..").join(name);
        let mut config = Config::default();
        config.sandbox.work_dir = Some(sneaky.clone());
        let why = why_of(&config);
        assert!(why.contains(&sneaky.display().to_string()), "{why}");
        assert!(why.contains(".."), "{why}");
    }

    #[test]
    fn a_missing_work_dir_is_rejected_with_a_command_to_create_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("not yet");
        let mut config = Config::default();
        config.sandbox.work_dir = Some(missing.clone());
        let diagnostic = config
            .validate()
            .expect_err("a missing directory is invalid");
        assert_eq!(diagnostic.code.as_str(), "CONFIG_003");
        assert!(
            diagnostic.why.contains(&missing.display().to_string()),
            "{}",
            diagnostic.why
        );
        assert!(
            diagnostic.why.contains("existing directory"),
            "{}",
            diagnostic.why
        );
        let Some(FixAction::CopyCommand(command)) = diagnostic.fix else {
            panic!(
                "expected a command that creates the directory, got {:?}",
                diagnostic.fix
            );
        };
        assert_eq!(
            command,
            format!("mkdir -p {}", humanitl_core::shell::shell_path(&missing))
        );
    }

    #[test]
    fn a_work_dir_that_is_a_file_is_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("notes.txt");
        std::fs::write(&file, "x").expect("write");
        let mut config = Config::default();
        config.sandbox.work_dir = Some(file.clone());
        let why = why_of(&config);
        assert!(why.contains(&file.display().to_string()), "{why}");
        assert!(why.contains("not a file"), "{why}");
    }

    #[test]
    fn an_existing_work_dir_is_accepted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut config = Config::default();
        config.sandbox.work_dir = Some(dir.path().to_path_buf());
        assert!(config.validate().is_ok());
    }

    #[test]
    fn a_missing_work_dir_is_named_byte_for_byte_in_the_fix() {
        let fix = |dir: &str| {
            super::work_dir_is_a_directory(Path::new(dir))
                .expect_err("the directory does not exist")
                .fix
        };
        assert_eq!(
            fix("/nonexistent-hum215/it's"),
            Some(FixAction::CopyCommand(
                "mkdir -p '/nonexistent-hum215/it'\\''s'".to_owned()
            ))
        );
        // Zwei Leerzeichen blieben im Block des Befunds nicht stehen
        // (HUM-215); als Bytes geschrieben, legt `mkdir` genau diesen Pfad an.
        assert_eq!(
            fix("/nonexistent-hum215/a  b"),
            Some(FixAction::CopyCommand(
                r"mkdir -p $'/nonexistent-hum215/a\x20\x20b'".to_owned()
            ))
        );
    }

    /// Ein Host mit 4 GiB und zwei CPUs, damit die Obergrenzen aus dem Host
    /// nicht vom Rechner des Tests abhängen (HUM-431).
    const SMALL_HOST: super::HostResources = super::HostResources {
        memory_mib: Some(4096),
        cpus: Some(2),
    };

    fn podman_why(config: &Config) -> String {
        let err = config
            .validate()
            .expect_err("the podman setting is out of range");
        assert_eq!(err.code.as_str(), "CONFIG_003", "{}", err.why);
        err.why
    }

    #[test]
    fn podman_lower_bounds_hold_whatever_the_backend() {
        type Case = (&'static str, fn(&mut Config));
        let cases: [Case; 5] = [
            ("sandbox.podman.memory_mib", |c| {
                c.sandbox.podman.memory_mib = Some(255);
            }),
            ("sandbox.podman.cpus", |c| c.sandbox.podman.cpus = Some(0)),
            ("sandbox.podman.pids_limit", |c| {
                c.sandbox.podman.pids_limit = 63;
            }),
            ("sandbox.podman.start_timeout_secs", |c| {
                c.sandbox.podman.start_timeout_secs = 0;
            }),
            ("sandbox.podman.program", |c| {
                c.sandbox.podman.program = Some(PathBuf::from("bin/podman"));
            }),
        ];
        for (key, set) in cases {
            let mut config = Config::default();
            set(&mut config);
            assert!(podman_why(&config).contains(key), "{key}");
        }
        // Die Grenzen selbst sind erlaubt.
        let mut config = Config::default();
        config.sandbox.podman.memory_mib = Some(256);
        config.sandbox.podman.cpus = Some(1);
        config.sandbox.podman.pids_limit = 64;
        config.sandbox.podman.start_timeout_secs = 600;
        config.validate().expect("the bounds are inside");
    }

    /// Kein Wert über dem Host macht die Konfiguration unladbar, gleich
    /// welches Backend gewählt ist (HUM-501): Arbeitsspeicher und CPUs über
    /// jedem Rechner laden, für beide Gruppen. Mutationsbeweis: prüft das
    /// Laden die Obergrenzen aus dem Host wieder, wird dieser Test rot.
    #[test]
    fn resources_over_any_host_load_whatever_the_backend() {
        // TOML trägt höchstens `i64::MAX`; das liegt über jedem Rechner.
        let text = ["sandbox.podman", super::KERNEL_LEVEL]
            .map(|group| {
                format!(
                    "[{group}]\nmemory_mib = {}\ncpus = {}\n",
                    i64::MAX,
                    u32::MAX
                )
            })
            .concat();
        for backend in crate::SandboxBackendName::ALL {
            let mut config: Config = toml::from_str(&text).expect("the schema");
            assert_eq!(config.sandbox.podman.cpus, Some(u32::MAX));
            config.sandbox.backend = backend;
            config
                .validate()
                .expect("the host bounds belong to the start of the backend");
        }
    }

    /// Die Obergrenzen aus dem Host, die der Start eines Backends prüft: der
    /// erste Wert darüber mit seinem Schlüssel, und der Vorschlag ist der
    /// größte Wert, den dieser Host annimmt (HUM-501).
    #[test]
    fn upper_bounds_come_from_the_host() {
        let group = super::KERNEL_LEVEL;
        let within = |memory, cpus| super::resources_within_host(group, memory, cpus, SMALL_HOST);
        let err = within(Some(4097), Some(3)).expect_err("over the host");
        assert_eq!(err.code.as_str(), "CONFIG_003");
        assert!(
            err.why.contains(&format!("{group}.memory_mib = 4097")),
            "{}",
            err.why
        );
        assert!(err.why.contains("the memory of this host"), "{}", err.why);
        assert_eq!(
            err.fix,
            Some(FixAction::ChangeSetting {
                key: format!("{group}.memory_mib"),
                value: "4096".to_owned(),
            })
        );
        let err = within(Some(4096), Some(3)).expect_err("too many CPUs");
        assert!(
            err.why.contains(&format!("{group}.cpus = 3")),
            "{}",
            err.why
        );
        assert!(
            err.why.contains("the CPUs this daemon may use"),
            "{}",
            err.why
        );
        assert_eq!(
            err.fix,
            Some(FixAction::ChangeSetting {
                key: format!("{group}.cpus"),
                value: "2".to_owned(),
            })
        );
        within(Some(4096), Some(2)).expect("exactly the host");
        within(None, None).expect("derived values are never checked");
        // Ein Host, der sich nicht lesen lässt, setzt keine Obergrenze.
        super::resources_within_host(
            group,
            Some(1 << 30),
            Some(4096),
            super::HostResources {
                memory_mib: None,
                cpus: None,
            },
        )
        .expect("no bound without a readable host");
    }

    #[test]
    fn an_image_must_be_pinned_by_digest_and_is_required_for_rootfs_image() {
        let digest = "a".repeat(64);
        let mut config = Config::default();
        config.sandbox.podman.rootfs = crate::PodmanRootfs::Image;
        assert!(podman_why(&config).contains("sandbox.podman.image"));
        // Der Fix setzt die Wurzel des Rechners, ohne Anführungszeichen, so,
        // wie `humanitl config set` ihn nimmt (HUM-503).
        let err = config.validate().expect_err("an image root without image");
        let Some(humanitl_core::diagnostics::FixAction::ChangeSetting { key, value }) = err.fix
        else {
            panic!("no ChangeSetting fix: {:?}", err.fix);
        };
        assert!(key.ends_with(".rootfs"), "{key}");
        assert_eq!(value, "host");
        let field = crate::schema::field(&key).expect("a leaf");
        let parsed = crate::value::parse_value(field, &value).expect("the fix parses");
        crate::value::check_value(field, &parsed).expect("the fix is a valid value");
        for unsafe_name in [
            format!("docker.io/$(id)/x@sha256:{digest}"),
            format!("docker.io/x;id@sha256:{digest}"),
            format!("docker.io/x`id`@sha256:{digest}"),
            format!("docker.io/x y@sha256:{digest}"),
            format!("--authfile=a.b/x@sha256:{digest}"),
        ] {
            assert!(
                !super::image_pinned_by_digest(&unsafe_name),
                "{unsafe_name}"
            );
        }
        // Ein Kurzname liefe über die Suchliste der Engine; eine
        // eingestellte Wurzel nennt ihre Registry. `None` heißt angenommen.
        for (image, refused_for) in [
            ("docker.io/library/alpine:3.20".to_owned(), Some("sha256")),
            (format!("alpine@sha256:{}", "a".repeat(63)), Some("sha256")),
            (format!("alpine@sha256:{}", "A".repeat(64)), Some("sha256")),
            (format!("@sha256:{digest}"), Some("sha256")),
            (format!("alpine@sha512:{digest}"), Some("sha256")),
            (format!("a@b@sha256:{digest}"), Some("sha256")),
            (format!("alpine@sha256:{digest}"), Some("registry")),
            (format!("library/alpine@sha256:{digest}"), Some("registry")),
            (format!("docker.io/library/alpine@sha256:{digest}"), None),
            (format!("localhost:5000/alpine@sha256:{digest}"), None),
        ] {
            config.sandbox.podman.image = Some(image.clone());
            match refused_for {
                Some(word) => assert!(podman_why(&config).contains(word), "{image}"),
                None => config.validate().expect(&image),
            }
        }
    }

    /// Die Gruppe der Kernel-Stufe hat dieselben festen Grenzen wie die der
    /// Engine, gleich welches Backend gewählt ist, und nur absolute Pfade
    /// (HUM-464). Die Obergrenzen aus dem Host prüft der Start (HUM-501).
    #[test]
    fn kernel_level_bounds_and_paths_hold_whatever_the_backend() {
        fn group(config: &mut Config) -> &mut crate::QemuConfig {
            &mut config.sandbox.qemu
        }
        type Case = (&'static str, fn(&mut Config));
        let cases: [Case; 6] = [
            ("memory_mib", |c| group(c).memory_mib = Some(255)),
            ("cpus", |c| group(c).cpus = Some(0)),
            ("start_timeout_secs", |c| group(c).start_timeout_secs = 601),
            ("kernel", |c| {
                group(c).kernel = Some(PathBuf::from("vmlinuz"));
            }),
            ("modules", |c| {
                group(c).modules = Some(PathBuf::from("lib/mod"));
            }),
            ("vhost_device_vsock", |c| {
                group(c).vhost_device_vsock = Some(PathBuf::from("bin/v"));
            }),
        ];
        for backend in [
            crate::SandboxBackendName::Auto,
            crate::SandboxBackendName::Qemu,
        ] {
            for (field, set) in cases {
                let mut config = Config::default();
                config.sandbox.backend = backend;
                set(&mut config);
                let key = format!("{}.{field}", super::KERNEL_LEVEL);
                assert!(podman_why(&config).contains(&key), "{key}");
            }
        }
        let mut config = Config::default();
        let settings = group(&mut config);
        settings.memory_mib = Some(256);
        settings.cpus = Some(1);
        settings.start_timeout_secs = 1;
        settings.kernel = Some(PathBuf::from("/boot/vmlinuz"));
        settings.modules = Some(PathBuf::from("/usr/lib/modules/7"));
        config.validate().expect("the bounds are inside");
    }

    #[test]
    fn mem_total_is_read_in_mib() {
        let text = "MemTotal:       16318224 kB\nMemFree:  1 kB\n";
        assert_eq!(super::mem_total_mib(text), Some(15935));
        assert_eq!(super::mem_total_mib("MemFree: 1 kB\n"), None);
    }

    /// Jeder `ChangeSetting`-Fix setzt einen Wert, den `humanitl config set`
    /// so annimmt, wie er dasteht (HUM-503), hier für einen ungültigen Namen
    /// eines Sandbox-Profils; die Wurzel der Container-Engine prüft
    /// `an_image_must_be_pinned_by_digest_and_is_required_for_rootfs_image`.
    /// Mutationsbeweis: mit Anführungszeichen scheitert die Prüfung des
    /// Werts.
    #[test]
    fn every_change_setting_fix_is_a_value_config_set_takes() {
        let mut profile = Config::default();
        profile.sandbox.profile = "a/b".to_owned();
        let mut prefix = Config::default();
        prefix.terminal.prefix = "ctrl-ab".to_owned();
        for (config, key, expected) in [
            (profile, "sandbox.profile", "default"),
            (prefix, "terminal.prefix", "ctrl-b"),
        ] {
            let err = config.validate().expect_err("out of range");
            let Some(humanitl_core::diagnostics::FixAction::ChangeSetting { key: got, value }) =
                err.fix
            else {
                panic!("{key}: no ChangeSetting fix: {:?}", err.fix);
            };
            assert_eq!((got.as_str(), value.as_str()), (key, expected));
            let field = crate::schema::field(key).expect("a leaf");
            let parsed = crate::value::parse_value(field, &value).expect("the fix parses");
            crate::value::check_value(field, &parsed).expect("the fix is a valid value");
        }
    }

    /// GitHub #199: a key pasted into `agents.<id>.api_key_ref` instead of a
    /// reference is refused, and the refusal never repeats it. Mutation
    /// proof: the found text in the refusal turns this red.
    #[test]
    fn an_agent_key_ref_that_is_the_key_itself_is_refused_without_echo() {
        const KEY: &str = "sk-ant-pasted-0123456789abcdef";
        let mut config = Config::default();
        config.agents.claude.api_key_ref = Some(KEY.to_owned());
        let refused = config.validate().unwrap_err();
        assert_eq!(refused.code.as_str(), "CONFIG_003");
        assert!(
            refused.why.contains("agents.claude.api_key_ref"),
            "{}",
            refused.why
        );
        assert!(!refused.why.contains(KEY), "{}", refused.why);
        assert!(!format!("{refused:?}").contains(KEY));
        config.agents.claude.api_key_ref = Some("file:agent-claude".to_owned());
        assert!(config.validate().is_ok());
    }
}
