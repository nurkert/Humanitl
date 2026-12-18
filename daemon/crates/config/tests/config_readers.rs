//! Das Register der Leser: jeder Schema-Pfad steht hier genau einmal.
//!
//! `docs/CONFIG.md` entsteht aus dem Schema und kann deshalb keinen Schlüssel
//! vergessen. Über die **Wirkung** eines Schlüssels sagt der Generator von sich
//! aus nichts, und ein Schlüssel, der beschrieben, geprüft und von niemandem
//! gelesen wird, sieht von außen aus wie ein wirksamer (HUM-101). Sieben solche
//! Fälle standen im Dokument, zwei davon sagten Ressourcengrenzen zu, die es
//! nicht gab.
//!
//! Eine Heuristik über den Feldnamen taugt dafür nicht: `env` trifft im
//! Repository 244-mal, `profile` 464-mal, `timeout_secs` ist Teilzeichenkette
//! von vier Schlüsseln, `enabled` ist zweimal vergeben (`findings.enabled`,
//! `agent.briefing.enabled`), ein Doku-Kommentar zählt als Treffer, und
//! `humanitl config get` liest über serde ohnehin jeden Schlüssel. Eine solche
//! Suche fände weder zuverlässig noch träfe sie den Unterschied zwischen
//! „wirkt" und „wird serialisiert".
//!
//! Deshalb dieses Register: eine Zeile je Pfad, genau eine Einstufung, von Hand
//! gepflegt wie das Diagnostik-Register. `effective` ist die Behauptung eines
//! Menschen, keine Messung — das ist Absicht. Das Register soll den
//! **vergessenen** Schlüssel finden; wer beim Anlegen „wirkt" schreibt, ohne zu
//! verdrahten, hat nicht übersehen, sondern gelogen.
//!
//! Wer ein Feld hinzufügt, hängt hier eine Zeile an. Wer eine Zeile
//! `pending(HUM-xxx)` schreibt, setzt dieselbe Kennung als `x-pending-issue` an
//! das Feld in `src/model.rs`; von dort holt sie der Generator in die Spalte
//! „Wirkung" von `docs/CONFIG.md`.
//!
//! **Wo das Register aufhört.** Eine Zeile deckt einen Blattpfad des Schemas,
//! und Blätter findet [`humanitl_config::schema`] über `properties`. Drei
//! Dinge liegen damit außerhalb, und alle drei sind hier abgesichert, statt
//! stillschweigend zu fehlen:
//!
//! 1. **Behälter.** Die Schlüssel *in* einer freien Tabelle (`sandbox.env`,
//!    `resolver.overrides`) und die Elemente einer Liste sind keine Blätter;
//!    der Behälter selbst trägt die Zeile, und seine Einstufung gilt für alles
//!    darin. Das reicht, solange darin Skalare stehen.
//!    `the_schema_hides_no_leaf_from_the_walk` wird rot, sobald jemand eine
//!    Struktur in einen Behälter legt — dann muss die Grenze neu gezogen
//!    werden. Geprüft wird dabei nicht nur die erste Ebene:
//!    `Vec<Enum mit Struktur-Varianten>` legt die Felder unter
//!    `items.oneOf[].properties` und `BTreeMap<String, Vec<Struktur>>` zwei
//!    Behälter tief; beide Formen kämen an einer Prüfung vorbei, die nur den
//!    Knoten direkt unter dem Behälter ansieht.
//! 2. **Zusammengelegte Strukturen.** `#[serde(flatten)]` erzeugt bei diesem
//!    Generator **kein** `allOf`: `inline_subschemas` schmilzt die Felder in
//!    die `properties` des Elternknotens, und sie erscheinen als gewöhnliche
//!    Blätter. Nachgemessen mit einem `flatten` in `Experimental`: Der
//!    Vollständigkeitstest nennt es als `experimental.enabled` ohne
//!    Registerzeile. Der Riegel gegen `allOf`, `anyOf` und `$ref` in
//!    `the_schema_hides_no_leaf_from_the_walk` bleibt trotzdem stehen — er
//!    fängt den Tag ab, an dem jemand `inline_subschemas` abschaltet und die
//!    Felder wieder hinter einem Verweis verschwinden.
//! 3. **Aliase.** `alias::ALIASES` steht neben dem Schema, nicht darin.
//!    `every_alias_leads_to_a_registered_key` hält fest, dass jeder Alias auf
//!    ein registriertes Blatt zeigt und selbst keines ist; ein Schlüssel, den
//!    es nur unter seinem alten Namen gäbe, fiele damit auf.
//!
//! Entfallene Schlüssel (`alias::RETIRED`) stehen mit Absicht **nicht** im
//! Register: Sie sind keine Einstellung mehr, sondern eine Warnung beim Laden.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use humanitl_config::pending::Readiness;
use humanitl_config::{Config, alias, schema};
use serde_json::Value;

/// Das Register. Sortiert wie `schema::leaf_paths()`, eine Zeile je Blattpfad.
///
/// `effective`: Der Schlüssel wird gelesen und wirkt.
/// `pending(HUM-xxx)`: Er hat heute keinen Leser; das genannte Issue
/// entscheidet ihn, durch Einbau oder durch Streichung. Jeder solche Eintrag
/// trägt darüber einen Satz, warum.
const REGISTER: &[(&str, &str)] = &[
    ("agent.adapter", "effective"),
    ("agent.briefing.enabled", "effective"),
    ("agent.command", "effective"),
    // Gelesen von `effective_source` im Start, in der Vorprüfung, im Status
    // und im Doctor (ADR-0023, HUM-518); `credential_writeback` vom Start
    // einer Sitzung mit einem Agenten aus dem Depot, der den Wächter der
    // Rückschrift einschaltet (HUM-520); `inference` von Start, Vorprüfung,
    // Durchreiche und Hinweis auf Cloud-Inferenz (GitHub #112);
    // `api_key_ref` von der Auflösung eines Starts, die den eigenen Schlüssel
    // eines Agenten vor `llm.api_key_ref` setzt, und vom Status (GitHub #199);
    // `install` von der Vorbereitung eines Wartungslaufs und vom Status
    // (GitHub #202); `auto_update` von der Runde der automatischen Updates
    // und vom Status (GitHub #203); `options.*` vom Adapter, der seine Optionen erklärt, beim Rendern
    // seiner Dateien und in der Vorprüfung (GitHub #199, vorher
    // `agent.pi.web_access`, HUM-309).
    ("agents.agy.api_key_ref", "effective"),
    ("agents.agy.auto_update", "effective"),
    ("agents.agy.credential_writeback", "effective"),
    ("agents.agy.inference", "effective"),
    ("agents.agy.install", "effective"),
    ("agents.agy.options.*", "effective"),
    ("agents.agy.source", "effective"),
    // Die Vorgabe der automatischen Updates (GitHub #203).
    ("agents.auto_update", "effective"),
    ("agents.claude.api_key_ref", "effective"),
    ("agents.claude.auto_update", "effective"),
    ("agents.claude.credential_writeback", "effective"),
    ("agents.claude.inference", "effective"),
    ("agents.claude.install", "effective"),
    ("agents.claude.options.*", "effective"),
    ("agents.claude.source", "effective"),
    ("agents.codex.api_key_ref", "effective"),
    ("agents.codex.auto_update", "effective"),
    ("agents.codex.credential_writeback", "effective"),
    ("agents.codex.inference", "effective"),
    ("agents.codex.install", "effective"),
    ("agents.codex.options.*", "effective"),
    ("agents.codex.source", "effective"),
    // Gelesen vom Start einer Sitzung aus dem Depot, die einen abweichenden
    // Stand der Verschlüsselung nachzieht, und vom Status (HUM-523).
    ("agents.encrypt_credentials", "effective"),
    ("agents.opencode.api_key_ref", "effective"),
    ("agents.opencode.auto_update", "effective"),
    ("agents.opencode.credential_writeback", "effective"),
    ("agents.opencode.inference", "effective"),
    ("agents.opencode.install", "effective"),
    ("agents.opencode.options.*", "effective"),
    ("agents.opencode.source", "effective"),
    ("agents.pi.api_key_ref", "effective"),
    ("agents.pi.auto_update", "effective"),
    ("agents.pi.credential_writeback", "effective"),
    ("agents.pi.inference", "effective"),
    ("agents.pi.install", "effective"),
    ("agents.pi.options.*", "effective"),
    ("agents.pi.source", "effective"),
    ("agents.source", "effective"),
    // Gelesen in `humanitld` beim Öffnen des Audit-Schreibers (HUM-050).
    ("audit.anchor_every", "effective"),
    ("audit.fsync_every", "effective"),
    // Gelesen vom täglichen Lauf der Aufbewahrung in `humanitld`, derselbe
    // wie für `audit.retention_days` (HUM-194).
    ("audit.max_bytes", "effective"),
    // Löschen bricht die Kette absichtlich, und im MVP löscht niemand: `0`
    // heißt „für immer" und ist das Einzige, was heute wirkt. Die Löschung
    // mit dokumentierter Lücke ist HUM-157; HUM-051 hat sie nicht gebaut.
    ("audit.retention_days", "effective"),
    // Gelesen in `humanitld` beim Bau des Egress des Handlers
    // (`humanitl_proxy::egress::from_config`), von `EgressCheck` und von der
    // Doctor-Zeile (HUM-511).
    ("egress.proxy", "effective"),
    ("egress.proxy_auth_ref", "effective"),
    ("egress.proxy_ca", "effective"),
    ("egress.proxy_resolve", "effective"),
    ("egress.proxy_response_timeout_secs", "effective"),
    ("experimental.h2_upstream", "effective"),
    ("findings.email_allow_domains", "effective"),
    ("findings.enabled", "effective"),
    ("findings.ignored_hashes", "effective"),
    ("findings.user_terms", "effective"),
    ("hold.ask_mode", "effective"),
    ("hold.hard_block_checksum_secrets", "effective"),
    ("hold.timeout_secs", "effective"),
    ("limits.body_timeout_secs", "effective"),
    ("limits.connect_timeout_secs", "effective"),
    ("limits.event_buffer", "effective"),
    ("limits.header_timeout_secs", "effective"),
    ("limits.hold_body_cap_bytes", "effective"),
    ("limits.hold_max_bytes", "effective"),
    ("limits.hold_max_flows", "effective"),
    ("limits.max_client_connections", "effective"),
    ("limits.max_decompress_ratio", "effective"),
    ("limits.preview_cap_bytes", "effective"),
    ("limits.recorder_max_body_bytes", "effective"),
    // Gelesen in `FlowRegistry::new`: so viele abgeschlossene Flows behält
    // die Registry (HUM-556).
    ("limits.registry_max_finished_flows", "effective"),
    // Gelesen in `SandboxService::agent_key` beim Start einer Sitzung: Der
    // Schlüssel geht als Datei in die Sandbox, und `IpcServer::probe_key`
    // gibt ihn der Probe, wenn sie ihn verlangt (HUM-140).
    // Gelesen beim Laden: Der Eintrag, den `llm.active` nennt, liefert die
    // flachen Schlüssel darunter (`servers::project`, HUM-289).
    ("llm.active", "effective"),
    ("llm.api_key_ref", "effective"),
    // Gelesen in der Oberfläche: `SetupHost` spricht den gespeicherten
    // Modellserver nur mit diesem Schalter von selbst an (GitHub #206).
    ("llm.check_on_setup", "effective"),
    // Gelesen vom Tor des Starts (`humanitl_ipc::cloud::gate`), von der
    // Durchreiche (`inference::session_passthrough`), von `LlmServers` und
    // vom Doctor (GitHub #113).
    ("llm.cloud", "effective"),
    ("llm.endpoint", "effective"),
    ("llm.models", "effective"),
    ("llm.passthrough_paths", "effective"),
    // Gelesen beim Laden: Der Eintrag, den `llm.server` nennt, geht dem
    // aktiven vor und liefert die flachen Schlüssel der Sitzung; ein Name
    // ohne Eintrag lässt den Start ablehnen (`servers::project`,
    // `SessionResolver::resolve`, HUM-400).
    ("llm.server", "effective"),
    // Die Einträge tragen dieselben drei Felder wie die flachen Schlüssel
    // und haben deren Leser: Der aktive wird beim Laden zu ihnen (HUM-289).
    ("llm.servers", "effective"),
    // Der Rücktausch von Pseudonymen kommt mit HUM-079; bis dahin puffert
    // niemand eine Antwort dafür.
    ("pseudonyms.max_response_bytes", "pending(HUM-079)"),
    ("pseudonyms.translate_responses", "pending(HUM-079)"),
    ("recorder.inline_max_bytes", "effective"),
    ("recorder.retention_days", "effective"),
    ("resolver.cache_ttl_secs", "effective"),
    // Gelesen in `ResolverPort::from_config`: gesetzt, fragt `HickoryResolver`
    // nur diesen Server (HUM-115); ESC-3 beweist damit host-seitig, dass vor
    // einer Entscheidung kein Name aufgelöst wird.
    ("resolver.nameserver", "effective"),
    ("resolver.overrides", "effective"),
    ("resolver.prefer", "effective"),
    ("resolver.test_ca", "effective"),
    // Gelesen bei jedem Start und jeder Vorschau über
    // `humanitl_sandbox::choose_backend` (`SandboxService`, `humanitl
    // sandbox run`), HUM-431.
    ("sandbox.backend", "effective"),
    ("sandbox.env", "effective"),
    // Gelesen an derselben Stelle wie `sandbox.backend`: Liegt das Backend
    // darunter, lehnt der Start mit `SANDBOX_035` ab (HUM-431).
    ("sandbox.min_isolation", "effective"),
    // Gelesen in `SandboxService::start`, wenn der Start keinen Modus nennt
    // (HUM-350), und in `humanitl run` für die Anfrage.
    ("sandbox.mode", "effective"),
    // Die Gruppe `sandbox.podman` legt HUM-431 an; der Podman-Adapter liest
    // sie (HUM-433): `program` bei der Suche, `runtime` (nur `crun`; den
    // früheren Wert lehnt das Laden ab, HUM-464) und `rootfs` vor dem Plan, `memory_mib`, `cpus` und
    // `pids_limit` als Grenzen der Zeile, `start_timeout_secs` als Frist bis
    // zum Bericht. `image` ist mit `rootfs = "image"` die Wurzel, die der Plan
    // vor jedem Start über ihren Digest prüft, und ohne Verweis das, was
    // `humanitl sandbox image pull` zieht (HUM-439).
    ("sandbox.podman.cpus", "effective"),
    ("sandbox.podman.image", "effective"),
    ("sandbox.podman.memory_mib", "effective"),
    ("sandbox.podman.pids_limit", "effective"),
    ("sandbox.podman.program", "effective"),
    ("sandbox.podman.rootfs", "effective"),
    ("sandbox.podman.runtime", "effective"),
    ("sandbox.podman.start_timeout_secs", "effective"),
    ("sandbox.profile", "effective"),
    // Die Gruppe der Kernel-Stufe legt HUM-464 an; der Adapter liest sie
    // seit HUM-444: die Pfade und `kernel`, `modules` bei der Prüfung der
    // Voraussetzungen vor jedem Start, `cpus` und `memory_mib` in der Zeile
    // der Maschine, `start_timeout_secs` als Frist bis zum Bericht des Gasts.
    // Zugelassen ist die Stufe seit HUM-449.
    ("sandbox.qemu.cpus", "effective"),
    ("sandbox.qemu.kernel", "effective"),
    ("sandbox.qemu.memory_mib", "effective"),
    ("sandbox.qemu.modules", "effective"),
    ("sandbox.qemu.qemu", "effective"),
    ("sandbox.qemu.start_timeout_secs", "effective"),
    ("sandbox.qemu.vhost_device_vsock", "effective"),
    ("sandbox.qemu.virtiofsd", "effective"),
    ("sandbox.work_dir", "effective"),
    ("sandbox.work_mode", "effective"),
    // Gelesen in jedem Anschluss an das Terminal einer Sitzung, wenn
    // `--prefix` fehlt: `sandbox attach`, `run -- CMD`, `go`
    // (`cmd/attach.rs`, GitHub #10). Daemon und Oberfläche lesen beide nicht.
    // `terminal.bell_on_hold` liest derselbe Anschluss, bevor er die Glocke
    // für neu gehaltene Anfragen einschaltet (GitHub #12).
    ("terminal.bell_on_hold", "effective"),
    ("terminal.direct_keys", "effective"),
    // Gelesen in `humanitl go`, wenn sein Terminal mit `SIGHUP` geht
    // (`cmd/run.rs`, GitHub #13). `run`, Daemon und Oberfläche lesen ihn nicht.
    ("terminal.on_close", "effective"),
    ("terminal.prefix", "effective"),
    // Gelesen in `humanitl go`, bevor die Ladeanimation startet
    // (`cmd/run.rs`, HUM-496). Daemon und Oberfläche lesen ihn nicht.
    ("terminal.splash", "effective"),
    // Gelesen in `humanitl sessions watch` (`cmd/sessions/status.rs`,
    // GitHub #146): `plain` schreibt eine Zeile je Änderung wie `--plain`.
    // Die freie Zeile im Terminal einer Sitzung liest ihn mit 1.3b.
    ("terminal.status_line", "effective"),
    // Gelesen in `humanitld` und `build_llm_probe` über
    // `TrustAnchors::configured`, bevor ein Verbindungsstapel steht (HUM-257).
    ("tls.trust_system_store", "effective"),
    ("ui.language", "effective"),
    // Gelesen in der Oberfläche: `notificationsEnabled` folgt `configProvider`,
    // der `GetConfig` fragt (HUM-069).
    ("ui.notifications", "effective"),
    // Gelesen in `humanitl sessions watch` (`cmd/sessions/status.rs`,
    // GitHub #146): nimmt Felder aus der Statuszeile, ordnet nie um.
    ("ui.status_fields", "effective"),
    // Gelesen in `SandboxService::launch`, wenn das Terminal der Sitzung
    // entsteht: `TerminalHub::notice` schweigt ohne diesen Schalter
    // (HUM-042).
    ("ui.terminal_notices", "effective"),
    // Gelesen in der Oberfläche: `themeModeProvider` startet aus dem Wert, den
    // `configProvider` meldet, und folgt ihm (HUM-069).
    ("ui.theme", "effective"),
    // Gelesen im Update-RPC (`humanitl_ipc::update`), bevor eine Frage ohne
    // `force` zu GitHub geht (HUM-382).
    ("update.check", "effective"),
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// Das Register als Abbildung, mit der Prüfung, dass jede Zeile lesbar ist.
fn register() -> BTreeMap<&'static str, Readiness> {
    let mut out = BTreeMap::new();
    for (path, text) in REGISTER {
        let Some(readiness) = Readiness::parse(text) else {
            panic!(
                "{path} has the unreadable entry {text:?}; \
                 write either effective or pending(HUM-xxx)"
            );
        };
        assert!(
            out.insert(*path, readiness).is_none(),
            "{path} appears twice in the register"
        );
    }
    out
}

/// Was zwischen Schema und Register auseinandergeht.
///
/// Links die Pfade, die das Schema kennt und das Register nicht; rechts die
/// Zeilen, die keinen Pfad mehr haben. Eine reine Funktion, damit der Fall
/// „ein Feld mehr" auch ohne ein zweites Schema prüfbar ist.
fn drift<'a>(
    schema_paths: &BTreeSet<&'a str>,
    register_paths: &BTreeSet<&'a str>,
) -> (Vec<&'a str>, Vec<&'a str>) {
    let missing = schema_paths.difference(register_paths).copied().collect();
    let stale = register_paths.difference(schema_paths).copied().collect();
    (missing, stale)
}

#[test]
fn every_schema_path_has_a_register_line() {
    let register = register();
    let register_paths: BTreeSet<&str> = register.keys().copied().collect();
    let (missing, stale) = drift(&schema::leaf_paths(), &register_paths);
    assert!(
        missing.is_empty(),
        "the schema has {} key(s) without a register line: {missing:?}; \
         add one line each to REGISTER in tests/config_readers.rs",
        missing.len()
    );
    assert!(
        stale.is_empty(),
        "the register names {} key(s) the schema does not have: {stale:?}",
        stale.len()
    );
}

#[test]
fn a_new_schema_path_without_a_register_line_is_named() {
    // Die Probe des Registers selbst: ein Pfad, den das Schema kennt und das
    // Register nicht, muss beim Namen genannt werden. Ohne diesen Fall prüfte
    // `every_schema_path_has_a_register_line` nur sich selbst.
    let register = register();
    let register_paths: BTreeSet<&str> = register.keys().copied().collect();
    let mut with_extra = schema::leaf_paths();
    with_extra.insert("limits.new_shiny_cap_bytes");
    let (missing, stale) = drift(&with_extra, &register_paths);
    assert_eq!(missing, vec!["limits.new_shiny_cap_bytes"]);
    assert!(stale.is_empty(), "{stale:?}");

    // Und andersherum: eine Zeile ohne Feld fällt genauso auf.
    let mut with_gone: BTreeSet<&str> = schema::leaf_paths();
    assert!(with_gone.remove("hold.timeout_secs"));
    let (missing, stale) = drift(&with_gone, &register_paths);
    assert!(missing.is_empty(), "{missing:?}");
    assert_eq!(stale, vec!["hold.timeout_secs"]);
}

#[test]
fn the_register_and_the_schema_agree_on_every_entry() {
    let register = register();
    for field in schema::leaves() {
        let Some(expected) = register.get(field.path.as_str()) else {
            panic!("{} has no register line", field.path);
        };
        assert_eq!(
            &field.readiness, expected,
            "{}: the register says {expected} and the schema says {}; \
             the entry and x-pending-issue in src/model.rs must be the same",
            field.path, field.readiness
        );
    }
}

#[test]
fn the_register_is_sorted_like_the_schema() {
    // Sortiert heißt: eine neue Zeile hat genau einen Platz, und zwei Agenten,
    // die je ein Feld anlegen, kollidieren nicht in derselben Zeile.
    let mut sorted: Vec<&str> = REGISTER.iter().map(|(path, _)| *path).collect();
    let listed = sorted.clone();
    sorted.sort_unstable();
    assert_eq!(listed, sorted, "the register is out of order");
}

/// Ob eine Zeile der Issue-Tabelle einer Sprint-Datei mit `row` beginnt,
/// zum Beispiel `| HUM-433 |`.
fn sprint_tables_list(row: &str) -> bool {
    sprint_files().iter().any(|file| {
        std::fs::read_to_string(file)
            .expect("read a sprint file")
            .lines()
            .any(|line| line.starts_with(row))
    })
}

/// Die Sprint-Dateien unter `backlog/`, sortiert.
fn sprint_files() -> Vec<PathBuf> {
    let backlog = repo_root().join("backlog");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&backlog)
        .expect("read backlog/")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            let is_markdown = path.extension().is_some_and(|extension| extension == "md");
            let is_sprint = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("sprint-"));
            is_markdown && is_sprint
        })
        .collect();
    files.sort();
    files
}

/// Der Abschnitt eines Issues aus den Sprint-Dateien, also alles zwischen
/// seiner Überschrift und der nächsten.
fn issue_section(issue: &str) -> Option<String> {
    let heading = format!("## {issue} ");
    for file in sprint_files() {
        let text = std::fs::read_to_string(&file).expect("read a sprint file");
        let Some(start) = text.find(&heading) else {
            continue;
        };
        let rest = &text[start..];
        let end = rest[1..]
            .find("\n## ")
            .map_or(rest.len(), |offset| offset + 1);
        return Some(rest[..end].to_owned());
    }
    None
}

#[test]
fn every_pending_entry_points_at_an_issue_that_names_the_key() {
    // Ein Verweis, der ins Leere geht, ist schlechter als keiner: Genau daran
    // krankte die Warnzeile zu `resolver.test_ca`, die auf HUM-024 zeigte, ohne
    // dass HUM-024 den Schlüssel je genannt hätte.
    //
    // Die Zeile in `BACKLOG.md` allein reicht dafür nicht: Sie bleibt stehen,
    // wenn ein Issue erledigt ist. Ein Zeiger auf ein gemergtes Issue sähe
    // damit gültig aus, und der Schlüssel wartete auf etwas, das nie mehr
    // kommt. Geprüft wird deshalb die Spezifikation: Sie muss den Schlüssel
    // wörtlich nennen — dort steht, was mit ihm geschehen soll.
    //
    // Die Sprints ab 5 stehen nur noch in ihrer eigenen Tabelle in
    // `backlog/sprint-N.md`, nicht mehr in `BACKLOG.md` (HUM-431 ist das erste
    // Issue, das auf eines davon zeigt); eine Zeile dort zählt genauso.
    let plan = std::fs::read_to_string(repo_root().join("BACKLOG.md")).expect("read BACKLOG.md");
    for (path, text) in REGISTER {
        let Some(readiness) = Readiness::parse(text) else {
            panic!("{path} has the unreadable entry {text:?}");
        };
        let Some(issue) = readiness.issue() else {
            continue;
        };
        let row = format!("| {issue} |");
        assert!(
            plan.contains(&row) || sprint_tables_list(&row),
            "{path} points at {issue}, which neither BACKLOG.md nor a sprint table under \
             backlog/ lists as an issue"
        );
        let Some(section) = issue_section(issue) else {
            panic!(
                "{path} points at {issue}, but no backlog/sprint-*.md has a heading `## {issue}`"
            );
        };
        assert!(
            section.contains(path),
            "{path} points at {issue}, and the specification of {issue} never names the key; \
             add a path line and an acceptance criterion there, or point the register somewhere \
             else"
        );
    }
}

#[test]
fn no_group_carries_a_pending_note() {
    // `x-pending-issue` an einer Gruppe wirkt nicht: `leaves()` filtert Gruppen
    // weg, das Register kennt nur Blätter, und `docs/CONFIG.md` zeigt für jedes
    // Blatt darunter weiter „ja". Eine ganze Gruppe als offen markieren zu
    // wollen ist ein naheliegender Irrtum, und er bliebe sonst still: Nur der
    // Schema-Schnappschuss würde rot, und den schreibt derselbe Mensch neu.
    for field in schema::fields().iter().filter(|field| field.group) {
        assert!(
            !field.readiness.is_pending(),
            "the group {} carries {}; the note belongs on each leaf below it, a group has no \
             register line",
            field.path,
            field.readiness
        );
    }
}

#[test]
fn the_keys_without_a_reader_are_the_known_ones() {
    // Die Liste aus HUM-101, plus die drei, die das Register selbst gefunden
    // hat (`resolver.nameserver`, `ui.theme`, `resolver.test_ca` aus HUM-087),
    // abzüglich `limits.body_timeout_secs`, den HUM-120 verdrahtet hat,
    // abzüglich `resolver.test_ca`, den HUM-087 an `--allow-test-ca` und
    // `ClientTls::new` verdrahtet hat, und abzüglich
    // `experimental.upstream_port_map`, den HUM-088 entfernt hat, statt ihm
    // nachträglich einen Leser zu geben, und abzüglich `experimental.ws_hold`
    // und `ui.sound`, die HUM-121 aus demselben Grund entfernt hat, und
    // abzüglich `resolver.nameserver`, hinter den HUM-115 den Hickory-Adapter
    // gebaut hat, und zuzüglich `audit.retention_days`, den HUM-050 anlegt,
    // und wieder abzüglich, seit HUM-157 ihn verdrahtet hat (täglicher Lauf im
    // Daemon, `audit.pruned`), und abzüglich `ui.notifications` und
    // `ui.theme`, die seit HUM-069 die Oberfläche liest. Sie steht hier, damit
    // ein weiterer Fall nicht unbemerkt dazukommt: Wer einen Schlüssel
    // verdrahtet oder streicht, zieht ihn hier und im Register zugleich nach.
    // Die acht Schlüssel unter `sandbox.podman` (HUM-431) verdrahtet HUM-433,
    // die acht unter `sandbox.qemu` (HUM-464) der Adapter aus HUM-444.
    // Die fünf `agents.<id>.credential_writeback` legt HUM-518 an; seit
    // HUM-520 liest sie der Start einer Sitzung aus dem Depot.
    let pending: Vec<&str> = register()
        .iter()
        .filter(|(_, readiness)| readiness.is_pending())
        .map(|(path, _)| *path)
        .collect();
    assert_eq!(
        pending,
        vec![
            "pseudonyms.max_response_bytes",
            "pseudonyms.translate_responses",
        ]
    );
}

/// Jeder Knoten des Schemas, mit seinem Pfad, in Reihenfolge.
fn walk_raw(node: &Value, prefix: &str, visit: &mut dyn FnMut(&str, &Value)) {
    let Some(properties) = node.get("properties").and_then(Value::as_object) else {
        return;
    };
    for (name, child) in properties {
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        visit(&path, child);
        walk_raw(child, &path, visit);
    }
}

/// Ob ein Knoten selbst Felder trägt.
fn holds_fields(node: &Value) -> bool {
    node.get("properties")
        .and_then(Value::as_object)
        .is_some_and(|map| !map.is_empty())
}

/// Ob irgendwo unter diesem Knoten Felder stecken, die der Durchlauf nicht
/// sieht.
///
/// Eine Ebene reicht dafür nicht. `Vec<T>` mit einem Enum aus
/// Struktur-Varianten legt die Felder unter `items.oneOf[].properties`, und
/// `BTreeMap<String, Vec<T>>` legt sie zwei Behälter tief; in beiden Fällen
/// trägt der Knoten direkt unter dem Behälter selbst keine `properties`, und
/// eine Prüfung, die nur dort nachsieht, geht daran vorbei. Deshalb steigt
/// diese Funktion durch jeden Behälter und jede Variante ab.
fn hides_fields(node: &Value) -> bool {
    if holds_fields(node) {
        return true;
    }
    for key in [
        "items",
        "additionalProperties",
        "propertyNames",
        "contains",
        "not",
    ] {
        if node.get(key).is_some_and(|child| {
            child.is_object() && (hides_fields(child) || array_hides_fields(child, "prefixItems"))
        }) {
            return true;
        }
    }
    for key in ["oneOf", "anyOf", "allOf", "prefixItems"] {
        if array_hides_fields(node, key) {
            return true;
        }
    }
    false
}

/// Ob eine der Alternativen unter `key` Felder versteckt.
fn array_hides_fields(node: &Value, key: &str) -> bool {
    node.get(key)
        .and_then(Value::as_array)
        .is_some_and(|variants| variants.iter().any(hides_fields))
}

#[test]
fn the_schema_hides_no_leaf_from_the_walk() {
    // Der Durchlauf steigt über `properties` ab. Alles, was Felder anderswo
    // unterbringt, wäre für das Register unsichtbar — und unsichtbar ist genau
    // der Zustand, den dieses Register beenden soll.
    let schema = Config::json_schema();
    let mut checked = 0_usize;
    walk_raw(&schema, "", &mut |path, node| {
        checked += 1;
        for keyword in ["allOf", "anyOf", "$ref"] {
            assert!(
                node.get(keyword).is_none(),
                "{path} uses {keyword}; serde(flatten) and $ref hide fields from the walk \
                 and therefore from the register"
            );
        }
        // Ein Behälter trägt die Zeile für alles, was in ihm steht. Das gilt,
        // solange darin Skalare stehen — auch mehrere Behälter tief und auch
        // in den Varianten eines Enums, deshalb `hides_fields` und nicht
        // `holds_fields`. Die Meldung nennt den Behälter, nicht die Stelle
        // tief darin, sonst sucht der Nächste im Dunkeln.
        if let Some(values) = node
            .get("additionalProperties")
            .filter(|value| value.is_object())
            .filter(|_| path != SERVERS_CONTAINER)
        {
            assert!(
                !hides_fields(values),
                "{path} is a free table whose values carry fields; its inner keys have no \
                 register line and no leaf in the schema"
            );
        }
        if let Some(items) = node.get("items") {
            assert!(
                !hides_fields(items),
                "{path} is a list whose elements carry fields; its inner keys have no \
                 register line and no leaf in the schema"
            );
        }
        if let Some(variants) = node.get("oneOf").and_then(Value::as_array) {
            for variant in variants {
                assert!(
                    variant.get("const").is_some() && !hides_fields(variant),
                    "{path} has a oneOf variant that is not a plain value; its fields have no \
                     register line"
                );
            }
        }
    });
    assert!(checked > 40, "only {checked} nodes, the walk found nothing");
    // Die Behälter von heute, beim Namen: Wer einen weiteren anlegt, sieht
    // hier, dass seine Einträge keine eigene Zeile bekommen. Bis HUM-088
    // waren es drei; `experimental.upstream_port_map` ist entfallen, und
    // HUM-289 brachte `llm.servers`.
    assert_eq!(
        schema::free_table_paths().into_iter().collect::<Vec<_>>(),
        vec!["llm.servers", "resolver.overrides", "sandbox.env"]
    );
}

/// Der eine Behälter, dessen Werte Felder tragen: `llm.servers` (HUM-289).
///
/// Die Grenze ist hier neu gezogen, nicht aufgehoben. Ein Eintrag trägt genau
/// die drei Felder, die unter `llm` als eigene Blätter mit eigener Zeile
/// stehen, und der aktive Eintrag wird beim Laden zu ihnen; ihre Leser sind
/// seine Leser. Ein viertes Feld hätte keinen solchen Zwilling, und dieser
/// Test nennt es. Die eine Ausnahme ist `local` (HUM-516): Die Markierung
/// gehört dem Eintrag und seiner Adresse, nie einer flachen Ansicht, und ihr
/// Leser ist `humanitl_config::inference::provider_outside`.
const SERVERS_CONTAINER: &str = "llm.servers";

#[test]
fn a_server_entry_carries_only_fields_that_have_a_flat_twin() {
    let schema = Config::json_schema();
    let entry = &schema["properties"]["llm"]["properties"]["servers"]["additionalProperties"];
    let fields: BTreeSet<&str> = entry["properties"]
        .as_object()
        .expect("a server entry has properties")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        fields,
        humanitl_config::servers::FIELDS
            .into_iter()
            .chain([humanitl_config::servers::LOCAL])
            .collect::<BTreeSet<_>>()
    );
    let register = register();
    for field in fields
        .into_iter()
        .filter(|field| *field != humanitl_config::servers::LOCAL)
    {
        assert!(
            register.contains_key(format!("llm.{field}").as_str()),
            "llm.servers.*.{field} has no flat twin with a register line"
        );
        assert!(
            !hides_fields(&entry["properties"][field]),
            "llm.servers.*.{field} carries fields of its own"
        );
    }
}

#[test]
fn every_alias_leads_to_a_registered_key() {
    // Aliase stehen neben dem Schema. Ein Schlüssel, den es nur unter seinem
    // alten Namen gäbe, hätte keinen Blattpfad und damit keine Registerzeile.
    let register = register();
    for entry in alias::ALIASES {
        assert!(
            register.contains_key(entry.canonical),
            "{} points at {}, which has no register line",
            entry.old,
            entry.canonical
        );
        assert!(
            !register.contains_key(entry.old),
            "{} is an alias and a registered key at the same time",
            entry.old
        );
    }
}

#[test]
fn no_retired_key_has_a_register_line() {
    // Ein entfallener Schlüssel ist keine Einstellung mehr. Stünde er hier,
    // behauptete das Register eine Wirkung für etwas, das es nicht mehr gibt.
    let register = register();
    for entry in alias::RETIRED {
        assert!(
            !register.contains_key(entry.path),
            "{} is retired and still has a register line",
            entry.path
        );
    }
    assert!(
        alias::retired("limits.idle_timeout_secs").is_some(),
        "the removed idle limit must stay known to the loader"
    );
    assert!(
        alias::retired("experimental.upstream_port_map").is_some(),
        "the removed port map must stay known to the loader"
    );
}

#[test]
fn the_removed_idle_limit_is_gone_from_the_schema() {
    // HUM-101, erste Entscheidung: `limits.idle_timeout_secs` beschrieb dieselbe
    // Spanne wie `limits.header_timeout_secs` und ist entfernt. Bleibt er
    // versehentlich zurück, hat er wieder keinen Leser.
    assert!(!schema::known_paths().contains("limits.idle_timeout_secs"));
    assert!(schema::leaf_paths().contains("limits.header_timeout_secs"));
}

#[test]
fn the_removed_port_map_is_gone_from_the_schema() {
    // HUM-088: `experimental.upstream_port_map` hatte nie einen Leser. Der
    // Proxy verbindet zu `authority.port`, und keine Stelle bildet ihn ab; die
    // beiden Aufbauten, für die der Schlüssel gedacht war, wären ohnehin an
    // `ip_is_private` gescheitert. Er ist entfernt statt nachgerüstet. Bleibt
    // er versehentlich im Schema zurück, ist er wieder ein Schlüssel, der
    // geprüft und nie gelesen wird — genau der Fall, den das Register findet.
    assert!(!schema::known_paths().contains("experimental.upstream_port_map"));
    assert!(schema::leaf_paths().contains("experimental.h2_upstream"));
}

#[test]
fn the_two_switches_without_a_reader_are_gone_from_the_schema() {
    // HUM-121: `ui.sound` hat nie einen Ton geschaltet, und
    // `experimental.ws_hold` nie ein Upgrade angehalten — das entscheidet
    // heute allein die Regel. Beide sind entfernt statt nachgerüstet; die
    // Begründung steht in `backlog/CONVENTIONS.md` 4.25. Ihre Nachbarn in
    // denselben Gruppen bleiben da, damit die Streichung nicht als Abbau der
    // Gruppen gelesen wird.
    assert!(!schema::known_paths().contains("ui.sound"));
    assert!(!schema::known_paths().contains("experimental.ws_hold"));
    assert!(schema::leaf_paths().contains("ui.notifications"));
    assert!(schema::leaf_paths().contains("ui.terminal_notices"));
    assert!(schema::leaf_paths().contains("experimental.h2_upstream"));
    for path in ["experimental.ws_hold", "ui.sound"] {
        assert!(
            alias::retired(path).is_some(),
            "{path} is gone from the schema and not in alias::RETIRED; an old file would get              the hard CONFIG_002 that CONVENTIONS 4.25 rules out"
        );
    }
}
