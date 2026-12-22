//! Werttypen der Aufzeichnung: was hineingeht und was herauskommt.
//!
//! Die Zeilen der Datenbank tauchen hier als Werte auf, in derselben Form wie
//! in `V1__init.sql`. Zustand, Entscheidung und Grund bleiben absichtlich Text
//! und werden nicht in die Aufzählungen des Kerns zurückverwandelt: die
//! Aufzeichnung ist ein Archiv, und ein Archiv muss auch eine Zeile lesen
//! können, die eine ältere Fassung geschrieben hat.

use std::time::{SystemTime, UNIX_EPOCH};

use humanitl_core::credential_header::ShownHeader;
use humanitl_core::ids::SandboxId;
use humanitl_core::{BodyRef, FixAction, FlowId, Rule, SessionId, Severity};

/// So viele Zeilen liefert [`FlowQuery`] ohne eigene Angabe.
pub const DEFAULT_LIMIT: u32 = 200;

/// Mehr Zeilen als das liefert eine Seite nie.
pub const MAX_LIMIT: u32 = 1000;

/// So weit zählt [`FlowPage::total_estimate`] höchstens.
pub const COUNT_CEILING: u64 = 10_000;

/// Millisekunden seit der Epoche, wie sie in jeder Zeitspalte stehen.
///
/// Ein Zeitpunkt vor 1970 wird zu einer negativen Zahl; ein Zeitpunkt, der
/// nicht mehr in `i64` passt, wird auf [`i64::MAX`] begrenzt. Beides ist eine
/// Uhr, die falsch geht, und keine Lage, in der die Aufzeichnung stehenbleiben
/// soll.
#[must_use]
pub fn millis(at: SystemTime) -> i64 {
    match at.duration_since(UNIX_EPOCH) {
        Ok(delta) => i64::try_from(delta.as_millis()).unwrap_or(i64::MAX),
        Err(err) => -i64::try_from(err.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

/// Richtung einer aufgezeichneten Nachricht, Spalte `messages.dir`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dir {
    /// Die Anfrage, wie sie ankam.
    Request,
    /// Die Anfrage, wie der Mensch sie bearbeitet hat.
    RequestEdited,
    /// Die Antwort des Ziels.
    Response,
}

impl Dir {
    /// Kurzname in `snake_case`, wie er in der Spalte steht.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::RequestEdited => "request_edited",
            Self::Response => "response",
        }
    }

    /// Liest eine Richtung aus der Spalte zurück.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "request" => Some(Self::Request),
            "request_edited" => Some(Self::RequestEdited),
            "response" => Some(Self::Response),
            _ => None,
        }
    }
}

impl core::fmt::Display for Dir {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Kopfdaten einer Sitzung, Zeile in `sessions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionMeta {
    /// Id der Sitzung.
    pub id: SessionId,
    /// Wann die Sitzung begann.
    pub started_at: SystemTime,
    /// Name des Sandbox-Profils.
    pub sandbox_profile: String,
    /// Der `LLM`-Endpunkt, falls einer gesetzt war.
    pub llm_endpoint: Option<String>,
    /// Das Projektverzeichnis auf dem Host.
    pub work_dir: String,
    /// Der Agent-Adapter, zum Beispiel `opencode`.
    pub agent: String,
}

/// Der Zeitpunkt zu einer Unix-Millisekundenzahl; die Umkehrung von
/// [`millis`].
///
/// Negative Werte liegen vor der Epoche und ergeben einen Zeitpunkt davor.
#[must_use]
pub fn at_millis(millis: i64) -> SystemTime {
    let magnitude = std::time::Duration::from_millis(millis.unsigned_abs());
    if millis < 0 {
        UNIX_EPOCH.checked_sub(magnitude).unwrap_or(UNIX_EPOCH)
    } else {
        UNIX_EPOCH.checked_add(magnitude).unwrap_or(UNIX_EPOCH)
    }
}

/// Eine Zeile aus `session_summaries`: die Zusammenfassung eines Sandbox-Laufs.
///
/// Der Inhalt bleibt Text. Die Struktur dahinter ist
/// `humanitl_sandbox::summary::SessionSummary`, und diese Crate darf sie nicht
/// kennen (`tools/deps-allow.toml`); wer sie braucht, liest sie mit
/// `serde_json` aus [`SessionSummaryRow::json`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummaryRow {
    /// Die Sitzung des Daemons.
    pub session: SessionId,
    /// Der Sandbox-Lauf innerhalb dieser Sitzung.
    pub sandbox: SandboxId,
    /// Wann die Zusammenfassung entstand.
    pub created: SystemTime,
    /// Die Zusammenfassung als `JSON`.
    pub json: String,
}

/// Wonach eine Seite sortiert wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SortKey {
    /// Nach Ankunftszeit (Vorgabe).
    #[default]
    Ts,
    /// Nach Ziel-Host.
    Host,
    /// Nach Dauer.
    Duration,
    /// Nach Größe von Anfrage und Antwort zusammen.
    Size,
}

impl SortKey {
    /// Kurzname in `snake_case`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ts => "ts",
            Self::Host => "host",
            Self::Duration => "duration",
            Self::Size => "size",
        }
    }

    /// Liest einen Sortierschlüssel aus Text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "ts" => Some(Self::Ts),
            "host" => Some(Self::Host),
            "duration" => Some(Self::Duration),
            "size" => Some(Self::Size),
            _ => None,
        }
    }

    /// Der Ausdruck, nach dem sortiert wird.
    ///
    /// Für [`SortKey::Ts`] ist er leer: dann sind `ts` und `id` bereits der
    /// vollständige Schlüssel, und genau diese Reihenfolge liegt im Index
    /// `flows_ts`. Die anderen Schlüssel setzen einen Ausdruck davor, der nie
    /// `NULL` wird, damit die Ordnung total bleibt und der Keyset-Cursor
    /// dieselbe Ordnung vergleichen kann wie das `ORDER BY`.
    pub(crate) const fn expr(self) -> Option<&'static str> {
        match self {
            Self::Ts => None,
            Self::Host => Some("host"),
            Self::Duration => Some("COALESCE(duration_ms, -1)"),
            Self::Size => Some("(request_size + COALESCE(response_size, 0))"),
        }
    }
}

/// Der Wert des Sortierschlüssels am Ende einer Seite.
#[derive(Debug, Clone, PartialEq)]
pub enum CursorKey {
    /// Ein Zahlenschlüssel (Dauer, Größe).
    Int(i64),
    /// Ein Textschlüssel (Host).
    Text(String),
}

/// Wo die nächste Seite beginnt (Keyset, kein Offset).
///
/// `ts` und `id` sind der Schlüssel aus dem Index `flows_ts`; `sort` trägt
/// zusätzlich den Wert des gewählten Sortierschlüssels, wenn nicht nach `ts`
/// sortiert wird. Ohne dieses dritte Feld ließe sich eine nach Host oder Größe
/// sortierte Liste nicht lückenlos weiterblättern (Abweichung von der Skizze
/// in `backlog/sprint-2.md`, dort hat der Cursor nur zwei Felder).
#[derive(Debug, Clone, PartialEq)]
pub struct Cursor {
    /// Ankunftszeit der letzten Zeile der Seite, Unix-Millisekunden.
    pub ts: i64,
    /// Id der letzten Zeile der Seite.
    pub id: String,
    /// Der Wert des Sortierschlüssels, falls nicht nach `ts` sortiert wird.
    pub sort: Option<CursorKey>,
}

impl Cursor {
    /// Ein Cursor für die Sortierung nach Ankunftszeit.
    #[must_use]
    pub fn new(ts: i64, id: impl Into<String>) -> Self {
        Self {
            ts,
            id: id.into(),
            sort: None,
        }
    }
}

/// Eine Anfrage an die Flow-Liste.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowQuery {
    /// Der Filterausdruck, siehe `filter`-Modul. Leer heißt „alles".
    pub filter: String,
    /// Wonach sortiert wird.
    pub sort: SortKey,
    /// Absteigend (Vorgabe) oder aufsteigend.
    pub desc: bool,
    /// Höchstens so viele Zeilen, begrenzt auf [`MAX_LIMIT`].
    pub limit: u32,
    /// Wo die Seite beginnt.
    pub cursor: Option<Cursor>,
}

impl Default for FlowQuery {
    fn default() -> Self {
        Self {
            filter: String::new(),
            sort: SortKey::Ts,
            desc: true,
            limit: DEFAULT_LIMIT,
            cursor: None,
        }
    }
}

impl FlowQuery {
    /// Eine Anfrage mit diesem Filter, sonst Vorgaben.
    #[must_use]
    pub fn new(filter: impl Into<String>) -> Self {
        Self {
            filter: filter.into(),
            ..Self::default()
        }
    }

    /// Die tatsächlich benutzte Zeilenzahl: mindestens 1, höchstens [`MAX_LIMIT`].
    #[must_use]
    pub const fn effective_limit(&self) -> u32 {
        if self.limit == 0 {
            DEFAULT_LIMIT
        } else if self.limit > MAX_LIMIT {
            MAX_LIMIT
        } else {
            self.limit
        }
    }
}

/// Eine Seite der Flow-Liste.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowPage {
    /// Die Zeilen dieser Seite.
    pub rows: Vec<FlowSummary>,
    /// Wo die nächste Seite beginnt, sonst `None`.
    pub next: Option<Cursor>,
    /// Wie viele Zeilen der Filter trifft.
    ///
    /// Gezählt wird höchstens bis [`COUNT_CEILING`], damit ein Filter über eine
    /// lange History nicht die ganze Tabelle zählt. Ob die Zahl exakt ist oder
    /// nur eine Untergrenze, sagt [`FlowPage::capped`]; wer sie anzeigt, muss
    /// beides unterscheiden (`backlog/CONVENTIONS.md` 4.13: eine geschätzte
    /// Zahl wird als geschätzt gekennzeichnet).
    pub total_estimate: u64,
    /// Wahr, wenn [`FlowPage::total_estimate`] an der Obergrenze abgeschnitten
    /// wurde und die wahre Zahl größer ist.
    ///
    /// Dann heißt `total_estimate = 10000` „mindestens 10000", und die
    /// Oberfläche schreibt `10000+`, nie `10000`.
    pub capped: bool,
}

impl FlowPage {
    /// Die Trefferzahl als Text, mit `+`, wo sie nur eine Untergrenze ist.
    #[must_use]
    pub fn total_text(&self) -> String {
        if self.capped {
            format!("{}+", self.total_estimate)
        } else {
            self.total_estimate.to_string()
        }
    }
}

/// Eine Zeile der Flow-Liste: alle Spalten von `flows`, kein Body.
///
/// Fünf Wahrheitswerte, weil die Tabelle fünf unabhängige Spalten führt
/// (`passthrough`, `edited`, `meta`, `paused`, `upstream`); die Zeile bildet sie ab, wie
/// sie gespeichert sind, statt sie in einen Zustand zu pressen, den die
/// Datenbank nicht kennt.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowSummary {
    /// Id des Flows.
    pub id: FlowId,
    /// Sitzung, zu der er gehört.
    pub session: SessionId,
    /// Laufende Nummer innerhalb der Sitzung, 1-basiert.
    pub seq: i64,
    /// Ankunftszeit in Unix-Millisekunden.
    pub ts: i64,
    /// Die Methode der Anfrage.
    pub method: String,
    /// Das Schema der Anfrage.
    pub scheme: String,
    /// Der Ziel-Host als A-Label, lowercase.
    pub host: String,
    /// Der Ziel-Host in der Schreibweise für Menschen (U-Label).
    pub host_display: String,
    /// Der Ziel-Port.
    pub port: u16,
    /// Pfad samt Query.
    pub path: String,
    /// Der angefragte Protokollwechsel, sonst `None`.
    pub upgrade: Option<String>,
    /// Der Zustand, benannt wie `FlowState::name`.
    ///
    /// `received`, `analyzed`, `held`, `decided`, `forwarded`, `responded`,
    /// `failed` oder `recorded`. Der Spaltenkommentar in `V1__init.sql` nennt
    /// `failed` nicht, weil das `SQL` dort wortgleich aus der Spezifikation
    /// stammt; der Zustand kam mit `backlog/CONVENTIONS.md` 4.10 dazu und wird
    /// geschrieben wie jeder andere (siehe 4.14).
    pub state: String,
    /// Die Entscheidung, sobald es eine gibt.
    pub decision: Option<String>,
    /// Der Grund des Blocks, sobald es einen gibt.
    pub block_reason: Option<String>,
    /// Die Regel, die entschied.
    pub rule_id: Option<String>,
    /// Wahr für `LLM`-Passthrough.
    pub passthrough: bool,
    /// Der Status der Antwort.
    pub status: Option<u16>,
    /// Ankunft bis Abschluss in Millisekunden.
    pub duration_ms: Option<i64>,
    /// Beginn des Wartens bis Entscheidung in Millisekunden.
    pub held_ms: Option<i64>,
    /// Wahr, wenn der Mensch die Anfrage bearbeitet hat.
    pub edited: bool,
    /// Wie viele Funde die Detektoren meldeten.
    pub findings_count: u32,
    /// Größe des Anfrage-Bodys in Bytes.
    pub request_size: u64,
    /// Größe des Antwort-Bodys in Bytes, sobald sie feststeht.
    pub response_size: Option<u64>,
    /// Der Apex nach der Public Suffix List.
    pub apex: Option<String>,
    /// Die Kennung im Domain-Katalog.
    pub catalog_id: Option<String>,
    /// Woran der Flow gescheitert ist, sonst `None`.
    ///
    /// Ein kurzer, fester Bezeichner: `upstream_dns`, `upstream_connect`,
    /// `upstream_tls`, `upstream_private_address:<ip>`, `upstream_timeout` für
    /// einen gescheiterten Weg nach draußen, `upstream_proxy_closed` für einen
    /// Entscheidungs-Proxy dahinter, der ohne Antwort schloss (HUM-555),
    /// `tls_handshake_failed` für einen Client in der Sandbox, der den
    /// Handschlag zum Proxy abgebrochen hat (HUM-045). Nicht dasselbe wie [`FlowSummary::block_reason`]: dort steht,
    /// warum jemand geblockt hat, hier, woran es gescheitert ist.
    pub error: Option<String>,
    /// Wahr für eine Anfrage an den reservierten Namen `humanitl.internal`,
    /// die der Proxy selbst beantwortet hat (ADR-014, HUM-073, HUM-103).
    ///
    /// Steht neben [`FlowSummary::decision`], nicht darin: Über eine
    /// Meta-Anfrage entscheidet niemand, sie geht nirgendwo hin, und
    /// `decision` bleibt deshalb `None`. Eine Auswertung über Entscheidungen
    /// zählt einen Meta-Fluss nie mit; wer ihn sucht, filtert mit `meta:true`,
    /// wer ihn ausschließt, mit `meta:false`.
    pub meta: bool,
    /// Die Notiz, die der Mensch beim Blocken an den Agenten gerichtet hat,
    /// sonst `None` (HUM-072, HUM-117).
    ///
    /// Sie steht so in der Spalte, wie der Agent sie im 403-Rumpf gelesen hat:
    /// Der Schreiber schickt sie durch dieselbe Säuberung
    /// (`humanitl_core::block::sanitize_note`). Beim Lesen wird nichts
    /// geraten. `None` heißt „zu dieser Entscheidung gibt es keine Notiz" —
    /// für jede Freigabe, jeden Ablauf und jede Zeile aus der Zeit vor
    /// `V8__decision_note.sql`.
    pub decision_note: Option<String>,
    /// Wie viele Funde mit der Freigabe hinausgingen, ohne ersetzt oder
    /// bestätigt zu sein (HUM-160).
    ///
    /// `None` für jede Anfrage, bei der nichts hinausging, bei der niemand
    /// gezählt hat, und für jede Zeile aus der Zeit vor
    /// `V9__unresolved_findings.sql`. Nie eine geratene Null.
    pub unresolved_findings: Option<u32>,
    /// Wahr für eine Anfrage, die während einer Pause des Abfangens ohne
    /// passende Regel durchging, statt zu warten (HUM-407).
    ///
    /// Steht wie [`FlowSummary::passthrough`] neben `decision`: Die
    /// Entscheidung ist `allow`, und ohne diese Spalte hieße sie nach einem
    /// Neustart „ein Mensch hat erlaubt".
    pub paused: bool,
    /// Wahr für eine Anfrage, die der Entscheidungs-Proxy hinter Humanitl
    /// entschied (`hold.ask_mode = "upstream"`, HUM-512).
    ///
    /// `decision` ist dann `allow` im Sinn von „weitergereicht"; was der
    /// Proxy entschied, sagt nur `status`, der Status seiner Antwort.
    pub upstream: bool,
}

/// Eine aufgezeichnete Nachricht: Kopfzeilen plus Verweis auf den Body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRecord {
    /// Richtung.
    pub dir: Dir,
    /// Die Kopfzeilen in Originalreihenfolge.
    pub headers: Vec<ShownHeader>,
    /// Der Wert aus `Content-Type`.
    pub content_type: Option<String>,
    /// Der Wert aus `Content-Encoding`.
    pub content_encoding: Option<String>,
    /// Der Body: inline, wenn er klein genug war, sonst nur als Verweis.
    pub body: BodyRef,
}

/// Ein aufgezeichneter Fund.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingRecord {
    /// Laufende Nummer innerhalb des Flows, 0-basiert.
    pub idx: u32,
    /// Art des Fundes, zum Beispiel `api_key:github`.
    pub kind: String,
    /// Wo der Fund liegt, zum Beispiel `header:authorization`.
    pub location: String,
    /// Beginn des Fundes im Ort, in Bytes.
    pub span_start: u64,
    /// Ende des Fundes im Ort, in Bytes.
    pub span_end: u64,
    /// Wie sicher der Fund ist.
    pub tier: String,
    /// `SHA-256` über den gefundenen Wert.
    pub value_hash: [u8; 32],
    /// Die ersten Zeichen des Werts für die Anzeige.
    pub display_prefix: String,
    /// Was aus dem Fund wurde: `replaced`, `ignored`, `acknowledged` (der
    /// Mensch hat ihn gesehen und trotzdem gesendet, HUM-160) oder nichts.
    pub resolved: Option<String>,
}

/// Ein Flow mit allem, was zu ihm aufgezeichnet wurde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowDetail {
    /// Die Zeile aus `flows`.
    pub summary: FlowSummary,
    /// Die Nachrichten, sortiert nach Richtung.
    pub messages: Vec<MessageRecord>,
    /// Die Funde, sortiert nach `idx`.
    pub findings: Vec<FindingRecord>,
    /// Die Befunde, die am Fluss standen, in der Reihenfolge ihres
    /// Eintreffens (HUM-256); leer für eine Zeile aus der Zeit vor
    /// `V10__flow_diagnostics.sql`.
    pub diagnostics: Vec<DiagnosticRecord>,
}

/// Ein aufgezeichneter Befund an einem Fluss, Zeile in `diagnostics`
/// (HUM-256).
///
/// Wie die übrigen Zeilen bleibt er Text: Code und Schwere werden nicht in die
/// Typen des Kerns zurückverwandelt, weil ein Archiv auch einen Code lesen
/// muss, den eine spätere Fassung nicht mehr kennt. Der Vorschlag steht in
/// den Spalten, in denen er geschrieben wurde; [`DiagnosticRecord::fix`] baut
/// daraus wieder einen [`FixAction`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticRecord {
    /// Laufende Nummer innerhalb des Flusses, 0-basiert.
    pub idx: u32,
    /// Der Code, zum Beispiel `LIMIT_001`.
    pub code: String,
    /// Die Schwere, wie [`Severity::as_str`] sie schreibt.
    pub severity: String,
    /// Der feste Teil der Meldung.
    pub title: String,
    /// Der veränderliche Teil, maskiert wie Kopfzeilen und Pfade (HUM-140).
    pub why: String,
    /// Adresse mit mehr Text dazu.
    pub docs: Option<String>,
    /// Die Art des Vorschlags, wie [`FixAction::as_str`] sie nennt.
    pub fix_kind: Option<String>,
    /// Der Schlüssel des Vorschlags (`set_env`, `change_setting`,
    /// `edit_setting`).
    pub fix_key: Option<String>,
    /// Der Wert des Vorschlags; bei `add_rule` die Regel in der Form von
    /// `rules.yaml`.
    pub fix_value: Option<String>,
}

/// Die Spalten `fix_kind`, `fix_key` und `fix_value` zu einem Vorschlag.
///
/// Eine Regel schreibt `encode_rule` (beim Daemon
/// `humanitl_rules::serialize_rules`): Diese Crate kennt den Serialisierer
/// nicht (`tools/deps-allow.toml`), und ein eigenes Format daneben liefe von
/// der Datei des Nutzers weg (HUM-256, Fallstricke).
pub(crate) fn fix_columns(
    fix: &FixAction,
    encode_rule: impl FnOnce(&Rule) -> String,
) -> (String, Option<String>, Option<String>) {
    let (key, value) = match fix {
        FixAction::SetEnv { key, value } | FixAction::ChangeSetting { key, value } => {
            (Some(key.clone()), Some(value.clone()))
        }
        FixAction::EditSetting { key } => (Some(key.clone()), None),
        FixAction::AddRule(rule) => (None, Some(encode_rule(rule))),
        FixAction::InstallService => (None, None),
        FixAction::CopyCommand(text) | FixAction::OpenUrl(text) => (None, Some(text.clone())),
        FixAction::RemountReadOnly(path) => (None, Some(path.to_string_lossy().into_owned())),
    };
    (fix.as_str().to_owned(), key, value)
}

impl DiagnosticRecord {
    /// Die Schwere als Wert des Kerns; `None` für eine Textform, die diese
    /// Fassung nicht kennt.
    #[must_use]
    pub fn severity(&self) -> Option<Severity> {
        [
            Severity::Info,
            Severity::Warning,
            Severity::Error,
            Severity::Blocking,
        ]
        .into_iter()
        .find(|severity| severity.as_str() == self.severity)
    }

    /// Der Vorschlag, so wie er geschrieben wurde.
    ///
    /// Eine Regel liest `decode_rule` aus der Form von `rules.yaml` zurück
    /// (beim Daemon `humanitl_rules::parse_rules_for_session`). Lässt sie sich
    /// nicht lesen, fehlt eine Spalte oder ist die Art unbekannt, gibt es
    /// keinen Vorschlag: Ein halber wäre ein Knopf, der etwas anderes tut, als
    /// er sagt.
    #[must_use]
    pub fn fix(&self, decode_rule: impl FnOnce(&str) -> Option<Rule>) -> Option<FixAction> {
        let key = || self.fix_key.clone();
        let value = || self.fix_value.clone();
        match self.fix_kind.as_deref()? {
            "set_env" => Some(FixAction::SetEnv {
                key: key()?,
                value: value()?,
            }),
            // Ein leerer Wert war vor HUM-507 die Aufforderung, das Feld zu
            // öffnen; eine ältere Aufnahme liest sich so als `EditSetting`.
            "change_setting" => match value()? {
                value if value.is_empty() => Some(FixAction::EditSetting { key: key()? }),
                value => Some(FixAction::ChangeSetting { key: key()?, value }),
            },
            "edit_setting" => key().map(|key| FixAction::EditSetting { key }),
            "add_rule" => decode_rule(self.fix_value.as_deref()?)
                .map(|rule| FixAction::AddRule(Box::new(rule))),
            "install_service" => Some(FixAction::InstallService),
            "copy_command" => value().map(FixAction::CopyCommand),
            "open_url" => value().map(FixAction::OpenUrl),
            "remount_read_only" => value().map(|path| FixAction::RemountReadOnly(path.into())),
            _ => None,
        }
    }
}

/// Was ein Aufräumlauf gelöscht hat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PurgeReport {
    /// Gelöschte Zeilen in `flows`.
    pub flows: u64,
    /// Gelöschte Zeilen in `messages`.
    pub messages: u64,
    /// Gelöschte Zeilen in `findings`.
    pub findings: u64,
    /// Gelöschte Zeilen in `diagnostics` (HUM-256).
    pub diagnostics: u64,
    /// Gelöschte Zeilen in `sessions`.
    pub sessions: u64,
    /// Gelöschte Dateien im Blob-Speicher.
    pub blobs: u64,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::time::{Duration, UNIX_EPOCH};

    use super::{Dir, FlowQuery, MAX_LIMIT, SortKey, millis};

    /// Ein Feld ohne Wert (`EditSetting`) geht durch die Aufnahme und kommt
    /// so zurück; eine ältere Aufnahme mit leerem `change_setting` liest sich
    /// als `EditSetting`, nie als `ChangeSetting` mit leerem Wert (HUM-507).
    #[test]
    fn a_field_to_fill_in_round_trips_and_an_old_empty_change_reads_as_one() {
        use humanitl_core::FixAction;
        let record = |kind: &str, key: Option<&str>, value: Option<&str>| super::DiagnosticRecord {
            idx: 0,
            code: "LLM_002".to_owned(),
            severity: "error".to_owned(),
            title: String::new(),
            why: String::new(),
            docs: None,
            fix_kind: Some(kind.to_owned()),
            fix_key: key.map(str::to_owned),
            fix_value: value.map(str::to_owned),
        };
        let edit = FixAction::EditSetting {
            key: "llm.api_key_ref".to_owned(),
        };
        let (kind, key, value) = super::fix_columns(&edit, |_| String::new());
        let written = record(&kind, key.as_deref(), value.as_deref());
        assert_eq!(written.fix(|_| None), Some(edit.clone()));
        let old = record("change_setting", Some("llm.api_key_ref"), Some(""));
        assert_eq!(old.fix(|_| None), Some(edit));
        let kept = record("change_setting", Some("sandbox.backend"), Some("auto"));
        assert_eq!(
            kept.fix(|_| None),
            Some(FixAction::ChangeSetting {
                key: "sandbox.backend".to_owned(),
                value: "auto".to_owned(),
            })
        );
    }

    #[test]
    fn millis_counts_from_the_epoch() {
        assert_eq!(millis(UNIX_EPOCH), 0);
        assert_eq!(millis(UNIX_EPOCH + Duration::from_millis(1500)), 1500);
        assert_eq!(millis(UNIX_EPOCH - Duration::from_millis(250)), -250);
    }

    #[test]
    fn dir_round_trips_through_its_column_form() {
        for dir in [Dir::Request, Dir::RequestEdited, Dir::Response] {
            assert_eq!(Dir::parse(dir.as_str()), Some(dir));
        }
        assert_eq!(Dir::parse("nonsense"), None);
    }

    #[test]
    fn sort_key_round_trips_and_names_its_expression() {
        for key in [SortKey::Ts, SortKey::Host, SortKey::Duration, SortKey::Size] {
            assert_eq!(SortKey::parse(key.as_str()), Some(key));
        }
        assert_eq!(SortKey::Ts.expr(), None);
        assert_eq!(SortKey::Host.expr(), Some("host"));
    }

    #[test]
    fn limit_is_capped_and_never_zero() {
        let query = FlowQuery {
            limit: 0,
            ..FlowQuery::default()
        };
        assert_eq!(query.effective_limit(), super::DEFAULT_LIMIT);
        let query = FlowQuery {
            limit: 5_000,
            ..FlowQuery::default()
        };
        assert_eq!(query.effective_limit(), MAX_LIMIT);
    }
}
