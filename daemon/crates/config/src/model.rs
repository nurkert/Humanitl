//! Die Konfigurations-Typen. Eine Quelle für TOML, Kommandozeile, Schema und
//! Oberfläche.
//!
//! Jedes Blattfeld trägt vier Dinge: einen Doku-Kommentar (wird von `schemars`
//! zur `description`), eine Sichtbarkeitsstufe (`x-tier`, siehe [`crate::tier`]),
//! eine Vertrauensgrenze (`x-project-scope`, siehe [`crate::scope`]) und einen
//! Vorgabewert aus `impl Default`. Die Tests `every_leaf_has_tier_and_description`
//! und `every_node_has_a_project_scope` halten das fest, damit der
//! Einstellungs-Bildschirm (HUM-069) und `docs/CONFIG.md` (HUM-070) vollständig
//! bleiben, ohne dass jemand sie von Hand pflegt.
//!
//! Ein Feld ohne Leser trägt ein fünftes: `x-pending-issue` mit der Kennung des
//! Issues, das über den Schlüssel entscheidet (siehe [`crate::pending`], HUM-101).
//! Fehlt die Angabe, behauptet das Feld, es wirke; das Register in
//! `daemon/crates/config/tests/config_readers.rs` nagelt beide Fälle fest.
//!
//! `x-project-scope = "denied"` steht an jedem Schlüssel, den das Projekt-Profil
//! nicht setzen darf (`backlog/CONVENTIONS.md` 4.11): `llm.*` außer
//! `llm.server` und `llm.cloud` (die Sperre, die ein Projekt nur einschalten
//! kann), `sandbox.*` außer `sandbox.min_isolation` (die ein Projekt
//! nur heben kann, siehe [`mod@crate::load`]), `agent.adapter`, `agent.command`, `hold.ask_mode`,
//! `hold.hard_block_checksum_secrets`, `findings.enabled`,
//! `findings.ignored_hashes`, `findings.email_allow_domains`, `pseudonyms.*`,
//! `limits.recorder_max_body_bytes`, `resolver.*`, `tls.*`, `egress.*`, `experimental.*`,
//! `recorder.retention_days`, `audit.*`, `terminal.*`, `ui.status_fields`. Eine Gruppe ist `denied`,
//! wenn jedes Blatt darunter es ist.
//!
//! Gruppen sind flach und nach Zuständigkeit geschnitten. Caps und Zeitgrenzen
//! wohnen ausnahmslos in [`Limits`] (`backlog/CONVENTIONS.md` 4.4); die alten
//! Schlüssel aus 3.7 leben als Alias weiter, siehe [`crate::alias`].

use std::collections::BTreeMap;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// 1 KiB in Bytes, für die Vorgabewerte unten.
const KIB: u64 = 1024;
/// 1 MiB in Bytes, für die Vorgabewerte unten.
const MIB: u64 = 1024 * KIB;

/// Die vollständige Konfiguration von Humanitl.
///
/// `deny_unknown_fields` zusammen mit `default` ist Absicht: fehlende Gruppen
/// sind erlaubt, Tippfehler nicht.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Der lokale LLM-Endpunkt und was als Passthrough gilt.
    // Die Gruppe ist im Projekt-Profil erlaubt, weil `llm.server` es ist
    // (HUM-400); jeder andere Schlüssel unter `llm` bleibt gesperrt.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "allowed"))]
    pub llm: LlmConfig,
    /// Wie lange und auf welchem Weg gefragt wird, bevor eine Anfrage weiterläuft.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "allowed"))]
    pub hold: HoldConfig,
    /// Alle Caps und Zeitgrenzen an einer Stelle.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub limits: Limits,
    /// Namensauflösung nach der Entscheidung.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub resolver: ResolverConfig,
    /// Wem der Hintergrunddienst auf dem Weg zum Ziel vertraut.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub tls: TlsConfig,
    /// Ein Entscheidungs-Proxy des Nutzers hinter Humanitl (ADR-0022, HUM-511).
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub egress: EgressConfig,
    /// Erkennung von Geheimnissen und persönlichen Daten.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "allowed"))]
    pub findings: FindingsConfig,
    /// Rücktausch von Pseudonymen in Antworten.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub pseudonyms: PseudonymConfig,
    /// Welches Sandbox-Profil mit welchem Projektordner startet.
    // Die Gruppe ist im Projekt-Profil erlaubt, weil `sandbox.min_isolation`
    // es ist (HUM-431): Ein Projekt darf die Untergrenze nur heben, nie
    // senken. Jeder andere Schlüssel unter `sandbox` bleibt gesperrt.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "allowed"))]
    pub sandbox: SandboxRef,
    /// Welcher Agent in der Sandbox läuft.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub agent: AgentRef,
    /// Woher die Agenten kommen: vom Host oder isoliert installiert (ADR-0023). Nicht zu verwechseln mit `agent`, das den Adapter einer Session wählt.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub agents: crate::agents::AgentsConfig,
    /// Aufzeichnung der Flows.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub recorder: RecorderConfig,
    /// Das manipulationserkennbare Protokoll: Anker, Synchronisation, Aufbewahrung.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub audit: AuditConfig,
    /// Sprache, Erscheinungsbild und Meldungen der Oberfläche.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "allowed"))]
    pub ui: UiConfig,
    /// Das Terminal der Kommandozeile, wenn sie an einer Session hängt.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub terminal: TerminalConfig,
    /// Schalter für unfertige Wege. Alles hier darf ohne Ankündigung wegfallen.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub experimental: Experimental,
    /// Updates von Humanitl selbst (HUM-382).
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "denied"))]
    pub update: UpdateConfig,
}

/// Der OpenAI-kompatible Endpunkt im eigenen Netz.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LlmConfig {
    /// OpenAI-kompatibler Endpunkt im LAN. Verkehr dorthin wartet nie auf eine Entscheidung, wird aber aufgezeichnet.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "denied"), with = "Option<String>")]
    pub endpoint: Option<url::Url>,
    /// Pfadpräfixe, die als LLM-Passthrough gelten. Ein Präfix soll einen Endpunkt benennen, keine ganze API-Fläche: Der Agent-Adapter ersetzt `/v1/` und `/api/` deshalb durch die Endpunkte, die Inferenz machen, damit `POST /api/pull` und `POST /v1/files` nicht ungefragt hinausgehen. Ein Pfad, der mehr nennt, bleibt stehen, wie er hier steht.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub passthrough_paths: Vec<String>,
    /// Modelle, die der Endpunkt anbietet. Leer heißt: der Agent bekommt ein Platzhalter-Modell und eine Warnung.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "denied"))]
    pub models: Vec<String>,
    /// Verweis auf den Zugangsschlüssel des Endpunkts, nie der Schlüssel selbst: `secret-service:humanitl/llm` für den Schlüsselbund des Systems, unter macOS `keychain:humanitl/llm`, oder `file:llm` für eine Datei mit `0600` unter `$XDG_DATA_HOME/humanitl/keys`. Gesetzt wird er mit `humanitl llm key set` oder in den Einstellungen; der Agent bekommt den Schlüssel als Datei in der Sandbox, nie über die Kommandozeile. Leer heißt: kein Schlüssel.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub api_key_ref: Option<String>,
    /// Gespeicherte Modellserver, je Name ein Eintrag mit `endpoint`, `models` und `api_key_ref` (`secret-service:humanitl/NAME`, unter macOS `keychain:humanitl/NAME`). Der Eintrag, den `llm.active` nennt, liefert `llm.endpoint`, `llm.models` und `llm.api_key_ref`; die flachen Schlüssel sind seine Ansicht. Ein Name hat 1 bis 32 Zeichen `a-z`, `0-9`, `-` und `_`. Gepflegt wird die Tabelle mit `humanitl llm server` oder in den Einstellungen; ein Wechsel gilt ab der nächsten Session. Ein Eintrag mit `local = true` ist ein Server im eigenen Netz, dessen Name öffentlich aussieht: Sessions mit ihm zeigen keinen Hinweis auf Cloud-Inferenz (HUM-516), und unter `llm.cloud = "block"` bleibt er wählbar. Gesetzt und entfernt wird die Markierung mit `humanitl llm server add|edit NAME --local[=false]` oder in den Einstellungen; ein Projekt setzt sie nie (GitHub #115).
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub servers: BTreeMap<String, LlmServer>,
    /// Der Name des aktiven Eintrags aus `llm.servers`. Nur sein Endpunkt bekommt den hinterlegten Zugangsschlüssel und gilt als LLM-Passthrough. Leer, solange es keine Einträge gibt.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub active: Option<String>,
    /// Der Name eines Eintrags aus `llm.servers`, der für die Session statt `llm.active` gilt: gesetzt im Profil im Repository, in einem Profil oder für eine Session (`humanitl run --llm NAME`). Er wählt nur unter den gespeicherten Servern und legt nie selbst einen Endpunkt, ein Modell oder einen Schlüssel fest. Rangfolge: Session vor Projekt vor Profil vor `llm.active`. Ein Name, den es nicht gibt, lässt die Session nicht starten.
    // Erlaubt im Projekt-Profil (HUM-400), als einziger Schlüssel unter
    // `llm`: Der Name wählt nur aus, was der Nutzer selbst gespeichert hat;
    // Endpunkt, Modelle und Schlüssel bleiben gesperrt.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub server: Option<String>,
    /// Ob Inferenz diesen Rechner oder das eigene Netz verlassen darf (GitHub #113). `allow` (Vorgabe) lässt einen Modellserver außerhalb und die eigenen Provider eines Agenten (`agents.<id>.inference = "own"`) zu, hinter dem Hinweis auf Cloud-Inferenz (`LLM_010`, `LLM_011`). `block` hält die Inferenz lokal: Ein Start, dessen Agent sie an einen Anbieter außerhalb schicken würde, wird mit `LLM_014` abgelehnt, auch mit Bestätigung; es entsteht keine Durchreiche zu einem Host außerhalb, und `humanitl llm server add` und `use` sowie die Wahl eines Servers in der App lehnen einen Server außerhalb ab. Lokal ist, was auch keinen Hinweis auf Cloud-Inferenz auslöst: Loopback, private Adressen, Namen des eigenen Netzes und ein gespeicherter Server mit `local = true`. Über alle Ebenen gilt der strengste Wert: Profil im Repository, Projekteinstellungen, Profil, Umgebung und Session können die Sperre einschalten, nie ausschalten, wenn eine andere Ebene sie gesetzt hat. Die eigene Update-Prüfung von Humanitl ist ein eigener Schalter (`update.check`), den die Sperre nicht berührt.
    // Erlaubt im Projekt-Profil (GitHub #113): Wie bei
    // `sandbox.min_isolation` gewinnt über alle Ebenen der strengste Wert
    // (`crate::load`); ein Projekt kann die Sperre nur einschalten.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "allowed"))]
    pub cloud: LlmCloud,
    /// Der Server, den die Auflösung gewählt hat, und woher die Wahl kommt
    /// (HUM-400). Kein Schlüssel der Datei: Das Laden setzt ihn nach dem
    /// Mischen aller Ebenen ([`crate::servers::ServerChoice`]).
    #[serde(skip)]
    #[schemars(skip)]
    pub choice: Option<crate::servers::ServerChoice>,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            endpoint: None,
            passthrough_paths: vec!["/v1/".to_owned(), "/api/".to_owned()],
            models: Vec::new(),
            api_key_ref: None,
            servers: BTreeMap::new(),
            active: None,
            server: None,
            cloud: LlmCloud::Allow,
            choice: None,
        }
    }
}

/// Ob Inferenz diesen Rechner oder das eigene Netz verlassen darf
/// (`llm.cloud`, GitHub #113), geordnet von offen nach streng: Beim Mischen
/// der Ebenen gewinnt das Maximum (`crate::load`), wie bei
/// [`MinIsolation`].
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LlmCloud {
    /// Ein Anbieter außerhalb ist erlaubt, hinter dem Hinweis auf
    /// Cloud-Inferenz.
    #[default]
    Allow,
    /// Nur lokal: Die Inferenz verlässt diesen Rechner und das eigene Netz
    /// nie.
    Block,
}

impl LlmCloud {
    /// Der Schlüssel in `config.toml`.
    pub const KEY: &'static str = "llm.cloud";

    /// Die beiden, von offen nach streng.
    pub const ALL: [Self; 2] = [Self::Allow, Self::Block];

    /// Der Name, wie er in `config.toml` steht.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Block => "block",
        }
    }

    /// Liest `allow` oder `block`, genau so geschrieben; alles andere ist
    /// `None`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|value| value.as_str() == text)
    }

    /// Ob die Sperre gilt.
    #[must_use]
    pub const fn is_block(self) -> bool {
        matches!(self, Self::Block)
    }
}

/// Ein gespeicherter Modellserver unter `llm.servers.<name>` (HUM-289).
///
/// Dieselben drei Werte wie die flachen Schlüssel unter `llm`, deren Ansicht
/// der aktive Eintrag ist. Der Zugangsschlüssel steht auch hier nie selbst in
/// der Datei, nur der Verweis darauf.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LlmServer {
    /// OpenAI-kompatibler Endpunkt dieses Servers, wie `llm.endpoint`.
    ///
    /// Als Text und nicht als Adresse: Ein Eintrag, der nicht aktiv ist, darf
    /// eine Adresse tragen, die kein Parser annimmt, ohne dass das Laden
    /// scheitert; er ist dann nur nicht zu aktivieren (HUM-289, Review).
    pub endpoint: Option<String>,
    /// Modelle dieses Servers, das voreingestellte zuerst, wie `llm.models`.
    pub models: Vec<String>,
    /// Verweis auf den Zugangsschlüssel dieses Servers, wie `llm.api_key_ref`.
    pub api_key_ref: Option<String>,
    /// Markiert einen Server im eigenen Netz, dessen Name öffentlich aussieht, als lokal: Sessions mit ihm zeigen keinen Hinweis auf Cloud-Inferenz. Ein Name unter `.local`, `.lan`, `.home.arpa` oder `.internal`, `localhost` und private Adressen gelten ohne Markierung als lokal. Ändert sich der Endpunkt auf eine andere Herkunft, fällt die Markierung weg (HUM-516). Ein Wahrheitswert; gesetzt wird sie mit `humanitl llm server add|edit NAME --local[=false]` oder in den Einstellungen, nie aus einem Projekt (GitHub #115).
    pub local: bool,
}

impl LlmConfig {
    /// Ob der hinterlegte Schlüssel (`llm.api_key_ref`) zusammen mit
    /// `llm.endpoint` hinausgehen darf (HUM-289).
    ///
    /// Die eine Regel, die beim Laden ([`crate::servers`]) schon gilt und an
    /// jeder Stelle, die den Schlüssel benutzt, noch einmal geprüft wird:
    /// Ein Verweis wirkt nur zusammen mit dem Endpunkt **desselben**
    /// Eintrags. Ohne gespeicherte Server sind das die flachen Schlüssel;
    /// mit ihnen muss der Eintrag, den die Session gewählt hat
    /// ([`LlmConfig::selected_server`]), genau diesen Verweis tragen, kein
    /// anderer Eintrag denselben, und sein Endpunkt dieselbe Herkunft
    /// (Schema, Host, Port) haben wie `llm.endpoint`.
    #[must_use]
    pub fn key_goes_with_endpoint(&self) -> bool {
        if self.servers.is_empty() {
            return true;
        }
        let Some(reference) = self.api_key_ref.as_deref() else {
            return true;
        };
        let Some(entry) = self
            .selected_server()
            .and_then(|name| self.servers.get(name))
        else {
            return false;
        };
        if entry.api_key_ref.as_deref() != Some(reference) {
            return false;
        }
        let shared = self
            .servers
            .values()
            .filter(|other| other.api_key_ref.as_deref() == Some(reference))
            .count();
        if shared != 1 {
            return false;
        }
        let entry_origin = entry
            .endpoint
            .as_deref()
            .and_then(|text| url::Url::parse(text).ok())
            .map(|url| url.origin());
        match (&self.endpoint, entry_origin) {
            (Some(endpoint), Some(origin)) => endpoint.origin() == origin,
            _ => false,
        }
    }

    /// Der Name des Eintrags, der für diese Auflösung gilt (HUM-400):
    /// `llm.server`, wenn ein Projekt, ein Profil oder die Session ihn setzt,
    /// sonst `llm.active`. Nie der Eintrag aus `llm.active`, wenn die Session einen
    /// anderen gewählt hat: Nur der Endpunkt des gewählten bekommt seinen
    /// Schlüssel.
    #[must_use]
    pub fn selected_server(&self) -> Option<&str> {
        self.server.as_deref().or(self.active.as_deref())
    }

    /// Host und Port des Endpunkts, normalisiert wie der Proxy jede Anfrage
    /// normalisiert ([`humanitl_core::HostName::parse`]), mit dem
    /// Standardport des Schemas.
    ///
    /// Die eine Quelle für das Ziel des Modells: die Statuszeile des
    /// Meta-Endpunkts und das Ziel des Zugangsschlüssels, an dem er in
    /// `Authorization` kein Fund ist (HUM-140). Ein Endpunkt mit Punkt am Ende
    /// (`model.lan.`) oder als IPv6-Literal ergibt damit dieselbe Form wie die
    /// Anfrage, die der Agent an ihn stellt; ein eigener Weg über `url` hätte
    /// den Schlüssel dort zu einem Fund gemacht.
    ///
    /// `None` ohne Endpunkt, ohne Host oder bei einem Host, den der Proxy
    /// nicht annähme.
    #[must_use]
    pub fn endpoint_authority(&self) -> Option<humanitl_core::Authority> {
        let endpoint = self.endpoint.as_ref()?;
        let host = humanitl_core::HostName::parse(endpoint.host_str()?).ok()?;
        let port = endpoint.port_or_known_default()?;
        Some(humanitl_core::Authority::new(host, port))
    }
}

/// Wie eine Anfrage auf eine Entscheidung wartet und beantwortet wird.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct HoldConfig {
    /// Sekunden, die eine Anfrage auf eine Entscheidung wartet, bevor sie als Zeitüberschreitung endet.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "allowed"))]
    pub timeout_secs: u64,
    /// Wo gefragt wird: in der Oberfläche, im Terminal, gar nicht, oder `upstream`: Eine Anfrage ohne Regel oder mit `ask` wird nicht gehalten, sondern geht an den Entscheidungs-Proxy aus `egress.proxy`, der dort entscheidet (nur mit `egress.proxy`). `block` bleibt endgültig, `redact` hält weiter hier.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub ask_mode: AskMode,
    /// Lässt Anfragen mit prüfsummen-sicheren Geheimnissen nur bearbeitet hinaus; keine Regel und keine Freigabe sendet sie unverändert.
    // Gesperrt für das Projekt-Profil (HUM-208): Ein geklontes Repository soll
    // die harte Sperre des Nutzers nicht still aufheben können.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub hard_block_checksum_secrets: bool,
}

impl HoldConfig {
    /// Die Vorgabe von `hold.timeout_secs`; dieselbe Zahl gilt für
    /// `egress.proxy_response_timeout_secs`, denn hinter dem
    /// Entscheidungs-Proxy wartet wie hier ein Mensch (ADR-0022).
    pub const DEFAULT_TIMEOUT_SECS: u64 = 300;

    /// Die Haltung, die ein Agent kennen muss (Briefing, Werkzeugfristen).
    ///
    /// Gleich `self`, nur bei [`AskMode::Upstream`] ist die Frist die
    /// längere aus `hold.timeout_secs` und `egress.proxy_response_timeout_secs`:
    /// Eine Anfrage ohne Regel wartet dann nicht hier, sondern auf die Antwort
    /// des Entscheidungs-Proxys, und eine `redact`-Anfrage wartet weiter hier
    /// (HUM-512). Ein Agent, dem die kürzere Frist genannt wird, bräche eine
    /// der beiden zu früh ab.
    #[must_use]
    pub fn for_agent(&self, egress: &EgressConfig) -> Self {
        let mut hold = self.clone();
        if hold.ask_mode == AskMode::Upstream {
            hold.timeout_secs = hold.timeout_secs.max(egress.proxy_response_timeout_secs);
        }
        hold
    }
}

impl Default for HoldConfig {
    fn default() -> Self {
        Self {
            timeout_secs: Self::DEFAULT_TIMEOUT_SECS,
            ask_mode: AskMode::Ui,
            hard_block_checksum_secrets: false,
        }
    }
}

/// Wo gefragt wird, wenn eine Anfrage auf eine Entscheidung wartet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AskMode {
    /// Die Oberfläche zeigt die Karte.
    Ui,
    /// Die Frage erscheint im Terminal des Agenten.
    Terminal,
    /// Es wird nicht gefragt; jede Anfrage ohne Regel läuft in die Zeitüberschreitung.
    None,
    /// Hier wird nicht gefragt; eine Anfrage ohne Regel oder mit `ask` geht an
    /// den Entscheidungs-Proxy aus `egress.proxy`, der dort entscheidet
    /// (ADR-0022, HUM-512). Nur gültig mit `egress.proxy`.
    Upstream,
}

/// Alle Caps und Zeitgrenzen (`backlog/CONVENTIONS.md` 4.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Größte Anfrage, deren Body für die Entscheidung im Speicher gehalten wird. Darüber antwortet der Proxy mit 413, außer eine Regel `allow` oder `ask` mit `stream: true` trifft die Anfrage und `hold.hard_block_checksum_secrets` ist aus: Dann geht der Body gestreamt und ungeprüft hinaus.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub hold_body_cap_bytes: u64,
    /// Größte Menge Body, die die Oberfläche als Vorschau bekommt.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "allowed"))]
    pub preview_cap_bytes: u64,
    /// Länge der Ereignis-Warteschlange je Client. Läuft sie über, meldet der Hintergrunddienst `Lagged`.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "allowed"))]
    pub event_buffer: usize,
    /// Höchstes erlaubtes Verhältnis von entpackten zu gepackten Bytes einer Vorschau.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "allowed"))]
    pub max_decompress_ratio: u32,
    /// Größte Zahl gleichzeitig angehaltener Flows. Darüber antwortet der Proxy mit 503.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub hold_max_flows: u32,
    /// Größte Summe der Bodies aller Flows, die auf eine Entscheidung warten. Darüber antwortet der Proxy mit 503.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub hold_max_bytes: u64,
    /// Sekunden bis zum Aufbau der Verbindung zum Ziel.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub connect_timeout_secs: u64,
    /// Sekunden, in denen der Client seine Anfrage-Kopfzeilen gesendet haben muss. Auf einer Keep-Alive-Verbindung ist das zugleich die Frist bis zur nächsten Anfrage, also die einzige Leerlaufgrenze der Verbindung zum Agenten; während eine Anfrage gehalten wird, läuft sie nicht.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "allowed"))]
    pub header_timeout_secs: u64,
    /// Sekunden Stille zwischen zwei Stücken eines Bodys, nicht seine Gesamtdauer. Gilt in beide Richtungen: für den Anfrage-Rumpf des Clients (danach 408) und für den gestreamten Antwort-Rumpf des Ziels (danach wird der Strom abgebrochen und die Aufzeichnung als gekürzt vermerkt). Ein großer Upload und ein langer Modell-Strom dürfen deshalb beliebig lange dauern, solange sie nicht verstummen.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "allowed"))]
    pub body_timeout_secs: u64,
    /// Größter Body, den die Aufzeichnung als Blob ablegt. Alles darüber wird nur mit Prüfsumme vermerkt.
    // Gesperrt für das Projekt-Profil (HUM-209): Der Wert bestimmt, wie viel
    // die Aufzeichnung belegt und was der Mensch beim Halten vom Body sieht.
    // Ein geklontes Repository könnte ihn sonst auf 1 KiB senken, während
    // `Allow` den ganzen Body schickt.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub recorder_max_body_bytes: u64,
    /// Größte Zahl gleichzeitiger Verbindungen aus der Sandbox je Session. Darüber antwortet der Proxy mit 503 und schließt; eine Uhr je Spanne allein hindert einen Prozess nicht daran, dieselben Ressourcen über viele Verbindungen zu binden.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "allowed"))]
    pub max_client_connections: u32,
    /// Größte Zahl abgeschlossener Flows, die der Hintergrunddienst im Speicher behält. Darüber fällt der älteste abgeschlossene heraus; die Aufzeichnung hat ihn da längst. Wartende und laufende Flows zählen nicht und fallen nie heraus. Ohne Aufzeichnung zeigt die Liste nur diese letzten Flows.
    // Gesperrt für das Projekt-Profil (HUM-556): Der Wert begrenzt den Speicher
    // des Daemons über eine lange Sitzung. Ein geklontes Repository könnte ihn
    // sonst so weit heben, dass die Grenze keine mehr ist.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub registry_max_finished_flows: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hold_body_cap_bytes: 32 * MIB,
            preview_cap_bytes: 8 * MIB,
            event_buffer: 1024,
            max_decompress_ratio: 100,
            hold_max_flows: 200,
            hold_max_bytes: 256 * MIB,
            connect_timeout_secs: 10,
            header_timeout_secs: 30,
            body_timeout_secs: 300,
            recorder_max_body_bytes: 32 * MIB,
            max_client_connections: 256,
            registry_max_finished_flows: 10_000,
        }
    }
}

/// Namensauflösung. Aufgelöst wird erst nach der Entscheidung, und nur hier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ResolverConfig {
    /// Nameserver als `IP:Port`, ohne Port gilt 53. Gesetzt fragt der Hintergrunddienst nach einer Freigabe nur noch diesen Server, über UDP mit TCP-Rückfall, und weder `/etc/resolv.conf` noch `/etc/hosts`. Leer bedeutet: der Namensdienst des Systems.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub nameserver: Option<String>,
    /// Feste Zuordnungen von Hostname zu Adresse, vor jeder Abfrage. Nicht leer meldet der Start als `CONFIG_016`, damit der Testhebel nicht unbemerkt in einem Alltagslauf steht.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub overrides: BTreeMap<String, String>,
    /// Sekunden, die eine Antwort im Zwischenspeicher bleibt.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub cache_ttl_secs: u64,
    /// Welche Adressfamilie bevorzugt wird, wenn beide vorliegen.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub prefer: IpPreference,
    /// Zusätzliche CA für Tests, als PEM und mit absolutem Pfad. Gilt nur, wenn
    /// der Hintergrunddienst mit `--allow-test-ca` gestartet wurde; ohne das Flag wird der
    /// Schlüssel nicht angenommen. Ein nicht absoluter Pfad wird schon beim
    /// Laden abgelehnt, mit und ohne Flag, statt gegen das aktuelle Verzeichnis
    /// aufgelöst zu werden. Nur in Testläufen setzen, nie im Alltag.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub test_ca: Option<PathBuf>,
}

impl Default for ResolverConfig {
    fn default() -> Self {
        Self {
            nameserver: None,
            overrides: BTreeMap::new(),
            cache_ttl_secs: 300,
            prefer: IpPreference::Ipv4,
            test_ca: None,
        }
    }
}

/// Vertrauen auf dem Weg zum Ziel (HUM-257).
///
/// Betrifft nur die Verbindungen des Hintergrunddienstes zum Ziel und zum LLM-Endpunkt.
/// Die CA, die der Proxy für die Sandbox ausstellt, ist davon unberührt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TlsConfig {
    /// Vertraut beim Ziel den Wurzeln aus der Zertifikatsablage des Systems (`/etc/ssl/certs`), wie `curl` und der Browser: Eine Firmen-CA oder eine mit `update-ca-certificates` installierte CA wird angenommen. Aus gelten nur die öffentlichen Wurzeln aus `webpki-roots`. Wirkt nach dem Neustart des Hintergrunddienstes; das Profil im Repository kann den Schlüssel nicht setzen.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub trust_system_store: bool,
}

impl Default for TlsConfig {
    fn default() -> Self {
        Self {
            trust_system_store: true,
        }
    }
}

/// Der Weg hinaus über einen Entscheidungs-Proxy des Nutzers (ADR-0022,
/// HUM-511).
///
/// Ohne `egress.proxy` ist nichts davon wirksam: Humanitl ist der einzige
/// Proxy, löst erst nach seiner Entscheidung auf und prüft jedes Ziel auf
/// private Adressen (ADR-0006). Jeder Schlüssel ist im Profil im Repository
/// gesperrt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EgressConfig {
    /// Adresse eines Entscheidungs-Proxys des Nutzers als `http://HOST:PORT` (etwa mitmproxy). Gesetzt verlässt jede erlaubte Anfrage des Agenten den Hintergrunddienst über diesen Proxy; `https` geht als `CONNECT`-Tunnel, in dem Humanitl TLS neu aufbaut, `http` als Anfrage in absoluter Form. Anfragen des Hintergrunddienstes selbst (Suche nach Modellservern, Update-Prüfung) bleiben direkt. Die Prüfung auf private Adressen gilt dem Ziel, nie diesem Proxy; er darf auf `127.0.0.1` laufen. Leer heißt: kein Entscheidungs-Proxy, nichts ändert sich. Wirkt nach dem Neustart des Hintergrunddienstes.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"), with = "Option<String>")]
    pub proxy: Option<url::Url>,
    /// Absoluter Pfad der PEM-Datei mit der CA des Entscheidungs-Proxys, bei mitmproxy `~/.mitmproxy/mitmproxy-ca-cert.pem` (ausgeschrieben, ohne `~`). Ihr wird nur auf dem Weg über `egress.proxy` vertraut, zusätzlich zu den Ankern aus `tls.trust_system_store`, nie auf einer direkten Verbindung. Wirkt nach dem Neustart des Hintergrunddienstes.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub proxy_ca: Option<PathBuf>,
    /// Verweis auf die Zugangsdaten des Entscheidungs-Proxys als `NUTZER:PASSWORT` (geteilt am ersten Doppelpunkt; das Passwort darf Leerzeichen tragen) im Schlüsselbund oder, wenn er nicht antwortet, in einer Datei mit `0600` (`CONFIG_019`), nie die Daten selbst: `secret-service:humanitl/egress-proxy`, unter macOS `keychain:humanitl/egress-proxy`, oder `file:egress-proxy`. Gesetzt wird er mit `humanitl egress auth set` oder in den Einstellungen; der Hintergrunddienst schickt sie als `Proxy-Authorization: Basic` nur an diesen Proxy. Leer heißt: ohne Anmeldung.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub proxy_auth_ref: Option<String>,
    /// Wer den Namen des Ziels auflöst, wenn `egress.proxy` gesetzt ist. `proxy` (Vorgabe): Humanitl löst nichts auf und schickt `CONNECT host:port`, der Entscheidungs-Proxy löst nach seiner Entscheidung auf; Humanitl lehnt vorher nur private IP-Literale und lokale Namen ab (`localhost`, `*.localhost`, `*.local`, `*.internal`, `*.home.arpa` und jeden Namen ohne Punkt, etwa `metadata`), und das bei beiden Werten, bevor irgendetwas aufgelöst wird. Ein öffentlicher Name, der auf eine private Adresse zeigt, ist dann Sache des Entscheidungs-Proxys. `humanitl`: Humanitl löst nach seiner Entscheidung auf, prüft die Adresse wie ohne zweiten Proxy und schickt `CONNECT IP:PORT`; die DNS-Anfrage verlässt den Rechner dann, bevor der Entscheidungs-Proxy entschieden hat.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub proxy_resolve: ProxyResolve,
    /// Sekunden, die der Hintergrunddienst über `egress.proxy` auf den Kopf der Antwort wartet, auch nach einem gestreamten Upload, weil dort ein Mensch entscheiden kann. `CONNECT` und der TLS-Handschlag behalten `limits.connect_timeout_secs` und `limits.header_timeout_secs`. Läuft die Frist ab, bekommt der Agent `502`.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub proxy_response_timeout_secs: u64,
}

impl EgressConfig {
    /// Die Vorgabe von `egress.proxy_response_timeout_secs`: dieselbe wie
    /// `hold.timeout_secs`, denn hinter dem Proxy wartet wie in Humanitl
    /// ein Mensch.
    pub const DEFAULT_RESPONSE_TIMEOUT_SECS: u64 = HoldConfig::DEFAULT_TIMEOUT_SECS;

    /// Der Name, unter dem `humanitl egress auth set` die Zugangsdaten
    /// ablegt: `secret-service:humanitl/egress-proxy`, unter macOS
    /// `keychain:humanitl/egress-proxy`, oder die Datei `egress-proxy.key`.
    pub const CREDENTIALS_NAME: &'static str = "egress-proxy";

    /// `host:port` des Entscheidungs-Proxys, für Zeilen wie „Egress: über
    /// HOST:PORT"; `None` ohne `egress.proxy`.
    #[must_use]
    pub fn proxy_address(&self) -> Option<String> {
        let url = self.proxy.as_ref()?;
        let host = url.host_str()?;
        let port = url.port_or_known_default()?;
        Some(format!("{host}:{port}"))
    }
}

impl Default for EgressConfig {
    fn default() -> Self {
        Self {
            proxy: None,
            proxy_ca: None,
            proxy_auth_ref: None,
            proxy_resolve: ProxyResolve::Proxy,
            proxy_response_timeout_secs: Self::DEFAULT_RESPONSE_TIMEOUT_SECS,
        }
    }
}

/// Wer den Namen des Ziels auflöst, wenn ein Entscheidungs-Proxy hinter
/// Humanitl steht (ADR-0022).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProxyResolve {
    /// Der Entscheidungs-Proxy, nach seiner Entscheidung; Humanitl schickt den
    /// Namen.
    #[default]
    Proxy,
    /// Humanitl, nach seiner eigenen Entscheidung; es schickt die geprüfte
    /// Adresse.
    Humanitl,
}

impl ProxyResolve {
    /// Der Wert, wie er in `config.toml` steht.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Proxy => "proxy",
            Self::Humanitl => "humanitl",
        }
    }
}

/// Welche Adressfamilie zuerst versucht wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IpPreference {
    /// IPv4 zuerst.
    Ipv4,
    /// IPv6 zuerst.
    Ipv6,
}

/// Erkennung von Geheimnissen und persönlichen Daten in Anfragen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FindingsConfig {
    /// Schaltet die Erkennung ganz ab. Aus bedeutet: keine Markierungen, keine Pseudonyme.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub enabled: bool,
    /// Eigene Begriffe, die als Fund gelten, zum Beispiel ein Projektname oder ein Kundenname.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "allowed"))]
    pub user_terms: Vec<String>,
    /// Domains, deren Mailadressen kein Fund sind, zum Beispiel die eigene Firma.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub email_allow_domains: Vec<String>,
    /// Prüfsummen (SHA-256, hex) einzelner Werte, die nie wieder als Fund erscheinen.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub ignored_hashes: Vec<String>,
}

impl Default for FindingsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            user_terms: Vec::new(),
            email_allow_domains: Vec::new(),
            ignored_hashes: Vec::new(),
        }
    }
}

/// Rücktausch von Pseudonymen in den Antworten des LLM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PseudonymConfig {
    /// Ersetzt Pseudonyme in Text-Antworten wieder durch den Originalwert.
    #[schemars(extend(
        "x-tier" = "advanced",
        "x-project-scope" = "denied",
        "x-pending-issue" = "HUM-079"
    ))]
    pub translate_responses: bool,
    /// Größte Antwort, die für den Rücktausch gepuffert wird. Alles darüber läuft unverändert durch.
    #[schemars(extend(
        "x-tier" = "expert",
        "x-project-scope" = "denied",
        "x-pending-issue" = "HUM-079"
    ))]
    pub max_response_bytes: u64,
}

impl Default for PseudonymConfig {
    fn default() -> Self {
        Self {
            translate_responses: true,
            max_response_bytes: 8 * MIB,
        }
    }
}

/// Verweis auf das Sandbox-Profil und den Projektordner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SandboxRef {
    /// Name des Profils unter `profiles/sandbox/`, ohne Endung.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub profile: String,
    /// Projektordner, der als `/work` eingehängt wird. Leer bedeutet: das aktuelle Verzeichnis.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "denied"))]
    pub work_dir: Option<PathBuf>,
    /// Ob der Agent im Projektordner schreiben darf.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "denied"))]
    pub work_mode: WorkMode,
    /// Wohin die Änderungen des Agenten gehen. `direct` schreibt in den Projektordner; `disposable` legt ihn nur lesbar unter eine Schicht (unter Linux im Arbeitsspeicher), und nach der Session entscheidet der Mensch, welche Änderungen er übernimmt (`humanitl sandbox changes`, `apply`, `discard`). `auto`, die Vorgabe, ist `disposable`, wo das System es kann (Linux, bubblewrap 0.11 oder neuer, Laufzeitverzeichnis auf tmpfs, Projekt schreibbar eingehängt), sonst `direct`, und der Start sagt dann mit `SANDBOX_033`, warum (HUM-357). Ein ausdrücklich gesetztes `disposable` fällt nie zurück: Wo es nicht geht, lehnt der Start mit `SANDBOX_030` ab. Unter macOS ist die Schicht ein APFS-Klon des Projekts statt eines Overlays; geht der Klon nicht, gilt dieselbe Regel (HUM-374).
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "denied"))]
    pub mode: SandboxMode,
    /// Zusätzliche Umgebungsvariablen für die Sandbox; sie überschreiben gleichnamige Einträge aus dem `[env]` des Profils. Der Schlüssel lässt sich aus der Umgebung des Prozesses setzen und ist damit nur so vertrauenswürdig wie die Shell, aus der Humanitl startet; die Variablen des dynamischen Linkers (`LD_PRELOAD`, `LD_AUDIT`, `LD_LIBRARY_PATH`) werden deshalb abgelehnt, sie liefen vor dem seccomp-Filter des Shims.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub env: BTreeMap<String, String>,
    /// Welches Sandbox-Backend startet. `auto`, die Vorgabe, ist bubblewrap unter Linux und Seatbelt unter macOS. Ein gewähltes Backend fällt nie auf ein anderes zurück: Gibt es es auf diesem System nicht, lehnt der Start mit `SANDBOX_034` ab; liegt es unter `sandbox.min_isolation`, mit `SANDBOX_035`; verlangt das Sandbox-Profil ein anderes, mit `SANDBOX_036`. `qemu`, die Stufe „Eigener Kernel" unter Linux auf x86-64, ist seit HUM-449 zugelassen: Ein Start damit läuft in einer Micro-VM mit eigenem Gastkern, und fehlt eine ihrer Voraussetzungen, lehnt er mit `SANDBOX_045` ab; unter macOS gibt es sie nicht. Im Profil im Repository gesperrt; ein Client darf den Schlüssel für eine Session setzen (`cli_overrides`), die Untergrenze gilt auch dann.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "denied"))]
    pub backend: SandboxBackendName,
    /// Die schwächste Isolationsstufe, mit der eine Session starten darf: `policy` (Kernel-Richtlinie, Seatbelt), `namespaces` (Namensräume über dem geteilten Kernel des Hosts, bubblewrap und Podman) oder `kernel` (ein eigener Gastkern in einer Micro-VM, das Backend `qemu`). Liegt das gewählte Backend darunter, lehnt der Start mit `SANDBOX_035` ab, statt ein anderes zu nehmen. Über alle Ebenen gilt der strengste Wert, nicht der oberste: Ein Profil im Repository darf die Untergrenze heben, und weder ein Projekt noch die Umgebung noch die Kommandozeile senkt sie unter das, was eine andere Ebene verlangt.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub min_isolation: MinIsolation,
    /// Einstellungen der Container-Engine als Backend (HUM-433). Sie wirken, wenn `sandbox.backend` die Engine wählt; ihre Stufe ist `namespaces` und zugelassen. Die Stufe `kernel` ist ein eigenes Backend mit der Gruppe `sandbox.qemu`.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub podman: PodmanConfig,
    /// Einstellungen der Stufe „Eigener Kernel", einer Micro-VM mit eigenem Gastkern (HUM-464, ADR-0021). Sie wirken, wenn `sandbox.backend` sie wählt; die Stufe ist seit HUM-449 zugelassen, und die Liste der Backends und `humanitl doctor` prüfen, ob ihre Voraussetzungen da sind.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub qemu: QemuConfig,
}

impl Default for SandboxRef {
    fn default() -> Self {
        Self {
            profile: "default".to_owned(),
            work_dir: None,
            work_mode: WorkMode::Rw,
            mode: SandboxMode::Auto,
            env: BTreeMap::new(),
            backend: SandboxBackendName::Auto,
            min_isolation: MinIsolation::Policy,
            podman: PodmanConfig::default(),
            qemu: QemuConfig::default(),
        }
    }
}

/// Der Name eines Sandbox-Backends in `sandbox.backend` (HUM-431).
///
/// Welche dieser Namen ein Build starten kann und welche zugelassen sind,
/// entscheidet die Sandbox-Crate (`humanitl_sandbox::ADMITTED_BACKENDS`); das
/// Schema nennt alle, damit eine Datei auf jedem System gültig bleibt und
/// erst der Start sagt, was hier fehlt.
///
/// Den Text je Name kennt nur die Sandbox-Crate
/// (`humanitl_sandbox::backend_name`): Der Name eines Adapters steht außerhalb
/// seines Adapters genau einmal, im Wert des Schemas (HUM-145).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SandboxBackendName {
    /// Das Backend des Systems: bubblewrap unter Linux, Seatbelt unter macOS.
    #[default]
    Auto,
    /// bubblewrap, unter Linux.
    #[serde(rename = "bwrap")]
    Bubblewrap,
    /// Rootless Podman, unter Linux.
    Podman,
    /// Seatbelt mit `sandbox-exec`, unter macOS.
    Seatbelt,
    /// Die Stufe „Eigener Kernel": eine Micro-VM mit eigenem Gastkern, unter Linux auf
    /// x86-64 (HUM-464, ADR-0021).
    Qemu,
}

impl SandboxBackendName {
    /// Alle Namen, in der Reihenfolge des Schemas.
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::Bubblewrap,
        Self::Podman,
        Self::Seatbelt,
        Self::Qemu,
    ];
}

/// Die Untergrenze der Isolation in `sandbox.min_isolation` (HUM-431),
/// geordnet von schwach nach stark: Eine Untergrenze vergleicht mit `>=`, und
/// beim Mischen der Ebenen gewinnt das Maximum (`crate::load`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum MinIsolation {
    /// Eine Kernel-Richtlinie über einem Prozess, der die echten Pfade sieht.
    #[default]
    Policy,
    /// Namensräume über dem geteilten Kernel des Hosts.
    Namespaces,
    /// Ein eigener Gastkern in einer Micro-VM.
    Kernel,
}

impl MinIsolation {
    /// Die drei, von schwach nach stark.
    pub const ALL: [Self; 3] = [Self::Policy, Self::Namespaces, Self::Kernel];

    /// Der Name, wie er in `config.toml` steht.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Policy => "policy",
            Self::Namespaces => "namespaces",
            Self::Kernel => "kernel",
        }
    }

    /// Liest `policy`, `namespaces` oder `kernel`, genau so geschrieben;
    /// alles andere ist `None`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.as_str() == text)
    }
}

/// Die Einstellungen des Backends `podman` (HUM-431).
///
/// Keiner der Werte schwächt eine der drei Garantien: Netz, Einhängungen,
/// Fähigkeiten und Filter legt der Adapter fest, nicht die Konfiguration.
/// Hier stehen nur Programm, Laufzeit, Wurzel und die Grenzen der Ressourcen;
/// was eine Garantie lockern würde (`--network`, `--privileged`, ein
/// zusätzlicher Bind), hat keinen Schlüssel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PodmanConfig {
    /// Das Programm `podman`, als absoluter Pfad. Leer heißt: die Suche im `PATH` des Hintergrunddienstes.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub program: Option<PathBuf>,
    /// Die OCI-Laufzeit: `crun`, die den Kern des Hosts teilt (Stufe `namespaces`). Einen eigenen Gastkern startet nicht Podman, sondern das Backend `qemu`; die frühere Laufzeit dafür lehnt das Laden mit `CONFIG_023` ab.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub runtime: PodmanRuntime,
    /// Die Wurzel der Sandbox: `host` ist ein leeres, nur lesbares Verzeichnis mit den Einhängungen des Sandbox-Profils, `image` ein lokales OCI-Abbild aus `sandbox.podman.image`, das ein Start nie zieht.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub rootfs: PodmanRootfs,
    /// Das Abbild für `rootfs = "image"`, immer mit Digest (`name@sha256:` und 64 Hex-Ziffern); bei `rootfs = "image"` Pflicht. Vor jedem Start prüft der Hintergrunddienst, dass genau dieser Digest im lokalen Speicher liegt (sonst `SANDBOX_043`); ein Start zieht nie, das tut nur `humanitl sandbox image pull`, und das Ziehen nutzt das Netz direkt, nicht durch den Proxy.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub image: Option<String>,
    /// Arbeitsspeicher der Sandbox in MiB, mindestens 256 und höchstens der Arbeitsspeicher des Hosts. Die Obergrenze prüft der Start dieses Backends (`CONFIG_003`), nicht das Laden: Ein Wert über diesem Rechner hält kein anderes Backend auf. Leer heißt: der Start leitet ihn vom Host ab (die Hälfte seines Arbeitsspeichers, höchstens 4096), damit die Vorgabe auf jedem Rechner gilt.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub memory_mib: Option<u64>,
    /// Zahl der CPUs der Sandbox, mindestens 1 und höchstens die Zahl der CPUs, die der Hintergrunddienst nutzen darf. Die Obergrenze prüft der Start dieses Backends (`CONFIG_003`), nicht das Laden. Leer heißt: der Start leitet sie vom Host ab (die Hälfte seiner CPUs, mindestens 1, höchstens 4).
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub cpus: Option<u32>,
    /// Größte Zahl von Prozessen und Threads in der Sandbox, mindestens 64.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub pids_limit: u64,
    /// Sekunden, die ein Start auf die laufende Sandbox wartet, bevor er abbricht, 1 bis 600.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub start_timeout_secs: u64,
}

impl Default for PodmanConfig {
    fn default() -> Self {
        Self {
            program: None,
            runtime: PodmanRuntime::Crun,
            rootfs: PodmanRootfs::Host,
            image: None,
            memory_mib: None,
            cpus: None,
            pids_limit: 4096,
            start_timeout_secs: 30,
        }
    }
}

/// Die OCI-Laufzeit unter Podman (HUM-431).
///
/// Seit HUM-464 nur noch die des geteilten Kerns: Die Stufe „Eigener Kernel" ist ein
/// eigenes Backend (`sandbox.backend = "qemu"`, ADR-0021). Den früheren Wert
/// lehnt das Laden mit `CONFIG_023` ab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PodmanRuntime {
    /// Namensräume über dem geteilten Kern des Hosts.
    #[default]
    Crun,
}

impl PodmanRuntime {
    /// Der Name, wie er in `config.toml` steht.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Crun => "crun",
        }
    }
}

/// Der Wert von `sandbox.podman.runtime`, den es bis HUM-464 gab: die
/// Laufzeit der Stufe „Eigener Kernel" unter Podman. Das Laden lehnt ihn aus jeder
/// Ebene mit `CONFIG_023` ab und nennt den Weg zum Backend der Stufe „Eigener Kernel",
/// statt ihn als unbekannten Wert (`CONFIG_003`) abzutun.
pub(crate) const RETIRED_KERNEL_RUNTIME: &str = "krun";

/// Die Einstellungen der Stufe „Eigener Kernel", Backend `qemu` (HUM-464, ADR-0021).
///
/// Wie unter [`PodmanConfig`] schwächt keiner der Werte eine der drei
/// Garantien: Netz, Geräte, Gefängnisse der Hilfsprozesse und die eine Tür
/// legt der Adapter fest (HUM-444), nicht die Konfiguration. Hier stehen nur
/// die Grenzen der Ressourcen, der Kernel des Gasts und wo die Programme
/// liegen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct QemuConfig {
    /// Zahl der virtuellen CPUs der Micro-VM, mindestens 1 und höchstens die Zahl der CPUs, die der Hintergrunddienst nutzen darf. Die Obergrenze prüft der Start dieses Backends (`CONFIG_003`), nicht das Laden. Leer heißt: der Start leitet sie vom Host ab (die Hälfte seiner CPUs, mindestens 1, höchstens 4).
    #[schemars(extend(
        "x-tier" = "advanced",
        "x-project-scope" = "denied"
    ))]
    pub cpus: Option<u32>,
    /// Arbeitsspeicher der Micro-VM in MiB, mindestens 256 und höchstens der Arbeitsspeicher des Hosts. Die Obergrenze prüft der Start dieses Backends (`CONFIG_003`), nicht das Laden: Ein Wert über diesem Rechner hält kein anderes Backend auf. Leer heißt: der Start leitet ihn vom Host ab (die Hälfte seines Arbeitsspeichers, höchstens 4096).
    #[schemars(extend(
        "x-tier" = "advanced",
        "x-project-scope" = "denied"
    ))]
    pub memory_mib: Option<u64>,
    /// Das Kernel-Abbild des Gasts, als absoluter Pfad einer lesbaren Datei. Leer heißt: der Kernel des Hosts, `/boot/vmlinuz-` mit der Fassung aus `uname -r`.
    #[schemars(extend(
        "x-tier" = "expert",
        "x-project-scope" = "denied"
    ))]
    pub kernel: Option<PathBuf>,
    /// Das Verzeichnis der Module dieses Kernels, als absoluter Pfad; der Gast lädt daraus die Module für vsock und sperrt danach das Laden weiterer. Leer heißt: `/usr/lib/modules/` mit der Fassung des Kernels.
    #[schemars(extend(
        "x-tier" = "expert",
        "x-project-scope" = "denied"
    ))]
    pub modules: Option<PathBuf>,
    /// Sekunden, die ein Start auf den Gast wartet, bevor er abbricht, 1 bis 600.
    #[schemars(extend(
        "x-tier" = "expert",
        "x-project-scope" = "denied"
    ))]
    pub start_timeout_secs: u64,
    /// Der Emulator der Maschine (`qemu-system-x86_64`), als absoluter Pfad. Leer heißt: die Suche im `PATH` des Hintergrunddienstes.
    #[schemars(extend(
        "x-tier" = "expert",
        "x-project-scope" = "denied"
    ))]
    pub qemu: Option<PathBuf>,
    /// Der Dienst für die Dateisysteme des Gasts (`virtiofsd`), als absoluter Pfad. Leer heißt: die Suche im `PATH` des Hintergrunddienstes, danach `/usr/libexec/virtiofsd`.
    #[schemars(extend(
        "x-tier" = "expert",
        "x-project-scope" = "denied"
    ))]
    pub virtiofsd: Option<PathBuf>,
    /// Das vsock-Gerät der Tür (`vhost-device-vsock`), als absoluter Pfad. Leer heißt: die Suche im `PATH` des Hintergrunddienstes.
    #[schemars(extend(
        "x-tier" = "expert",
        "x-project-scope" = "denied"
    ))]
    pub vhost_device_vsock: Option<PathBuf>,
}

impl Default for QemuConfig {
    fn default() -> Self {
        Self {
            cpus: None,
            memory_mib: None,
            kernel: None,
            modules: None,
            start_timeout_secs: 30,
            qemu: None,
            virtiofsd: None,
            vhost_device_vsock: None,
        }
    }
}

/// Die Wurzel einer Podman-Sandbox (HUM-431).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PodmanRootfs {
    /// Ein leeres, nur lesbares Verzeichnis mit den Einhängungen des Profils.
    #[default]
    Host,
    /// Ein lokales OCI-Abbild mit Digest.
    Image,
}

/// Wohin die Änderungen des Agenten am Projektordner gehen (HUM-350).
///
/// Ob der Mensch einen Modus gewählt hat oder die Vorgabe gilt, steht im Wert
/// selbst (HUM-357): `auto` ist die Vorgabe und darf auf `direct`
/// zurückfallen, `disposable` ist eine Wahl und fällt nie zurück. Ein Wert
/// statt einer Buchführung, welche Ebene den Schlüssel gesetzt hat: Wer
/// `auto` ausdrücklich schreibt, will genau die Vorgabe, und Formular,
/// Kommandozeile und Leitung kennen dieselben drei Namen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    /// Die Vorgabe: `disposable`, wo das System es kann, sonst `direct` mit
    /// einem Hinweis (HUM-357).
    #[default]
    Auto,
    /// In den Projektordner selbst, wie vor HUM-350.
    Direct,
    /// In eine Schicht im Arbeitsspeicher über dem nur lesbaren Projektordner.
    Disposable,
}

impl SandboxMode {
    /// Der Name, wie er in `config.toml` und auf der Leitung steht.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Direct => "direct",
            Self::Disposable => "disposable",
        }
    }

    /// Liest `auto`, `direct` oder `disposable`, ohne Rücksicht auf Groß- und
    /// Kleinschreibung und Leerraum; alles andere ist `None`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "direct" => Some(Self::Direct),
            "disposable" => Some(Self::Disposable),
            _ => None,
        }
    }
}

/// Ob der Projektordner schreibbar eingehängt wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkMode {
    /// Nur lesen.
    Ro,
    /// Lesen und schreiben.
    Rw,
}

/// Welcher Agent startet und wie er begrüßt wird.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AgentRef {
    /// Kennung des Adapters, zum Beispiel `opencode`.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub adapter: String,
    /// Ersetzt die Kommandozeile des Adapters vollständig. Leer bedeutet: die des Adapters.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub command: Option<Vec<String>>,
    /// Die Instruktionsdatei, die der Agent in der Sandbox vorfindet.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub briefing: AgentBriefing,
    /// Einstellungen, die nur der Adapter `pi` liest (HUM-309).
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub pi: PiAgentConfig,
}

impl Default for AgentRef {
    /// Ungesetzt ist der Adapter der erste des Registers (GitHub #200). Das
    /// ist nur der letzte Rückfall: Steht `agent.adapter` in keiner Ebene,
    /// wählt der Startvorschlag den zuletzt benutzten oder den ersten
    /// bereiten Agenten (`humanitl_ipc::default_agent`), und mit dieser Wahl
    /// startet ein neuer Ordner.
    fn default() -> Self {
        Self {
            adapter: humanitl_core::agents::AGENT_IDS
                .first()
                .copied()
                .unwrap_or_default()
                .to_owned(),
            command: None,
            briefing: AgentBriefing::default(),
            pi: PiAgentConfig::default(),
        }
    }
}

/// Was der Adapter `pi` zusätzlich in die Sandbox bringt (HUM-309).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PiAgentConfig {
    /// Lädt die pi-Erweiterung `pi-web-access` (Websuche und Abruf von Seiten), wenn sie mit `npm install -g` installiert ist (`sudo npm install -g --ignore-scripts pi-web-access`). `auto` lädt sie, wenn die Sandbox sie findet, `on` ebenso und meldet `AGENT_007`, wenn sie fehlt, `off` lädt sie nie. Jede Anfrage der Erweiterung geht wie jede andere durch den Proxy. Im Profil im Repository gesperrt: fremden Code in den Agenten zu laden, entscheidet der Nutzer.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub web_access: PiWebAccess,
}

/// Ob der Adapter `pi` die Erweiterung `pi-web-access` lädt (HUM-309).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PiWebAccess {
    /// Laden, wenn die Sandbox das Paket findet; sonst still ohne.
    #[default]
    Auto,
    /// Laden; fehlt das Paket, sagt es ein Befund (`AGENT_007`).
    On,
    /// Nie laden.
    Off,
}

/// Die kurze Einweisung, die der Agent in der Sandbox vorfindet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AgentBriefing {
    /// Legt die Instruktionsdatei des Agenten in der Sandbox an.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub enabled: bool,
}

impl Default for AgentBriefing {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Aufzeichnung der Flows in Datenbank und Blob-Speicher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RecorderConfig {
    /// Bodies bis zu dieser Größe stehen in der Datenbank, größere als Datei im Blob-Speicher.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "allowed"))]
    pub inline_max_bytes: u64,
    /// Tage, die eine Aufzeichnung (Anfragen, Antworten, Bodies) aufgehoben wird; 0 heißt nie löschen. Ein täglicher Durchgang löscht, was älter ist, und vermerkt jede Löschung im Audit-Log (`recorder.retention_applied`). Die Frist setzt die Speicherbegrenzung aus DSGVO Art. 5 Abs. 1 lit. e um: Personenbezogenes in Anfragen bleibt nicht länger als nötig liegen. Das manipulationserkennbare Protokoll löscht dieser Durchgang nie.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub retention_days: u32,
}

impl Default for RecorderConfig {
    fn default() -> Self {
        Self {
            inline_max_bytes: 256 * KIB,
            // 180 Tage, festgelegt in HUM-051. Bis dahin standen hier 90.
            retention_days: 180,
        }
    }
}

/// Das manipulationserkennbare Protokoll in `audit.jsonl` (HUM-050).
///
/// Die ganze Gruppe ist für das Profil im Repository gesperrt: Ein geklontes
/// Repository, das `anchor_every` hochsetzt, vergrößerte das Fenster, in dem
/// ein gekürztes Log unbemerkt bleibt, und eines, das `fsync_every` hochsetzt,
/// das, in dem ein Absturz Records kostet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AuditConfig {
    /// Jeder wievielte Record ein Anker ist, in der Datei und zugleich in der Datenbank. Records hinter dem letzten Anker kann jemand mit Zugriff auf die Datei am Ende abschneiden, ohne dass die Prüfung es merkt; ein kleinerer Wert macht dieses Fenster kleiner. Beim Beenden des Hintergrunddienstes wird immer geankert.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub anchor_every: u32,
    /// Tage, die ein Record im Audit-Log aufgehoben wird; 0 heißt für immer. Ein täglicher Durchgang löscht die Records am Anfang des Protokolls, die älter sind, und dokumentiert den Schnitt mit einem Record `audit.pruned` samt Anker; die Prüfung erkennt den so dokumentierten Anfang an, einen Anfang ohne ihn meldet sie weiter als Bruch. Ein Protokoll, dessen Verkettung nicht hält, wird nicht gekürzt. Was in den gelöschten Records stand, beweist das Protokoll danach nicht mehr; die Anker in `audit_anchors` bleiben stehen.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub retention_days: u32,
    /// Obergrenze für die Größe des Audit-Logs in Bytes; 0 heißt keine Grenze, sonst 2097152 (2 MiB) bis 1099511627776 (1 TiB). Derselbe Durchgang wie bei `audit.retention_days`, beim Start und danach täglich, löscht ganze Records am Anfang des Protokolls, das Älteste zuerst, bis die Datei samt dem Record `audit.pruned` und seinem Anker unter der Grenze liegt; zwischen zwei Durchgängen kann sie darüber wachsen. Der neueste Record bleibt immer stehen; ist er länger als 1 MiB, kann das Log mit ihm über der Grenze bleiben, und der Hintergrunddienst meldet das im Protokoll. Ein Protokoll, dessen Verkettung nicht hält, wird nicht gekürzt. Der Durchgang braucht kurz Platz für eine Kopie des Rests neben der Datei; fehlt er, bleibt das Log, wie es war, und der nächste Durchgang versucht es erneut.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub max_bytes: u64,
    /// Nach wie vielen Records der Hintergrunddienst das Audit-Log auf die Platte zwingt (fsync). Spätestens nach einer Sekunde und vor jedem Anker geschieht es ohnehin.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub fsync_every: u32,
}

impl Default for AuditConfig {
    fn default() -> Self {
        Self {
            anchor_every: 100,
            retention_days: 0,
            max_bytes: 0,
            fsync_every: 50,
        }
    }
}

/// Sprache, Erscheinungsbild und Meldungen der Oberfläche.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct UiConfig {
    /// Sprache der Oberfläche.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "allowed"))]
    pub language: Language,
    /// Erscheinungsbild der Oberfläche.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub theme: Theme,
    /// Meldung des Systems, wenn eine Anfrage wartet und das Fenster nicht vorn ist.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub notifications: bool,
    /// Hinweiszeile des Hintergrunddienstes, wenn eine Anfrage des Agenten auf eine Entscheidung wartet oder entschieden ist. Sie geht als eigener Rahmen an jeden Client, nie in den Bytestrom des Agenten: Wer am Terminal sitzt, sieht sie in der Fußzeile der Einstellungen über dem Agenten; in das Terminal des Agenten schreibt die Kommandozeile sie nicht (GitHub #12), dort klingelt statt dessen `terminal.bell_on_hold`; nur wenn ihre Ausgabe in eine Datei oder Pipe geht, steht sie dort zwischen den Bytes. Die Oberfläche zeigt sie im Streifen über dem Terminal. Der Streifen bleibt in jedem Fall, weil er aus dem Ereignisstrom kommt; dieser Schalter betrifft nur den Rahmen.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "allowed"))]
    pub terminal_notices: bool,
    /// Welche Felder die Statuszeile einer Session zeigt (ADR-0026 Punkt 2): eine Auswahl aus `holds`, `service`, `last_block`, `isolation`, `folder`, `network`, `model`, `agent` und `changes`, Vorgabe alle neun. Die Einstellung nimmt Felder heraus und ordnet nie um: Die Reihenfolge ist immer die eben genannte, gleich, wie die Liste sortiert ist. `holds` und `service` lassen sich nicht herausnehmen; eine Liste ohne sie gilt, und beide stehen trotzdem da. Ein unbekannter Name ist `CONFIG_003`. Gilt für `humanitl sessions watch` und die Statuszeile im Terminal einer Session.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub status_fields: Vec<StatusField>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            language: Language::En,
            theme: Theme::Dark,
            notifications: true,
            terminal_notices: true,
            status_fields: StatusField::ALL.to_vec(),
        }
    }
}

/// Ein Feld der Statuszeile einer Session (`ui.status_fields`, ADR-0026
/// Punkt 2). Die Reihenfolge der Varianten ist die der Zeile; die
/// Kommandozeile (`status_text::ORDER`) und die App (1.4a) folgen ihr.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusField {
    /// Die Anfragen, die auf eine Entscheidung warten, mit der nächsten Frist.
    Holds,
    /// Ein Problem des Hintergrunddiensts, oder dass er nicht erreichbar ist.
    Service,
    /// Die letzte Anfrage dieser Session, die Humanitl nicht zugestellt hat.
    LastBlock,
    /// Die Isolationsstufe.
    Isolation,
    /// Der Ordnermodus.
    Folder,
    /// Der Netzmodus.
    Network,
    /// Der Modellserver und wo er liegt.
    Model,
    /// Der Agent mit Version und Quelle.
    Agent,
    /// Die Änderungen der Arbeitskopie.
    Changes,
}

impl StatusField {
    /// Alle neun, in der Reihenfolge der Zeile.
    pub const ALL: [Self; 9] = [
        Self::Holds,
        Self::Service,
        Self::LastBlock,
        Self::Isolation,
        Self::Folder,
        Self::Network,
        Self::Model,
        Self::Agent,
        Self::Changes,
    ];

    /// Der Name, wie er in `config.toml` steht.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Holds => "holds",
            Self::Service => "service",
            Self::LastBlock => "last_block",
            Self::Isolation => "isolation",
            Self::Folder => "folder",
            Self::Network => "network",
            Self::Model => "model",
            Self::Agent => "agent",
            Self::Changes => "changes",
        }
    }

    /// Ob die Einstellung das Feld nie herausnimmt (`holds`, `service`).
    #[must_use]
    pub const fn always_shown(self) -> bool {
        matches!(self, Self::Holds | Self::Service)
    }
}

/// Sprache der Oberfläche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// Englisch.
    En,
    /// Deutsch.
    De,
}

/// Erscheinungsbild der Oberfläche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Dunkel.
    Dark,
    /// Hell.
    Light,
    /// Der Einstellung des Systems folgen.
    System,
}

/// Das Terminal der Kommandozeile, wenn sie an einer Session hängt
/// (`humanitl sandbox attach`, `humanitl run -- CMD` an einem Terminal,
/// `humanitl go`; HUM-279, GitHub #10), und die Ladeanimation von
/// `humanitl go` (HUM-496).
///
/// Die Oberfläche hat ihr eigenes Terminal und liest hier nichts: Dort hängt
/// sich ab, wer den Bereich schließt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TerminalConfig {
    /// Die Präfixtaste mit ihrer festen Tabelle; die Beschreibung im Schema
    /// entsteht aus [`crate::prefix::TABLE`] (GitHub #10).
    #[schemars(
        description = crate::prefix::schema_description(),
        extend("x-tier" = "advanced", "x-project-scope" = "denied")
    )]
    pub prefix: String,
    /// `Ctrl+,` öffnet die Einstellungen ohne Präfix, aber nur, solange der Agent im Terminal das kitty-Tastaturprotokoll eingeschaltet hat (`CSI > Flags u`, abgeschaltet mit `CSI < u`): Nur dann schickt das Terminal für diese Taste eine eigene Folge (`CSI 44 ; 5 u`). Die Kommandozeile schaltet das Protokoll nie selbst ein. Mit `false` oder ohne Präfix (`terminal.prefix = "none"`) geht auch diese Folge an den Agenten.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub direct_keys: bool,
    /// Die Ladeanimation von `humanitl go`: eine sich drehende Faust aus dem Logo, solange die Session startet, mindestens eine Sekunde lang und nie länger als der Start. Sie erscheint nur, wenn Ausgabe und Fehlerausgabe ein Terminal sind und `--json` fehlt, mit `NO_COLOR` ohne Farbe. `false` schaltet sie ab.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub splash: bool,
    /// Eine neue Anfrage, die auf eine Entscheidung wartet, klingelt im Terminal der Session (`humanitl sandbox attach`, `humanitl run -- CMD` an einem Terminal, `humanitl go`): ein `BEL`-Byte zwischen zwei ganzen Stücken der Ausgabe des Agenten, nie mitten in einer Steuerfolge, höchstens eines je Sekunde. Text schreibt die Kommandozeile dafür nie in das Terminal des Agenten. Solange eine Ansicht über dem Agenten steht (Einstellungen, Entscheidungen, Hilfe), klingelt nichts; die Ansicht „Entscheidungen" zeigt die neue Anfrage selbst. `false` schaltet die Glocke ab; die Oberfläche und die Benachrichtigung des Systems melden die Anfrage weiter.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub bell_on_hold: bool,
    /// Was das Schließen des Terminals von `humanitl go` mit der Session tut (GitHub #13): `detach` (Vorgabe) schließt nur dieses Terminal, die Session läuft im Hintergrund weiter, ein späteres `humanitl go` im selben Ordner, `humanitl sandbox attach` oder die Oberfläche öffnen sie wieder, und `humanitl sessions` zeigt sie ohne offenes Terminal. `stop` beendet die Session wie vor #13. Der Schlüssel gilt für eine Session, die dieses `go` gestartet hat: Ein zweites `go`, das eine laufende Session wieder geöffnet hat, stoppt sie nie, auch nicht auf `SIGTERM`. Geschlossen heißt `SIGHUP`, etwa durch ein geschlossenes Fenster oder eine abgerissene SSH-Verbindung; `SIGTERM` stoppt eine Session, die dieses `go` gestartet hat, immer. Gilt nur für `humanitl go`: `humanitl run` stoppt seine Session beim Schließen immer, die Oberfläche lässt sie immer laufen. Eine Session im Hintergrund mit wartenden Anfragen wartet, bis jemand entscheidet oder `hold.timeout_secs` abläuft; ihre Anfragen stehen weiter in der Oberfläche, in Entscheidungen eines Terminals, das sie wieder öffnet, und unter `humanitl intercept`.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub on_close: OnClose,
    /// Wie die Statuszeile einer Session im Terminal erscheint (ADR-0026 Punkt 2): `row` (Vorgabe) hält die unterste Zeile des Terminals frei und zeichnet sie an Ort und Stelle neu, `plain` schreibt ohne Farbe und ohne Bewegung des Cursors eine Zeile je Änderung, `off` zeigt keine. `humanitl sessions watch` folgt `plain` wie `--plain`, auch ohne den Schalter; `off` hält ein ausdrücklich aufgerufenes `sessions watch` nicht an.
    #[schemars(extend("x-tier" = "advanced", "x-project-scope" = "denied"))]
    pub status_line: StatusLine,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            prefix: DetachKeys::DEFAULT_SPEC.to_owned(),
            direct_keys: true,
            splash: true,
            bell_on_hold: true,
            on_close: OnClose::Detach,
            status_line: StatusLine::Row,
        }
    }
}

/// Wie die Statuszeile einer Session im Terminal erscheint
/// (`terminal.status_line`, ADR-0026 Punkt 2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusLine {
    /// Die unterste Zeile des Terminals, an Ort und Stelle neu gezeichnet.
    #[default]
    Row,
    /// Eine Zeile je Änderung, ohne Farbe und ohne Bewegung des Cursors.
    Plain,
    /// Keine Statuszeile.
    Off,
}

impl StatusLine {
    /// Der Name, wie er in `config.toml` steht.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Row => "row",
            Self::Plain => "plain",
            Self::Off => "off",
        }
    }
}

/// Was das Schließen des Terminals von `humanitl go` mit der Session tut
/// (`terminal.on_close`, GitHub #13).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnClose {
    /// Nur das Terminal schließen; die Session läuft im Hintergrund weiter.
    #[default]
    Detach,
    /// Die Session stoppen, wie vor GitHub #13.
    Stop,
}

impl OnClose {
    /// Der Name, wie er in `config.toml` steht.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Detach => "detach",
            Self::Stop => "stop",
        }
    }
}

/// Die Präfixtaste eines angehängten Terminals: ein Präfix oder keines
/// (HUM-279, GitHub #10).
///
/// Eine Lesart für `terminal.prefix` (alter Name `terminal.detach_prefix`),
/// `--prefix` und `--detach-keys`, damit die Prüfung beim Laden und die der
/// Kommandozeile dieselben Werte annehmen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetachKeys {
    /// Dieses Steuerbyte leitet die Taste ein (`0x02` für `ctrl-b`).
    Prefix(u8),
    /// Keine Präfixtaste; jedes Byte geht an den Agenten.
    Disabled,
}

impl DetachKeys {
    /// Die Vorgabe, wie in tmux (GitHub #10; bis dahin `ctrl-a` wie in
    /// `screen`).
    pub const DEFAULT_SPEC: &'static str = "ctrl-b";

    /// Was ein Befund als erlaubte Werte nennt.
    pub const ALLOWED: &'static str = "ctrl-a to ctrl-z except ctrl-h, ctrl-i, ctrl-j and ctrl-m, or \
                                       ctrl-\\, ctrl-], ctrl-^, ctrl-_ or none (ctrl-[ is excluded \
                                       because every arrow key starts with it, ctrl-h, ctrl-i, \
                                       ctrl-j and ctrl-m because Backspace, Tab and Enter send \
                                       them)";

    /// Liest eine Angabe wie `ctrl-a` oder `none`; `None`, wenn sie keine ist.
    ///
    /// Groß- und Kleinschreibung zählen nicht (`Ctrl-A` geht auch).
    /// `ctrl-[` ist `ESC` und fehlt mit Absicht: Jede Pfeiltaste und jede
    /// Funktionstaste beginnt mit diesem Byte, und ein Präfix dort hielte jede
    /// davon an, bis die nächste Taste kommt.
    #[must_use]
    pub fn parse(spec: &str) -> Option<Self> {
        let spec = spec.trim().to_ascii_lowercase();
        if spec == "none" {
            return Some(Self::Disabled);
        }
        let key = spec.strip_prefix("ctrl-")?;
        let mut chars = key.chars();
        let (Some(key), None) = (chars.next(), chars.next()) else {
            return None;
        };
        match key {
            // `ctrl-h`, `ctrl-i`, `ctrl-j` und `ctrl-m` schickt das Terminal
            // auch für Rücktaste, Tab und Enter: Jede dieser Tasten wartete
            // sonst auf eine zweite.
            'h' | 'i' | 'j' | 'm' => None,
            'a'..='z' | '\\' | ']' | '^' | '_' => {
                // Das Steuerbyte ist der Großbuchstabe ohne Bit 6: `A` (0x41)
                // wird 0x01, `]` (0x5d) wird 0x1d.
                let upper = u8::try_from(key.to_ascii_uppercase()).ok()?;
                Some(Self::Prefix(upper & 0x1f))
            }
            _ => None,
        }
    }

    /// Wie das Präfix heißt, für den Hinweis beim Wiederöffnen und die Hilfe:
    /// `Ctrl+B`. `None` ohne Präfix.
    #[must_use]
    pub fn label(self) -> Option<String> {
        match self {
            Self::Prefix(byte) => Some(format!("Ctrl+{}", char::from(byte | 0x40))),
            Self::Disabled => None,
        }
    }

    /// Der Buchstabe des Präfixes: `b` für `Ctrl+B`, `]` für `Ctrl+]`. Nach
    /// dem Präfix schickt er das Präfix selbst an den Agenten. `None` ohne
    /// Präfix.
    #[must_use]
    pub const fn letter(self) -> Option<u8> {
        match self {
            Self::Prefix(byte) => Some((byte | 0x40).to_ascii_lowercase()),
            Self::Disabled => None,
        }
    }
}

/// Updates von Humanitl selbst (HUM-382).
///
/// Die Frage nach einem neueren Release ist die eine Verbindung, die der
/// Hintergrunddienst für sich selbst aufbaut: zu `api.github.com` und `github.com`, nie
/// über den Proxy der Sandbox. Seit GitHub #204 ist sie aus, bis jemand sie
/// einschaltet: Von sich aus schickt Humanitl keine Anfrage hinaus
/// (`docs/SECURITY.md`, „Anfragen, die Humanitl von sich aus stellt"). Die
/// Vorgabe ist deshalb die von `bool`, also aus.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct UpdateConfig {
    /// Fragt höchstens einmal am Tag bei GitHub (`api.github.com`, `github.com`), ob es ein neueres Release gibt, und prüft dessen signiertes Manifest. Gesendet wird nur, was jeder Download sendet; installiert wird nie ohne Klick. Aus ist die Vorgabe: Dann fragt der Hintergrunddienst nur, wenn jemand ausdrücklich prüft (`humanitl update check`, „Jetzt prüfen"). Wer `check = true` in seine `config.toml` geschrieben hat, behält die tägliche Frage. Das Profil im Repository kann den Schlüssel nicht setzen.
    #[schemars(extend("x-tier" = "basic", "x-project-scope" = "denied"))]
    pub check: bool,
}

/// Schalter für unfertige Wege.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Experimental {
    /// Bietet dem Ziel HTTP/2 an. In M1 spricht der Proxy nach oben nur HTTP/1.1.
    #[schemars(extend("x-tier" = "expert", "x-project-scope" = "denied"))]
    pub h2_upstream: bool,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_core::{Authority, HostName};

    use super::{DetachKeys, LlmConfig};

    /// Jede Angabe wird zu dem Byte, das das Terminal für diese Taste
    /// schickt, und zu dem Namen, den der Hinweis beim Wiederöffnen nennt
    /// (HUM-279).
    #[test]
    fn a_detach_spec_names_the_byte_the_terminal_sends() {
        for (spec, byte, label, letter) in [
            ("ctrl-a", 0x01, "Ctrl+A", b'a'),
            ("CTRL-B", 0x02, "Ctrl+B", b'b'),
            ("ctrl-z", 0x1a, "Ctrl+Z", b'z'),
            ("ctrl-\\", 0x1c, "Ctrl+\\", b'\\'),
            ("ctrl-]", 0x1d, "Ctrl+]", b']'),
            ("ctrl-^", 0x1e, "Ctrl+^", b'^'),
            ("ctrl-_", 0x1f, "Ctrl+_", b'_'),
        ] {
            let keys = DetachKeys::parse(spec);
            assert_eq!(keys, Some(DetachKeys::Prefix(byte)), "{spec}");
            assert_eq!(keys.and_then(DetachKeys::label).as_deref(), Some(label));
            assert_eq!(keys.and_then(DetachKeys::letter), Some(letter), "{spec}");
        }
        assert_eq!(DetachKeys::parse("none"), Some(DetachKeys::Disabled));
        assert_eq!(DetachKeys::Disabled.label(), None);
        assert_eq!(DetachKeys::Disabled.letter(), None);
        // Die Vorgabe ist `ctrl-b` wie in tmux (GitHub #10).
        assert_eq!(
            DetachKeys::parse(DetachKeys::DEFAULT_SPEC),
            Some(DetachKeys::Prefix(0x02))
        );
        for refused in [
            "ctrl-[", "ctrl-h", "ctrl-i", "ctrl-j", "ctrl-m", "Ctrl-M", "ctrl-@", "ctrl-1",
            "ctrl-", "ctrl-aa", "^a", "",
        ] {
            assert_eq!(DetachKeys::parse(refused), None, "{refused}");
        }
    }

    fn authority_of(endpoint: &str) -> Option<String> {
        LlmConfig {
            endpoint: Some(url::Url::parse(endpoint).unwrap()),
            ..LlmConfig::default()
        }
        .endpoint_authority()
        .map(|authority| authority.to_string())
    }

    /// Das Ziel des Endpunkts steht so da, wie der Proxy die Anfrage des
    /// Agenten an ihn normalisiert: ohne Punkt am Ende, klein, mit
    /// Standardport, ein IPv6-Literal wie `HostName` es schreibt (HUM-140,
    /// Review).
    #[test]
    fn the_endpoint_authority_is_normalised_like_a_proxied_request() {
        let proxied = |host: &str, port: u16| {
            Authority::new(HostName::parse(host).unwrap(), port).to_string()
        };
        assert_eq!(
            authority_of("http://Model.LAN.:11434/v1"),
            Some(proxied("model.lan.", 11434))
        );
        assert_eq!(
            authority_of("http://model.lan.:11434/").as_deref(),
            Some("model.lan:11434")
        );
        assert_eq!(
            authority_of("https://api.example.com/v1").as_deref(),
            Some("api.example.com:443")
        );
        assert_eq!(
            authority_of("http://192.168.1.20/").as_deref(),
            Some("192.168.1.20:80")
        );
        assert_eq!(
            authority_of("https://[::ffff:192.168.1.20]/"),
            Some(proxied("[::ffff:c0a8:114]", 443))
        );
        assert_eq!(LlmConfig::default().endpoint_authority(), None);
    }
}
