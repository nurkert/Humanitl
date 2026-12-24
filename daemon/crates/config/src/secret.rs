//! Der Zugangsschlüssel des LLM-Endpunkts (HUM-140).
//!
//! In `config.toml` steht **nie der Schlüssel**, sondern ein Verweis darauf
//! ([`KeyRef`], `llm.api_key_ref`). Der Schlüssel selbst liegt an einem von zwei
//! Orten, und dieses Modul ist der einzige Weg zu beiden:
//!
//! - **Im Schlüsselbund des Systems** über den Secret Service (`gnome-keyring`,
//!   `kwallet`). Gesprochen wird mit `secret-tool` aus `libsecret-tools`, dem
//!   Werkzeug der Bibliothek selbst: keine eigene Kryptographie, kein eigener
//!   D-Bus-Client. Der Schlüssel reist dabei über `stdin` hinein und über
//!   `stdout` heraus, nie über die Kommandozeile, die jeder Prozess desselben
//!   Nutzers in `/proc/<pid>/cmdline` lesen kann.
//!   Unter macOS ist das der Anmelde-Schlüsselbund (Keychain), und das Werkzeug
//!   ist das Systemprogramm `/usr/bin/security` (HUM-349). Auch hier keine
//!   Client-Bibliothek: Die App ist nur ad-hoc signiert, ein Eintrag, dessen
//!   Zugriffsliste unserem Programm vertraut, fragte nach jedem Update neu.
//!   Einträge, die `security` anlegt, vertrauen dem von Apple signierten
//!   Werkzeug. Der Schlüssel geht über `stdin` an `security -i`, heraus über
//!   `stdout`, nie über die Kommandozeile.
//! - **In einer Datei mit `0600`** unter `$XDG_DATA_HOME/humanitl/keys`, wenn
//!   der Schlüsselbund auf dieser Maschine nicht antwortet (kein Desktop, kein
//!   Sitzungsbus, kein `secret-tool`; unter macOS etwa ein gesperrter
//!   Schlüsselbund in einer Sitzung ohne Bildschirm). Das ist der Rückfall, und
//!   er wird gemeldet (`CONFIG_019`), nicht verschwiegen.
//!
//! ## Was `security -i` nicht von selbst sagt
//!
//! Gemessen an einem Wegwerf-Schlüsselbund unter macOS 27 (HUM-349):
//!
//! - Eine Zeile über gut 4096 Bytes wird zerschnitten, und der Rest gilt als
//!   neuer Befehl. Dann steht das Ende des Schlüssels in `unknown command`
//!   auf `stderr`, oder ein gekürzter Schlüssel wird gespeichert. Deshalb
//!   erreicht eine zu lange Zeile das Programm gar nicht
//!   ([`MAX_KEYCHAIN_LINE`]), und von `stderr` kommt nur die Meldung des
//!   Schlüsselbunds in den Befund.
//! - Eine Zeile, die sich nicht verarbeiten lässt, endet auch mit `0` und
//!   ohne Ausgabe. Der Ausgang allein beweist also nichts: Nach dem Ablegen
//!   wird der Eintrag zurückgelesen und verglichen.
//! - `find-generic-password -w` gibt einen Wert mit Bytes außerhalb von ASCII
//!   als Hexadezimaltext aus, ununterscheidbar von einem Schlüssel, der
//!   wirklich so aussieht. Solche Schlüssel bleiben deshalb in der Datei.
//!
//! Der Schlüssel im Speicher ist ein [`ApiKey`]: Er wird beim Fallenlassen
//! überschrieben, und seine `Debug`-Form ist `••••`. Ein `tracing`-Feld oder ein
//! Befund, der ihn aus Versehen formatiert, zeigt also nichts.
//!
//! Was mit dem Schlüssel danach geschieht — als Datei in die Sandbox, als
//! `Authorization` an die Probe, maskiert in der Aufzeichnung —, steht in
//! `docs/SECURITY.md`, Abschnitt „Der Zugangsschlüssel des Modells".

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use humanitl_core::diagnostics::DiagnosticCode;
use humanitl_core::diagnostics::codes::{
    CONFIG_019, CONFIG_020, CONFIG_026, CONFIG_027, CONFIG_028, CONFIG_029, CONFIG_030, LLM_009,
};
use humanitl_core::shell::shell_path;
use humanitl_core::{Diagnostic, FixAction, Severity};
use zeroize::Zeroizing;

use crate::paths::{DIR_MODE, FILE_MODE, Paths};
use crate::private_dir::process_uid;
use crate::system_tool::{NoTool, SystemTool, find_tool};

/// Das Schema eines Verweises in den Schlüsselbund.
pub const SECRET_SERVICE_SCHEME: &str = "secret-service";

/// Das Schema eines Verweises in den Schlüsselbund von macOS (HUM-349).
///
/// Ein eigenes Schema und nicht `secret-service:`, weil ein Verweis sagt, wo
/// der Schlüssel liegt: Eine `config.toml`, die zwischen Linux und macOS
/// wandert, nennt einen Ort, den die andere Maschine nicht hat, und das
/// meldet [`KeyStore::lookup`] so, statt dort den falschen Speicher zu fragen.
pub const KEYCHAIN_SCHEME: &str = "keychain";

/// Das Schema eines Verweises auf die Datei des Rückfalls.
pub const FILE_SCHEME: &str = "file";

/// Der Name, unter dem Humanitl seine Einträge im Schlüsselbund ablegt
/// (Attribut `service`).
pub const SECRET_SERVICE_APP: &str = "humanitl";

/// Das Werkzeug für den Schlüsselbund von macOS. Ein fester Pfad und keine
/// Suche: Dieses Programm ist es, dem der Eintrag vertraut.
pub const KEYCHAIN_TOOL: &str = "/usr/bin/security";

/// Der Fehlercode von `security`, wenn es keinen passenden Eintrag gibt
/// (`errSecItemNotFound`, abgeschnitten auf ein Byte).
const KEYCHAIN_NOT_FOUND: i32 = 44;

/// Der Fehlercode von `security`, wenn der Schlüsselbund gesperrt ist und
/// kein Fenster nach dem Passwort fragen darf (`errSecInteractionNotAllowed`,
/// "User interaction is not allowed", abgeschnitten auf ein Byte).
const KEYCHAIN_LOCKED: i32 = 36;

/// Die längste Zeile in Bytes, die an `security -i` geht.
///
/// Gemessen schneidet das Programm kurz über 4096 Bytes; die Grenze hält
/// Abstand dazu. Sie liegt auf der Zeile und nicht auf dem Schlüssel, weil
/// Anführungszeichen und Backslashes beim Maskieren doppelt zählen.
pub const MAX_KEYCHAIN_LINE: usize = 4000;

/// Der Name des einen Schlüssels, den das Formular setzt.
pub const DEFAULT_KEY_NAME: &str = "llm";

/// Was an der Stelle des Schlüssels steht, wo er sonst sichtbar würde.
pub const MASK: &str = "••••";

/// Die größte Länge eines Schlüssels in Bytes. Echte Schlüssel sind weit
/// kürzer; die Grenze hält nur einen Client davon ab, Megabytes in den
/// Schlüsselbund zu schreiben.
pub const MAX_KEY_BYTES: usize = 4096;

/// Die kleinste Länge eines Schlüssels, in Zeichen.
///
/// Ein kürzerer Wert lässt sich weder sicher maskieren noch sicher finden:
/// `abc` stünde als Teil jedes dritten Worts in jeder Kopfzeile, und die
/// Aufzeichnung könnte ihn nur als ganzes Wort ersetzen (`?key=abc` bliebe
/// stehen). Ein Schlüssel, der sich nicht schützen lässt, wird deshalb gar
/// nicht erst gespeichert (HUM-140, Review). Jeder bekannte Anbieter liegt
/// deutlich darüber; ein lokaler Server nimmt einen selbst gewählten.
pub const MIN_KEY_CHARS: usize = 16;

/// Die längste Zeit, die das Werkzeug des Schlüsselbunds für eine Antwort
/// bekommt.
///
/// Ein gesperrter Schlüsselbund fragt den Menschen nach seinem Passwort, und
/// das darf dauern; ein Sitzungsbus, der nie antwortet, darf den Start einer
/// Sitzung aber nicht für immer anhalten.
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(20);

/// Die Frist, wo ein Mensch ausdrücklich etwas ablegt: einen Schlüssel, die
/// Anmeldung eines Agenten, das Einschalten der Verschlüsselung (GitHub
/// #334). Ein gesperrter Schlüsselbund fragt dann in einem Fenster nach
/// seinem Passwort, und wer es dort tippt, braucht mehr als
/// [`TOOL_TIMEOUT`]. Ein Stand, eine Probe oder der Doctor fragen nie so
/// ([`KeyStore::lookup_without_window`]) und bleiben bei der kurzen Frist.
pub const PERSON_TIMEOUT: Duration = Duration::from_secs(120);

/// So viele Zeichen der Fehlerausgabe des Werkzeugs stehen im Befund.
const SHOWN_STDERR_CHARS: usize = 200;

/// Wie oft [`run_tool`] nachsieht, ob das Werkzeug fertig ist.
const POLL: Duration = Duration::from_millis(20);

/// Zähler für die Namen der Nebendateien beim Schreiben.
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Ein Zugangsschlüssel im Speicher.
///
/// Er lässt sich nur über [`ApiKey::expose`] lesen, wird beim Fallenlassen
/// überschrieben und zeigt sich in `Debug` als [`MASK`]. `Display` gibt es mit
/// Absicht nicht: Wer ihn formatieren will, muss `expose` schreiben, und das
/// fällt in jedem Review auf.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(Zeroizing<String>);

impl ApiKey {
    /// Ein Schlüssel aus dem Text, den ein Mensch eingegeben hat.
    ///
    /// # Errors
    ///
    /// `CONFIG_020`, wenn der Text leer ist, kürzer als [`MIN_KEY_CHARS`],
    /// länger als [`MAX_KEY_BYTES`], oder Leerraum oder Steuerzeichen trägt. Ein solcher Text wäre in einer
    /// Kopfzeile `Authorization` kein gültiger Wert, und ein Leerzeichen am
    /// Ende stammt meist aus der Zwischenablage, nicht vom Anbieter.
    pub fn new(text: &str) -> Result<Self, Diagnostic> {
        let refuse = |why: &str| {
            Diagnostic::builder(CONFIG_020, Severity::Error)
                .why(format!("the access key was not stored: {why}"))
                .build()
        };
        if text.is_empty() {
            return Err(refuse("it is empty"));
        }
        let chars = text.chars().count();
        if chars < MIN_KEY_CHARS {
            return Err(Diagnostic::builder(CONFIG_020, Severity::Error)
                .why(format!(
                    "the access key was not stored: it has {chars} characters, and a key needs at \
                     least {MIN_KEY_CHARS}; a shorter value cannot be kept out of the recording \
                     reliably"
                ))
                .fix(FixAction::CopyCommand("openssl rand -hex 24".to_owned()))
                .build());
        }
        if text.len() > MAX_KEY_BYTES {
            return Err(refuse(&format!(
                "it is {} bytes long, and a key has at most {MAX_KEY_BYTES}",
                text.len()
            )));
        }
        if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(refuse(
                "it contains white space or a control character between its characters; blanks \
                 and quotes around a pasted key are removed, but a key is one word, so check \
                 that only the key was copied",
            ));
        }
        Ok(Self(Zeroizing::new(text.to_owned())))
    }

    /// Ein Schlüssel aus dem Text, den ein Mensch eingefügt hat (HUM-283).
    ///
    /// Erst fallen Leerraum außen und je ein Anführungszeichen am Anfang und
    /// am Ende weg ([`crate::pasted::strip_paste_debris`]): `"sk-…"` aus einer
    /// Konfigurationsdatei ist derselbe Schlüssel wie `sk-…`, und mit den
    /// Anführungszeichen antwortete der Server `401`. Was danach bleibt, prüft
    /// [`ApiKey::new`]; Leerraum im Inneren lehnt es ab, ohne den Schlüssel zu
    /// wiederholen.
    ///
    /// Diesen Weg nehmen die Stellen, an denen ein Mensch einen Schlüssel
    /// übergibt (`LlmKey` beim Setzen, der Schlüssel einer Probe), und auch
    /// das Lesen aus dem Speicher: Ein Schlüssel, den eine ältere Fassung
    /// samt Anführungszeichen abgelegt hat, wirkt so ohne neues Setzen.
    ///
    /// # Errors
    ///
    /// Wie [`ApiKey::new`].
    pub fn from_pasted(text: &str) -> Result<Self, Diagnostic> {
        Self::new(crate::pasted::strip_paste_debris(text))
    }

    /// Zugangsdaten `NUTZER:PASSWORT` eines Entscheidungs-Proxys
    /// (`egress.proxy_auth_ref`, HUM-511), aus dem Text, den ein Mensch
    /// eingegeben oder eingefügt hat.
    ///
    /// Wie bei [`ApiKey::from_pasted`] fallen Leerraum außen und
    /// Anführungszeichen weg. Anders als ein Schlüssel hat ein Passwort keine
    /// Mindestlänge: Es geht nur als `Proxy-Authorization` an diesen Proxy,
    /// nie in eine Anfrage an ein Ziel, und muss deshalb nicht aus der
    /// Aufzeichnung gehalten werden.
    ///
    /// # Errors
    ///
    /// `CONFIG_020`, wenn der Text leer ist, keinen Doppelpunkt nach einem
    /// Namen trägt, länger als [`MAX_KEY_BYTES`] ist, der Name Leerraum
    /// trägt oder irgendwo ein Steuerzeichen steht. Ein Passwort mit
    /// Leerzeichen ist erlaubt.
    pub fn credentials(text: &str) -> Result<Self, Diagnostic> {
        let text = crate::pasted::strip_paste_debris(text);
        let refuse = |why: &str| {
            Diagnostic::builder(CONFIG_020, Severity::Error)
                .why(format!("the proxy credentials were not stored: {why}"))
                .build()
        };
        // Geteilt am ersten Doppelpunkt (RFC 7617): Der Name trägt keinen,
        // das Passwort darf einen und Leerzeichen tragen. Leerraum außen fällt
        // schon beim Einfügen weg.
        let Some((user, _password)) = text.split_once(':').filter(|(user, _)| !user.is_empty())
        else {
            return Err(refuse("they need the form USER:PASSWORD"));
        };
        if text.len() > MAX_KEY_BYTES {
            return Err(refuse(&format!(
                "they are {} bytes long, and at most {MAX_KEY_BYTES} are allowed",
                text.len()
            )));
        }
        if user.chars().any(char::is_whitespace) {
            return Err(refuse("the user name contains white space"));
        }
        if text.chars().any(char::is_control) {
            return Err(refuse("they contain a control character"));
        }
        Ok(Self(Zeroizing::new(text.to_owned())))
    }

    /// Der Schlüssel als Text, für die eine Stelle, die ihn braucht.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ApiKey({MASK})")
    }
}

/// Wie der Text aus dem Speicher zu einem [`ApiKey`] wird: als Schlüssel
/// oder als Zugangsdaten eines Proxys.
type ParseKey = fn(&str) -> Result<ApiKey, Diagnostic>;

/// Wo ein Zugangsschlüssel liegt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreKind {
    /// Im Schlüsselbund des Systems über den Secret Service.
    SecretService,
    /// Im Schlüsselbund von macOS über `/usr/bin/security`.
    Keychain,
    /// In der Datei des Rückfalls.
    File,
}

impl StoreKind {
    /// Der Name, wie er in Verweisen und Antworten steht.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SecretService => SECRET_SERVICE_SCHEME,
            Self::Keychain => KEYCHAIN_SCHEME,
            Self::File => FILE_SCHEME,
        }
    }

    /// Wie Befunde diesen Schlüsselbund nennen.
    const fn keyring_label(self) -> &'static str {
        match self {
            Self::Keychain => "the macOS Keychain",
            Self::SecretService | Self::File => "the system keyring",
        }
    }
}

/// Ein Verweis auf einen Zugangsschlüssel, wie er in `llm.api_key_ref` steht.
///
/// Drei Formen: `secret-service:humanitl/<name>`,
/// `keychain:humanitl/<name>` und `file:<name>`. Der Name
/// besteht aus 1 bis 32 Zeichen `a-z`, `0-9`, `-` und `_`; damit kann ein
/// Verweis weder aus dem Verzeichnis der Schlüssel herausführen noch einen
/// fremden Eintrag im Schlüsselbund benennen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRef {
    store: StoreKind,
    name: String,
}

impl KeyRef {
    /// Der Verweis auf den Eintrag `name` im Schlüsselbund.
    ///
    /// `None`, wenn `name` kein gültiger Name ist.
    #[must_use]
    pub fn secret_service(name: &str) -> Option<Self> {
        is_key_name(name).then(|| Self {
            store: StoreKind::SecretService,
            name: name.to_owned(),
        })
    }

    /// Der Verweis auf den Eintrag `name` im Schlüsselbund von macOS.
    ///
    /// `None`, wenn `name` kein gültiger Name ist.
    #[must_use]
    pub fn keychain(name: &str) -> Option<Self> {
        is_key_name(name).then(|| Self {
            store: StoreKind::Keychain,
            name: name.to_owned(),
        })
    }

    /// Der Verweis auf die Datei `name` im Verzeichnis der Schlüssel.
    ///
    /// `None`, wenn `name` kein gültiger Name ist.
    #[must_use]
    pub fn file(name: &str) -> Option<Self> {
        is_key_name(name).then(|| Self {
            store: StoreKind::File,
            name: name.to_owned(),
        })
    }

    /// Liest einen Verweis; `None`, wenn der Text keiner ist.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if let Some(rest) = text.strip_prefix("secret-service:") {
            let name = rest.strip_prefix("humanitl/")?;
            return Self::secret_service(name);
        }
        if let Some(rest) = text.strip_prefix("keychain:") {
            let name = rest.strip_prefix("humanitl/")?;
            return Self::keychain(name);
        }
        Self::file(text.strip_prefix("file:")?)
    }

    /// Wo der Schlüssel liegt.
    #[must_use]
    pub const fn store(&self) -> StoreKind {
        self.store
    }

    /// Der Name des Schlüssels.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for KeyRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.store {
            StoreKind::SecretService => {
                write!(
                    f,
                    "{SECRET_SERVICE_SCHEME}:{SECRET_SERVICE_APP}/{}",
                    self.name
                )
            }
            StoreKind::Keychain => {
                write!(f, "{KEYCHAIN_SCHEME}:{SECRET_SERVICE_APP}/{}", self.name)
            }
            StoreKind::File => write!(f, "{FILE_SCHEME}:{}", self.name),
        }
    }
}

/// Ob `name` ein Name ist, den ein Verweis tragen darf.
pub(crate) fn is_key_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Was [`KeyStore::store`] getan hat.
#[derive(Debug)]
pub struct Stored {
    /// Der Verweis, der jetzt in `llm.api_key_ref` gehört.
    pub key_ref: KeyRef,
    /// Was dazu zu sagen ist (`CONFIG_019`): warum der Schlüssel in der Datei
    /// liegt und nicht im Schlüsselbund, oder dass nach dem Ablegen im
    /// Schlüsselbund eine alte Datei des Rückfalls stehen blieb. `None`, wenn
    /// alles aufgeräumt ist.
    pub note: Option<Diagnostic>,
}

/// Woher ein [`KeyStore`] sein `secret-tool` nimmt.
#[derive(Debug, Clone)]
enum SecretTool {
    /// Bei jedem Gebrauch in diesem Suchpfad gesucht, nach der Regel von
    /// [`crate::system_tool`].
    Search(String),
    /// Fest gesetzt: von einem Test, oder keines (macOS, kein Suchpfad).
    Fixed(Option<SystemTool>),
}

/// Dass es kein `secret-tool` des Systems gibt, und welches die Suche
/// überging.
fn no_secret_tool(missing: Option<&NoTool>) -> String {
    match missing {
        Some(none) if none.passed_over.is_some() => none.to_string(),
        _ => "secret-tool is not installed".to_owned(),
    }
}

/// Der Zugang zu beiden Orten eines Schlüssels.
///
/// Billig zu klonen. `system` ist der Schlüsselbund, in dem diese Maschine
/// ablegt; die Entscheidung fällt zur Laufzeit, damit die Tests beider
/// Systeme auf beiden Systemen laufen. `secret_tool` und `keychain_tool` sind
/// die Programme, mit denen gesprochen wird; Tests setzen dort Attrappen ein
/// ([`KeyStore::with_secret_tool`], [`KeyStore::with_keychain_tool`]) und
/// fassen den Schlüsselbund des Menschen nie an.
#[derive(Debug, Clone)]
pub struct KeyStore {
    key_dir: PathBuf,
    system: StoreKind,
    /// Woher `secret-tool` kommt: gesucht wird bei jedem Gebrauch
    /// ([`KeyStore::secret_tool`]), nicht einmal beim Bau des Speichers.
    secret_tool: SecretTool,
    keychain_tool: Option<SystemTool>,
    /// Was die Werkzeuge an Umgebung bekommen dürfen ([`TOOL_ENV`]).
    env: Vec<(&'static str, String)>,
    /// Der Mensch sitzt an einem KDE-Desktop; dort heißt der Schlüsselbund
    /// `KWallet`.
    on_kde: bool,
    /// Der Suchpfad für die Programme des Desktops, mit denen ein Mensch
    /// einen gesperrten Schlüsselbund entsperrt ([`KeyStore::unlock_step`]).
    /// Genannt wird nur ein Programm, das dort liegt (GitHub #334).
    desktop_search: Option<String>,
    timeout: Duration,
    /// Die Frist, wenn ein Mensch wartet ([`KeyStore::patient`]).
    patience: Duration,
    /// Ein Mensch wartet: Es gilt `patience` statt `timeout`.
    waited_for: bool,
    /// Kein Lesen öffnet ein Fenster ([`KeyStore::without_window`]).
    quiet: bool,
    uid: u32,
}

impl KeyStore {
    /// Der Speicher für diese Pfade: Dateien unter [`Paths::key_dir`], und
    /// der Schlüsselbund dieses Systems.
    #[must_use]
    pub fn for_paths(paths: &Paths) -> Self {
        let system = if cfg!(target_os = "macos") {
            StoreKind::Keychain
        } else {
            StoreKind::SecretService
        };
        Self::for_system(paths, system)
    }

    /// Der Speicher für `system`: unter Linux `secret-tool`, wie es der
    /// Suchpfad aus [`Paths::env`] findet, unter macOS allein
    /// [`KEYCHAIN_TOOL`]. Ein `secret-tool`, das dort zufällig im Suchpfad
    /// liegt, wird nie gefragt: Ein Verweis von Linux meldet den fremden Ort.
    ///
    /// Auch der feste Pfad gilt nur, wenn der Suchpfad `/usr/bin` nennt. So
    /// bleibt die Regel beider Systeme gleich, dass Pfade ohne Suchpfad keinen
    /// Schlüsselbund haben, und ein Test mit Wegwerf-Pfaden erreicht den
    /// Schlüsselbund des Menschen nicht.
    fn for_system(paths: &Paths, system: StoreKind) -> Self {
        let search = paths.env().non_empty("PATH");
        let secret_tool = search
            .filter(|_search| system == StoreKind::SecretService)
            .map_or(SecretTool::Fixed(None), |search| {
                SecretTool::Search(search.to_owned())
            });
        let keychain_tool = search
            .filter(|search| {
                system == StoreKind::Keychain
                    && search
                        .split(':')
                        .any(|dir| matches!(dir, "/usr/bin" | "/usr/bin/"))
            })
            .and_then(|_search| SystemTool::at(Path::new(KEYCHAIN_TOOL)));
        Self {
            key_dir: paths.key_dir(),
            system,
            secret_tool,
            keychain_tool,
            env: TOOL_ENV
                .iter()
                .filter_map(|key| Some((*key, paths.env().non_empty(key)?.to_owned())))
                .collect(),
            on_kde: is_kde(paths.env()),
            desktop_search: search.map(str::to_owned),
            timeout: TOOL_TIMEOUT,
            patience: PERSON_TIMEOUT,
            waited_for: false,
            quiet: false,
            uid: process_uid(),
        }
    }

    /// Derselbe Speicher mit diesem Programm für den Secret Service, oder
    /// ohne Schlüsselbund (`None`), auf jedem System. Programme des Desktops
    /// sucht er danach keine mehr ([`KeyStore::with_desktop_search`]): Neben
    /// einer Attrappe nennte ein Befund sonst, was zufällig auf diesem Rechner
    /// liegt.
    #[must_use]
    pub fn with_secret_tool(mut self, program: Option<SystemTool>) -> Self {
        self.system = StoreKind::SecretService;
        self.secret_tool = SecretTool::Fixed(program);
        self.keychain_tool = None;
        self.desktop_search = None;
        self
    }

    /// Derselbe Speicher, der die Programme des Desktops in `search` sucht.
    #[must_use]
    pub fn with_desktop_search(mut self, search: Option<String>) -> Self {
        self.desktop_search = search;
        self
    }

    /// Derselbe Speicher mit diesem Programm an der Stelle von
    /// [`KEYCHAIN_TOOL`], auf jedem System.
    #[must_use]
    pub fn with_keychain_tool(mut self, program: Option<SystemTool>) -> Self {
        self.system = StoreKind::Keychain;
        self.secret_tool = SecretTool::Fixed(None);
        self.keychain_tool = program;
        self
    }

    /// Derselbe Speicher mit einer anderen Frist für das Werkzeug, auch dort,
    /// wo ein Mensch wartet.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self.patience = timeout;
        self
    }

    /// Derselbe Speicher für einen Aufruf, auf den ein Mensch wartet: Das
    /// Werkzeug bekommt [`PERSON_TIMEOUT`], damit er ein Fenster des
    /// Schlüsselbunds beantworten kann. Ablegen ([`KeyStore::store_named`],
    /// [`KeyStore::store_in_keyring`]) und Entfernen ([`KeyStore::clear`])
    /// tun das von selbst. `secret-tool search` öffnet nie ein Fenster und
    /// behält die kurze Frist.
    #[must_use]
    pub fn patient(&self) -> Self {
        let mut store = self.clone();
        store.waited_for = true;
        store
    }

    /// Wie lange das Werkzeug für eine Antwort bekommt.
    const fn limit(&self) -> Duration {
        if self.waited_for {
            self.patience
        } else {
            self.timeout
        }
    }

    /// Derselbe Speicher, dessen [`KeyStore::lookup`] und
    /// [`KeyStore::lookup_credentials`] nie ein Fenster des Schlüsselbunds
    /// öffnen: Für einen Stand, eine Probe oder den Doctor, wo niemand auf ein
    /// Passwortfenster wartet (GitHub #334). Zuerst fragt `secret-tool search`
    /// ohne `--unlock`, das nie entsperrt; liegt der Eintrag hinter einem
    /// gesperrten Schlüsselbund, endet es dort mit `CONFIG_026`, und ohne
    /// Antwort in der Frist mit `CONFIG_030`. Sonst entsperrt `lookup` nichts
    /// und fragt deshalb auch nicht.
    #[must_use]
    pub fn without_window(&self) -> Self {
        let mut store = self.clone();
        store.quiet = true;
        store.waited_for = false;
        store
    }

    /// Das Verzeichnis der Dateien des Rückfalls.
    #[must_use]
    pub fn key_dir(&self) -> &Path {
        &self.key_dir
    }

    /// Die Datei des Rückfalls zu einem Namen.
    #[must_use]
    pub fn file_path(&self, name: &str) -> PathBuf {
        self.key_dir.join(format!("{name}.key"))
    }

    /// Holt den Schlüssel, auf den `key_ref` zeigt.
    ///
    /// # Errors
    ///
    /// `LLM_009`, wenn der Speicher keinen Schlüssel dazu herausgibt, mit dem
    /// Grund und dem Befehl, der ihn neu hinterlegt.
    pub fn lookup(&self, key_ref: &KeyRef) -> Result<ApiKey, Diagnostic> {
        self.lookup_as(key_ref, ApiKey::from_pasted)
    }

    /// Holt Zugangsdaten `NUTZER:PASSWORT`, auf die `key_ref` zeigt
    /// (`egress.proxy_auth_ref`, HUM-511).
    ///
    /// Derselbe Weg wie [`KeyStore::lookup`], nur mit der Prüfung von
    /// [`ApiKey::credentials`] statt der eines Schlüssels: Ein Passwort darf
    /// kürzer sein als ein Schlüssel, weil es nie in eine Anfrage an ein Ziel
    /// geht und deshalb nicht aus der Aufzeichnung gehalten werden muss.
    ///
    /// # Errors
    ///
    /// Wie [`KeyStore::lookup`]; der Schritt `humanitl llm key set` passt zu
    /// Zugangsdaten nicht, darum ersetzt der Aufrufer ihn.
    pub fn lookup_credentials(&self, key_ref: &KeyRef) -> Result<ApiKey, Diagnostic> {
        self.lookup_as(key_ref, ApiKey::credentials)
    }

    /// [`KeyStore::lookup`] eines Speichers [`KeyStore::without_window`].
    ///
    /// # Errors
    ///
    /// Wie [`KeyStore::lookup`].
    pub fn lookup_without_window(&self, key_ref: &KeyRef) -> Result<ApiKey, Diagnostic> {
        self.without_window().lookup(key_ref)
    }

    /// [`KeyStore::lookup_credentials`] eines Speichers
    /// [`KeyStore::without_window`].
    ///
    /// # Errors
    ///
    /// Wie [`KeyStore::lookup_credentials`].
    pub fn lookup_credentials_without_window(
        &self,
        key_ref: &KeyRef,
    ) -> Result<ApiKey, Diagnostic> {
        self.without_window().lookup_credentials(key_ref)
    }

    /// `CONFIG_026`, wenn der Eintrag von `key_ref` hinter einem gesperrten
    /// Schlüsselbund liegt. Ließ sich das nicht klären, endet das Lesen hier
    /// mit dem Grund: Ein `lookup` danach könnte ein Fenster öffnen.
    fn quietly(&self, key_ref: &KeyRef) -> Result<(), Diagnostic> {
        if key_ref.store() != StoreKind::SecretService || self.is_foreign(key_ref) {
            return Ok(());
        }
        let Ok(tool) = self.secret_tool() else {
            return Ok(());
        };
        match self.entry_state(&tool, key_ref.name()) {
            Entry::Locked => Err(self.locked_lookup(key_ref)),
            Entry::Unknown(refused) => Err(refused_lookup(key_ref, refused)),
            Entry::Readable | Entry::Absent => Ok(()),
        }
    }

    /// Der Befund zu einem Eintrag, der hinter einem gesperrten
    /// Schlüsselbund liegt: `CONFIG_026`, mit dem Schritt, der ihn hier
    /// entsperrt, und nie mit dem Rat, den Schlüssel neu abzulegen.
    fn locked_lookup(&self, key_ref: &KeyRef) -> Diagnostic {
        let (step, fix) = self.unlock_step();
        Diagnostic::builder(CONFIG_026, Severity::Error)
            .why(format!(
                "the entry {key_ref} is still stored, and {} is locked and was not unlocked; \
                 {step}",
                self.system.keyring_label()
            ))
            .maybe_fix(fix)
            .build()
    }

    fn lookup_as(&self, key_ref: &KeyRef, parse: ParseKey) -> Result<ApiKey, Diagnostic> {
        if self.quiet {
            self.quietly(key_ref)?;
        }
        match key_ref.store() {
            StoreKind::SecretService => self.lookup_secret_service(key_ref, parse),
            StoreKind::Keychain => self.lookup_keychain(key_ref, parse),
            StoreKind::File => self.lookup_file(key_ref, parse),
        }
    }

    /// Legt `key` ab: zuerst im Schlüsselbund, sonst in der Datei.
    ///
    /// Der Eintrag am jeweils anderen Ort wird danach entfernt, damit kein
    /// alter Schlüssel liegen bleibt, den niemand mehr meint.
    ///
    /// # Errors
    ///
    /// `CONFIG_020`, wenn weder der Schlüsselbund noch die Datei ihn nehmen.
    pub fn store(&self, key: &ApiKey) -> Result<Stored, Diagnostic> {
        self.store_named(DEFAULT_KEY_NAME, key)
    }

    /// Wie [`KeyStore::store`], unter dem Namen `name`: der Eintrag
    /// `humanitl/<name>` im Schlüsselbund oder die Datei `<name>.key`. Jeder
    /// gespeicherte Modellserver hat so seinen eigenen Eintrag (HUM-289).
    ///
    /// # Errors
    ///
    /// `CONFIG_020`, wenn `name` kein gültiger Name ist oder weder der
    /// Schlüsselbund noch die Datei den Schlüssel nehmen.
    pub fn store_named(&self, name: &str, key: &ApiKey) -> Result<Stored, Diagnostic> {
        // Wer einen Schlüssel ablegt, wartet davor und kann ein Fenster des
        // Schlüsselbunds beantworten (GitHub #334).
        self.patient().store_named_now(name, key)
    }

    fn store_named_now(&self, name: &str, key: &ApiKey) -> Result<Stored, Diagnostic> {
        if !is_key_name(name) {
            return Err(Diagnostic::builder(CONFIG_020, Severity::Error)
                .why(format!(
                    "the access key was not stored: {name:?} is not a key name (1 to 32 \
                     characters a-z, 0-9, - and _)"
                ))
                .build());
        }
        let keyring = self.system.keyring_label();
        let stored = match self.system {
            StoreKind::Keychain => self.store_keychain(name, key).map_err(|why| Refused {
                why,
                fix: self.unlock_keychain(name, key),
                trouble: None,
            }),
            StoreKind::SecretService | StoreKind::File => self.store_secret_service(name, key),
        };
        let Refused {
            why: reason,
            fix,
            trouble,
        } = match stored {
            Ok(()) => {
                // Ein Rest aus einer Zeit ohne Schlüsselbund liegt sonst als
                // Klartext neben dem Eintrag, der jetzt gilt; bleibt er
                // stehen, sagt der Befund es, statt es zu verschweigen.
                let note = self.remove_file(name).err().map(|why| {
                    Diagnostic::builder(CONFIG_019, Severity::Warning)
                        .why(format!(
                            "the access key is in {keyring} now, and the old fallback file could \
                             not be removed ({why}); it still holds an earlier key in plain text"
                        ))
                        .fix(FixAction::CopyCommand(format!(
                            "rm {}",
                            shell_path(&self.file_path(name))
                        )))
                        .build()
                });
                return Ok(Stored {
                    key_ref: named_ref(self.system, name),
                    note,
                });
            }
            Err(reason) => reason,
        };
        self.write_file(name, key).map_err(|why| {
            Diagnostic::builder(CONFIG_020, Severity::Error)
                .why(format!(
                    "the access key was not stored: {keyring} did not take it ({reason}), and \
                     the fallback file could not be written ({why})"
                ))
                .build()
        })?;
        // Gesperrt oder ohne Schlüsselbund „Login“: ein eigener Code, damit
        // die Oberfläche den Grund in jeder Sprache nennt und sagt, dass der
        // Schlüssel jetzt in der Datei liegt (GitHub #334).
        let code = trouble.map_or(CONFIG_019, Trouble::stored_code);
        let mut why = format!(
            "{keyring} did not take the access key ({reason}); it is stored in {} with mode 0600 \
             instead, readable by this account only",
            self.file_path(name).display()
        );
        if let Some(stays) = self.earlier_entry(name) {
            why = format!("{why}; {stays}");
        }
        let builder = Diagnostic::builder(code, Severity::Warning).why(why);
        Ok(Stored {
            key_ref: named_ref(StoreKind::File, name),
            note: Some(builder.maybe_fix(fix).build()),
        })
    }

    /// Entfernt den Schlüssel, auf den `key_ref` zeigt. Fehlt er, ist das
    /// kein Fehler.
    ///
    /// Ein Verweis auf den Schlüsselbund des anderen Systems zählt als schon
    /// weg: Hier gibt es den Eintrag nicht, und nur so lässt sich der Verweis
    /// mit `humanitl llm key remove` aus der Konfiguration nehmen.
    ///
    /// # Errors
    ///
    /// `CONFIG_020`, wenn der Eintrag noch da ist und sich nicht löschen ließ;
    /// `CONFIG_030`, wenn der Schlüsselbund nicht in der Frist antwortete und
    /// deshalb niemand weiß, ob er noch da ist.
    pub fn clear(&self, key_ref: &KeyRef) -> Result<(), Diagnostic> {
        if self.is_foreign(key_ref) {
            return Ok(());
        }
        // Auch wer entfernt, wartet davor und kann ein Fenster des
        // Schlüsselbunds beantworten (GitHub #334).
        let waited = self.patient();
        let result = match key_ref.store() {
            StoreKind::SecretService => waited.clear_secret_service(key_ref.name()),
            StoreKind::Keychain => waited.clear_keychain(key_ref.name()).map_err(Refused::from),
            StoreKind::File => self.remove_file(key_ref.name()).map_err(Refused::from),
        };
        result.map_err(|refused| {
            Diagnostic::builder(refused.clear_code(), Severity::Error)
                .why(format!(
                    "the access key {key_ref} was not removed: {}",
                    refused.why
                ))
                .build()
        })
    }

    /// Der Befehl, mit dem ein Mensch den Schlüssel selbst entfernt, wenn
    /// [`KeyStore::clear`] ihn nicht wegbekam. Für einen Verweis auf das andere
    /// System gibt es keinen: Dort scheitert `clear` nie.
    #[must_use]
    pub fn manual_clear(&self, key_ref: &KeyRef) -> Option<FixAction> {
        if self.is_foreign(key_ref) {
            return None;
        }
        let name = key_ref.name();
        Some(FixAction::CopyCommand(match key_ref.store() {
            StoreKind::SecretService => {
                format!("secret-tool clear service {SECRET_SERVICE_APP} account {name}")
            }
            StoreKind::Keychain => {
                format!("security delete-generic-password -s {SECRET_SERVICE_APP} -a {name}")
            }
            StoreKind::File => format!("rm {}", shell_path(&self.file_path(name))),
        }))
    }

    /// Der Verweis auf den Eintrag `name` im Schlüsselbund dieses Systems,
    /// ohne den Rückfall in eine Datei (HUM-523); `None`, wenn `name` kein
    /// gültiger Name ist oder sich der Schlüsselbund hier nicht fragen lässt
    /// (kein `secret-tool`, kein nutzbares `/usr/bin/security`).
    ///
    /// Ob der Schlüsselbund wirklich antwortet, zeigt erst ein Aufruf von
    /// [`KeyStore::lookup_in_keyring`] oder [`KeyStore::store_in_keyring`].
    #[must_use]
    pub fn keyring_ref(&self, name: &str) -> Option<KeyRef> {
        let reachable = match self.system {
            StoreKind::Keychain => self.keychain_tool.is_some(),
            StoreKind::SecretService | StoreKind::File => self.secret_tool().is_ok(),
        };
        (reachable && is_key_name(name)).then(|| named_ref(self.system, name))
    }

    /// Liest den Eintrag `name` allein aus dem Schlüsselbund, nie aus der
    /// Datei des Rückfalls (HUM-523).
    ///
    /// `Ok(None)` nur, wenn der Schlüsselbund geantwortet hat, dass es den
    /// Eintrag nicht gibt: `secret-tool lookup` endet dann ohne Ausgabe und
    /// ohne Fehlertext, `security` mit `errSecItemNotFound`. Ein Sitzungsbus,
    /// der nicht antwortet, oder ein gesperrter Schlüsselbund ist ein Fehler,
    /// kein fehlender Eintrag; ein Aufrufer, der dann einen neuen Schlüssel
    /// anlegte, überschriebe den alten.
    ///
    /// # Errors
    ///
    /// `CONFIG_020` mit dem Grund ohne den Wert, wenn sich der Schlüsselbund
    /// nicht fragen lässt, nicht antwortet oder einen Eintrag liefert, der
    /// kein Schlüssel ist.
    pub fn lookup_in_keyring(&self, name: &str) -> Result<Option<ApiKey>, Diagnostic> {
        self.keyring_lookup(name).map_err(keyring_failed)
    }

    fn keyring_lookup(&self, name: &str) -> Result<Option<ApiKey>, Refused> {
        let key_ref = self
            .keyring_ref(name)
            .ok_or_else(|| self.no_keyring(self.secret_tool().err().flatten().as_ref()))?;
        let output = match key_ref.store() {
            StoreKind::Keychain => {
                let output = self.find_in_keychain(name)?;
                if output.status.code() == Some(KEYCHAIN_NOT_FOUND) {
                    return Ok(None);
                }
                if output.status.code() == Some(KEYCHAIN_LOCKED) {
                    return Err(self.trouble_refused(Trouble::Locked));
                }
                if !output.status.success() {
                    return Err(describe(&output, &SECURITY_TOOL).into());
                }
                output
            }
            StoreKind::SecretService | StoreKind::File => {
                let tool = self
                    .secret_tool()
                    .map_err(|missing| self.no_keyring(missing.as_ref()))?;
                match self.ask_entry(&tool, name)? {
                    Some(output) => output,
                    None => return Ok(None),
                }
            }
        };
        let text = std::str::from_utf8(&output.stdout)
            .map_err(|_not_text| "the keyring entry is not text".to_owned())?;
        ApiKey::from_pasted(text)
            .map(Some)
            .map_err(|_refused| "the keyring entry is not a usable key".to_owned().into())
    }

    /// Legt `key` unter `name` allein im Schlüsselbund ab, nie in der Datei
    /// des Rückfalls (HUM-523), und liest ihn zur Probe zurück.
    ///
    /// # Errors
    ///
    /// `CONFIG_020` mit dem Grund ohne den Schlüssel, wenn sich der
    /// Schlüsselbund nicht fragen lässt, den Schlüssel nicht nimmt oder ihn
    /// nicht unverändert zurückgibt. Eine Datei entsteht in keinem Fall.
    pub fn store_in_keyring(&self, name: &str, key: &ApiKey) -> Result<KeyRef, Diagnostic> {
        self.patient()
            .keyring_store(name, key)
            .map_err(keyring_failed)
    }

    /// Nimmt nach dem Entfernen eines Schlüssels aus der Datei den alten
    /// Eintrag desselben Namens aus dem Schlüsselbund, den ein Rückfall bei
    /// gesperrtem Schlüsselbund dort stehen ließ (GitHub #334). Ohne
    /// Fenster: Ist der Schlüsselbund gesperrt, bleibt der Eintrag, und der
    /// Befund (`CONFIG_026`, Warnung) sagt es mit dem Befehl, der ihn
    /// entfernt. `None`, wenn dort nichts liegt, er entfernt ist oder kein
    /// Schlüsselbund da ist. Antwortet einer nicht in der Frist, weiß niemand,
    /// was liegt; das sagt `CONFIG_030`.
    #[must_use]
    pub fn clear_leftover(&self, key_ref: &KeyRef) -> Option<Diagnostic> {
        if key_ref.store() != StoreKind::File || self.system != StoreKind::SecretService {
            return None;
        }
        let name = key_ref.name();
        let tool = self.secret_tool().ok()?;
        let manual = format!("secret-tool clear service {SECRET_SERVICE_APP} account {name}");
        let found = self.entry_state(&tool, name);
        if matches!(found, Entry::Locked) {
            let (step, _fix) = self.unlock_step();
            // Der Schritt endet mit "then try again"; hier folgt das
            // Entfernen.
            let step = step.trim_end_matches(", then try again");
            return Some(
                Diagnostic::builder(CONFIG_026, Severity::Warning)
                    .why(format!(
                        "an earlier entry {SECRET_SERVICE_APP}/{name} stays in the system keyring, \
                         which is locked and was not unlocked, and it is not used; {step}, then \
                         remove it with `{manual}`"
                    ))
                    .fix(FixAction::CopyCommand(manual))
                    .build(),
            );
        }
        if let Entry::Unknown(refused) = &found
            && refused.trouble == Some(Trouble::Asked)
        {
            return Some(
                Diagnostic::builder(CONFIG_030, Severity::Warning)
                    .why(format!(
                        "whether an earlier entry {SECRET_SERVICE_APP}/{name} stays in the system \
                         keyring is not known, and it is not used: {}; `{manual}` removes it",
                        refused.why
                    ))
                    .fix(FixAction::CopyCommand(manual))
                    .build(),
            );
        }
        if !matches!(found, Entry::Readable) {
            return None;
        }
        self.clear_secret_service(name).err().map(|refused| {
            Diagnostic::builder(refused.clear_code(), Severity::Warning)
                .why(format!(
                    "an earlier entry {SECRET_SERVICE_APP}/{name} in the system keyring, which is \
                     not used, was not removed: {}",
                    refused.why
                ))
                .fix(FixAction::CopyCommand(manual))
                .build()
        })
    }

    /// Der Satz zu einem früheren Eintrag `name`, der im Schlüsselbund bleibt,
    /// wenn der Schlüssel jetzt in der Datei liegt; `None`, wenn dort nichts
    /// liegt oder die Suche keine Antwort bekam.
    fn earlier_entry(&self, name: &str) -> Option<String> {
        if self.system == StoreKind::Keychain {
            return None;
        }
        let tool = self.secret_tool().ok()?;
        let (place, when) = match self.entry_state(&tool, name) {
            Entry::Locked => ("the locked keyring", " once the keyring is unlocked"),
            Entry::Readable => ("the system keyring", ""),
            Entry::Absent | Entry::Unknown(_) => return None,
        };
        Some(format!(
            "the earlier entry {SECRET_SERVICE_APP}/{name} stays in {place} and is no longer \
             used, remove it{when} with `secret-tool clear service {SECRET_SERVICE_APP} account \
             {name}`"
        ))
    }

    fn keyring_store(&self, name: &str, key: &ApiKey) -> Result<KeyRef, Refused> {
        let key_ref = self
            .keyring_ref(name)
            .ok_or_else(|| self.no_keyring(self.secret_tool().err().flatten().as_ref()))?;
        match key_ref.store() {
            StoreKind::Keychain => self.store_keychain(name, key)?,
            StoreKind::SecretService | StoreKind::File => self
                .store_secret_service(name, key)
                .map_err(|refused| Refused {
                    why: format!("nothing was stored in the system keyring: {}", refused.why),
                    ..refused
                })?,
        }
        match self.keyring_lookup(name)? {
            Some(back) if back == *key => Ok(key_ref),
            _ => Err(format!(
                "{} reported success, and the entry does not read back as the key",
                self.system.keyring_label()
            )
            .into()),
        }
    }

    /// Warum sich der Schlüsselbund hier nicht fragen lässt, und was hilft.
    fn no_keyring(&self, missing: Option<&NoTool>) -> Refused {
        let why = match self.system {
            StoreKind::Keychain => {
                format!(
                    "{KEYCHAIN_TOOL} cannot be used here, so the macOS Keychain cannot be asked"
                )
            }
            StoreKind::SecretService | StoreKind::File => {
                format!(
                    "{}, so the system keyring cannot be asked",
                    no_secret_tool(missing)
                )
            }
        };
        Refused {
            why,
            fix: self.missing_tool_fix(missing),
            trouble: None,
        }
    }

    /// Das `secret-tool` des Systems, gesucht in diesem Moment: Ein Paket,
    /// das nach dem Start des Hintergrunddienstes kam, zählt sofort, und ein
    /// Ordner, den inzwischen auch andere ändern können, zählt nicht mehr.
    /// `Err(None)`: Es wird keines gesucht (macOS, kein Suchpfad, oder ein
    /// Test hat keines gesetzt); `Err(Some)`: Die Suche fand keines.
    fn secret_tool(&self) -> Result<SystemTool, Option<NoTool>> {
        match &self.secret_tool {
            SecretTool::Fixed(Some(tool)) => Ok(tool.clone()),
            SecretTool::Fixed(None) => Err(None),
            SecretTool::Search(search) => find_tool(search, "secret-tool").map_err(Some),
        }
    }

    /// Das Paket mit `secret-tool`, wo es unter Linux fehlt. Als root hilft es
    /// nicht: Dort liegt das Programm, und der Befund sagt, was stattdessen
    /// gilt.
    #[must_use]
    pub fn keyring_tool_fix(&self) -> Option<FixAction> {
        match self.secret_tool() {
            Ok(_tool) => None,
            Err(missing) => self.missing_tool_fix(missing.as_ref()),
        }
    }

    /// [`KeyStore::keyring_tool_fix`] zu einer Suche, die schon lief.
    fn missing_tool_fix(&self, missing: Option<&NoTool>) -> Option<FixAction> {
        let of_root = missing.is_some_and(NoTool::because_of_root);
        (self.system != StoreKind::Keychain && !of_root)
            .then(|| FixAction::CopyCommand("sudo apt-get install libsecret-tools".to_owned()))
    }

    /// Ob `key_ref` in den Schlüsselbund des anderen Systems zeigt.
    fn is_foreign(&self, key_ref: &KeyRef) -> bool {
        key_ref.store() != StoreKind::File && key_ref.store() != self.system
    }

    /// Was gegen den Rückfall unter macOS hilft. Kann `security` einen
    /// solchen Schlüssel gar nicht tragen, hilft auch das Entsperren nicht,
    /// und der Befund schlägt nichts vor.
    fn unlock_keychain(&self, name: &str, key: &ApiKey) -> Option<FixAction> {
        (self.keychain_tool.is_some() && keychain_add_line(name, key).is_ok())
            .then(|| FixAction::CopyCommand("security unlock-keychain".to_owned()))
    }

    fn lookup_secret_service(
        &self,
        key_ref: &KeyRef,
        parse: ParseKey,
    ) -> Result<ApiKey, Diagnostic> {
        let tool = match self.secret_tool() {
            Ok(tool) => tool,
            Err(missing) => {
                // Unter macOS gibt es nichts zu installieren: Der Verweis stammt
                // von einer Linux-Maschine, und das Setzen legt ihn neu an.
                if self.system == StoreKind::Keychain {
                    return Err(unavailable(
                        key_ref,
                        "this reference points to the Secret Service of a Linux desktop, which \
                     this system does not have",
                        Some(set_again()),
                    ));
                }
                return Err(unavailable(
                    key_ref,
                    &format!(
                        "{}, so the system keyring cannot be asked",
                        no_secret_tool(missing.as_ref())
                    ),
                    self.missing_tool_fix(missing.as_ref()),
                ));
            }
        };
        match self.ask_entry(&tool, key_ref.name()) {
            Ok(Some(output)) => key_from_output(key_ref, &output, parse),
            Ok(None) => Err(unavailable(
                key_ref,
                "the system keyring holds no such entry",
                Some(set_again()),
            )),
            // Ein Schlüsselbund, der nicht antwortet oder nach seinem
            // Passwort fragt, hat den Eintrag nicht verloren.
            Err(refused) if refused.trouble == Some(Trouble::Locked) => {
                Err(self.locked_lookup(key_ref))
            }
            Err(refused) => Err(refused_lookup(key_ref, refused)),
        }
    }

    /// Die Antwort von `secret-tool lookup` auf den Eintrag `name`; `None`
    /// allein, wenn es ihn nicht gibt.
    ///
    /// Ohne ein Wort heißt: Es gibt ihn nicht, oder er liegt hinter einem
    /// gesperrten Schlüsselbund; das sagt erst die Suche. Findet sie ihn
    /// lesbar, wurde der Schlüsselbund dazwischen entsperrt, und `lookup`
    /// bekommt eine zweite Frage. Jeder andere Fehler ist keine Auskunft über
    /// den Eintrag. Wer ihn als fehlend läse, legte einen neuen Schlüssel
    /// über den alten.
    fn ask_entry(&self, tool: &SystemTool, name: &str) -> Result<Option<ToolOutput>, Refused> {
        let mut asked_again = false;
        loop {
            let output =
                run_tool_timed(tool, &attributes("lookup", name), None, self, &SECRET_TOOL)
                    .map_err(|failed| stalled_refused(failed, self.limit()))?;
            if output.status.success() {
                return Ok(Some(output));
            }
            if !output.is_silent() {
                return Err(self.no_answer(&output));
            }
            match self.entry_state(tool, name) {
                Entry::Locked => return Err(self.trouble_refused(Trouble::Locked)),
                Entry::Unknown(refused) => return Err(refused),
                Entry::Absent => return Ok(None),
                Entry::Readable if asked_again => {
                    return Err(format!(
                        "the system keyring holds the entry and did not hand it out ({})",
                        describe(&output, &SECRET_TOOL)
                    )
                    .into());
                }
                Entry::Readable => asked_again = true,
            }
        }
    }

    fn lookup_keychain(&self, key_ref: &KeyRef, parse: ParseKey) -> Result<ApiKey, Diagnostic> {
        if self.keychain_tool.is_none() {
            let why = if self.system == StoreKind::Keychain {
                "/usr/bin/security cannot be used here, so the macOS Keychain cannot be asked"
            } else {
                "this reference points to the macOS Keychain, which this system does not have"
            };
            return Err(unavailable(key_ref, why, Some(set_again())));
        }
        let output = self
            .find_in_keychain(key_ref.name())
            .map_err(|why| unavailable(key_ref, &why, None))?;
        if output.status.code() == Some(KEYCHAIN_NOT_FOUND) {
            return Err(unavailable(
                key_ref,
                "the macOS Keychain holds no such entry",
                Some(set_again()),
            ));
        }
        if output.status.code() == Some(KEYCHAIN_LOCKED) {
            return Err(self.locked_lookup(key_ref));
        }
        if !output.status.success() {
            return Err(unavailable(
                key_ref,
                &format!(
                    "the macOS Keychain did not hand out the entry ({})",
                    describe(&output, &SECURITY_TOOL)
                ),
                None,
            ));
        }
        key_from_output(key_ref, &output, parse)
    }

    /// `security find-generic-password` für den Eintrag `name`. Die Antwort
    /// kann den Schlüssel tragen.
    fn find_in_keychain(&self, name: &str) -> Result<ToolOutput, String> {
        let tool = self.keychain_program()?;
        let mut args = keychain_item("find-generic-password", name);
        args.push(OsString::from("-w"));
        run_tool(tool, &args, None, self, &SECURITY_TOOL)
    }

    fn keychain_program(&self) -> Result<&SystemTool, String> {
        self.keychain_tool
            .as_ref()
            .ok_or_else(|| format!("{KEYCHAIN_TOOL} cannot be used here"))
    }

    /// Legt den Schlüssel über `security -i` ab: Der Befehl samt Schlüssel
    /// steht auf `stdin`, `argv` trägt nur `-i`. Das `add-generic-password`
    /// nennt weder `-A` noch `-T`, also vertraut der Eintrag allein dem
    /// Werkzeug selbst.
    fn store_keychain(&self, name: &str, key: &ApiKey) -> Result<(), String> {
        let tool = self.keychain_program()?;
        let line = keychain_add_line(name, key)?;
        let args = [OsString::from("-i")];
        let output = run_tool(tool, &args, Some(line.as_bytes()), self, &SECURITY_TOOL)?;
        if !output.status.success() {
            return Err(describe_interactive(&output));
        }
        // Der Ausgang von `security -i` beweist nichts (Kopf dieser Datei):
        // Abgelegt ist der Schlüssel erst, wenn genau er zurückkommt.
        let back = self.find_in_keychain(name)?;
        let text = back.stdout.strip_suffix(b"\n").unwrap_or(&back.stdout);
        if back.status.success() && text == key.expose().as_bytes() {
            Ok(())
        } else {
            Err(format!(
                "{KEYCHAIN_TOOL} reported success, and the entry does not read back as the key"
            ))
        }
    }

    fn clear_keychain(&self, name: &str) -> Result<(), String> {
        let tool = self.keychain_program()?;
        let args = keychain_item("delete-generic-password", name);
        let output = run_tool(tool, &args, None, self, &SECURITY_TOOL)?;
        // Anders als `secret-tool clear` meldet `security` einen fehlenden
        // Eintrag als Fehler; hier heißt das nur: schon weg.
        if output.status.success() || output.status.code() == Some(KEYCHAIN_NOT_FOUND) {
            Ok(())
        } else {
            Err(describe(&output, &SECURITY_TOOL))
        }
    }

    fn store_secret_service(&self, name: &str, key: &ApiKey) -> Result<(), Refused> {
        let tool = self.secret_tool().map_err(|missing| Refused {
            why: no_secret_tool(missing.as_ref()),
            fix: self.missing_tool_fix(missing.as_ref()),
            trouble: None,
        })?;
        let mut args = vec![
            OsString::from("store"),
            OsString::from("--label"),
            OsString::from(format!("Humanitl access key ({name})")),
        ];
        args.extend(attributes("", name).into_iter().skip(1));
        let output = run_tool_timed(
            &tool,
            &args,
            Some(key.expose().as_bytes()),
            self,
            &SECRET_TOOL,
        )
        .map_err(|failed| stalled_refused(failed, self.limit()))?;
        if output.status.success() {
            Ok(())
        } else if output.is_silent() {
            // Etwa das Fenster für einen neuen Schlüsselbund, das ein Mensch
            // schließt: `secret-tool` nennt dann keinen Grund.
            Err(format!(
                "{} and gives no reason, as after a password window that was closed",
                describe(&output, &SECRET_TOOL)
            )
            .into())
        } else {
            Err(self.secret_service_refused(&output))
        }
    }

    /// Was der Schlüsselbund über den Eintrag `name` sagt, ohne ein Fenster.
    /// `secret-tool search` ohne `--unlock` fragt nie nach dem Passwort, darum
    /// gilt hier immer die kurze Frist; zu einem gesperrten Eintrag nennt es
    /// die Attribute und meldet, dass es sein Geheimnis nicht holen kann. Was
    /// es sonst ausgibt, bleibt im überschriebenen Puffer von [`ToolOutput`].
    fn entry_state(&self, tool: &SystemTool, name: &str) -> Entry {
        let args = attributes("search", name);
        let output = match run_tool_within(tool, &args, None, self, &SECRET_TOOL, self.timeout) {
            Ok(output) => output,
            Err(failed) => return Entry::Unknown(stalled_refused(failed, self.timeout)),
        };
        if String::from_utf8_lossy(&output.stderr).contains(LOCKED_ENTRY) {
            Entry::Locked
        } else if output.is_silent() {
            Entry::Absent
        } else if output.status.success() {
            if output.stdout.is_empty() {
                Entry::Absent
            } else {
                Entry::Readable
            }
        } else {
            Entry::Unknown(self.no_answer(&output))
        }
    }

    /// Was `trouble` heißt, und der Schritt dagegen auf diesem Desktop.
    fn trouble_refused(&self, trouble: Trouble) -> Refused {
        let (why, fix) = match trouble {
            Trouble::Asked => return asked_refused(self.limit()),
            Trouble::Locked => {
                let (step, fix) = self.unlock_step();
                (
                    format!(
                        "{} is locked and was not unlocked; {step}",
                        self.system.keyring_label()
                    ),
                    fix,
                )
            }
            Trouble::NoLogin => (
                "the system keyring has no login keyring, as on a desktop that does not unlock \
                 the keyring at sign-in, and no window could ask here for the password of a new \
                 one"
                .to_owned(),
                None,
            ),
        };
        Refused {
            why,
            fix,
            trouble: Some(trouble),
        }
    }

    /// Wie ein Mensch den gesperrten Schlüsselbund hier entsperrt. Ein
    /// Programm nennt der Satz nur, wenn es im Suchpfad liegt: unter KDE die
    /// Verwaltung von `KWallet`, sonst `seahorse` ("Passwords and Keys").
    fn unlock_step(&self) -> (String, Option<FixAction>) {
        if self.system == StoreKind::Keychain {
            return (
                "unlock it with `security unlock-keychain`, then try again".to_owned(),
                Some(FixAction::CopyCommand(
                    "security unlock-keychain".to_owned(),
                )),
            );
        }
        let found = |name: &str| {
            self.desktop_search
                .as_deref()
                .is_some_and(|search| find_tool(search, name).is_ok())
        };
        let kde = ["kwalletmanager6", "kwalletmanager5"];
        if let Some(name) = kde
            .into_iter()
            .filter(|_| self.on_kde)
            .find(|name| found(name))
        {
            return (
                format!("open the wallet in KDE Wallet Manager ({name}), then try again"),
                Some(FixAction::CopyCommand(name.to_owned())),
            );
        }
        if found("seahorse") {
            return (
                "unlock the keyring \"Login\" in Passwords and Keys (seahorse), then try again"
                    .to_owned(),
                Some(FixAction::CopyCommand("seahorse".to_owned())),
            );
        }
        (
            "unlock it with the keyring program of your desktop, then try again".to_owned(),
            None,
        )
    }

    /// Der Grund aus einem gescheiterten Aufruf von `secret-tool`. Das Programm
    /// ist da; sein Paket hilft hier nie.
    fn secret_service_refused(&self, output: &ToolOutput) -> Refused {
        if let Some(trouble) = Trouble::of(output) {
            return self.trouble_refused(trouble);
        }
        let said = describe(output, &SECRET_TOOL);
        match Unanswered::of(output) {
            Some(Unanswered::NoService) if self.on_kde => format!(
                "no key store answers: switch on KWallet in the system settings of KDE ({said})"
            )
            .into(),
            Some(Unanswered::NoService) => Refused {
                why: format!(
                    "no key store answers: gnome-keyring or KWallet is missing or not running \
                     ({said})"
                ),
                fix: Some(FixAction::CopyCommand(
                    "sudo apt-get install gnome-keyring".to_owned(),
                )),
                trouble: None,
            },
            Some(Unanswered::NoBus) => {
                format!("there is no session bus, and a key store is reached only over it ({said})")
                    .into()
            }
            None => said.into(),
        }
    }

    /// [`KeyStore::secret_service_refused`] für eine Frage nach einem Eintrag:
    /// Ein Fehler, den hier niemand kennt, ist keine Antwort darauf.
    fn no_answer(&self, output: &ToolOutput) -> Refused {
        let refused = self.secret_service_refused(output);
        if refused.trouble.is_some() || Unanswered::of(output).is_some() {
            return refused;
        }
        format!("the system keyring did not answer ({})", refused.why).into()
    }

    fn clear_secret_service(&self, name: &str) -> Result<(), Refused> {
        let tool = self
            .secret_tool()
            .map_err(|missing| no_secret_tool(missing.as_ref()))?;
        let output = run_tool_timed(&tool, &attributes("clear", name), None, self, &SECRET_TOOL)
            .map_err(|failed| stalled_refused(failed, self.limit()))?;
        // `secret-tool clear` endet auch ohne passenden Eintrag mit 0; ein
        // anderer Code ist ein Fehler des Schlüsselbunds. Gesperrt endet es
        // mit 1 und ohne Text, und der Eintrag bleibt (GitHub #334): Das zählt
        // nie als entfernt.
        if output.status.success() {
            Ok(())
        } else if Trouble::of(&output).is_none()
            && matches!(self.entry_state(&tool, name), Entry::Locked)
        {
            Err(format!(
                "the system keyring is locked and was not unlocked, so the entry is still there; \
                 {}",
                self.unlock_step().0
            )
            .into())
        } else {
            Err(self.secret_service_refused(&output))
        }
    }

    fn lookup_file(&self, key_ref: &KeyRef, parse: ParseKey) -> Result<ApiKey, Diagnostic> {
        let path = self.file_path(key_ref.name());
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(nofollow_flag())
            .open(&path)
            .map_err(|error| {
                unavailable(
                    key_ref,
                    &format!("{} cannot be opened ({error})", path.display()),
                    Some(set_again()),
                )
            })?;
        let meta = file.metadata().map_err(|error| {
            unavailable(
                key_ref,
                &format!("{} cannot be read ({error})", path.display()),
                Some(set_again()),
            )
        })?;
        if !meta.is_file() || meta.uid() != self.uid {
            return Err(unavailable(
                key_ref,
                &format!(
                    "{} is not a regular file of this account (uid {}); a key another account \
                     placed there is not used",
                    path.display(),
                    meta.uid()
                ),
                None,
            ));
        }
        let mode = meta.mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(unavailable(
                key_ref,
                &format!(
                    "{} is mode {mode:04o}, readable by others; the key is not used until the \
                     file is 0600",
                    path.display()
                ),
                Some(FixAction::CopyCommand(format!(
                    "chmod 600 {}",
                    shell_path(&path)
                ))),
            ));
        }
        let mut bytes = Zeroizing::new(Vec::new());
        Read::take(
            &mut file,
            u64::try_from(MAX_KEY_BYTES).unwrap_or(u64::MAX) + 1,
        )
        .read_to_end(&mut bytes)
        .map_err(|error| {
            unavailable(
                key_ref,
                &format!("{} cannot be read ({error})", path.display()),
                Some(set_again()),
            )
        })?;
        let text = std::str::from_utf8(&bytes).map_err(|_not_text| {
            unavailable(key_ref, "the key file is not text", Some(set_again()))
        })?;
        parse(text).map_err(|_refused| {
            unavailable(
                key_ref,
                &format!("{} does not hold a usable key", path.display()),
                Some(set_again()),
            )
        })
    }

    fn write_file(&self, name: &str, key: &ApiKey) -> Result<(), String> {
        self.ensure_key_dir()?;
        let path = self.file_path(name);
        let tmp = self.key_dir.join(format!(
            ".{name}.key.tmp-{}-{}",
            std::process::id(),
            TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let written = (|| -> io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(FILE_MODE)
                .custom_flags(nofollow_flag())
                .open(&tmp)?;
            file.write_all(key.expose().as_bytes())?;
            file.sync_all()?;
            fs::rename(&tmp, &path)?;
            File::open(&self.key_dir)?.sync_all()
        })();
        written.map_err(|error| {
            let _ignored = fs::remove_file(&tmp);
            format!("{}: {error}", path.display())
        })
    }

    fn remove_file(&self, name: &str) -> Result<(), String> {
        let path = self.file_path(name);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }

    /// Legt das Verzeichnis der Schlüssel mit `0700` an, oder übernimmt ein
    /// vorhandenes nur, wenn es ein Verzeichnis dieses Kontos ist.
    fn ensure_key_dir(&self) -> Result<(), String> {
        DirBuilder::new()
            .recursive(true)
            .mode(DIR_MODE)
            .create(&self.key_dir)
            .map_err(|error| format!("{}: {error}", self.key_dir.display()))?;
        let meta = fs::symlink_metadata(&self.key_dir)
            .map_err(|error| format!("{}: {error}", self.key_dir.display()))?;
        if !meta.is_dir() || meta.uid() != self.uid {
            return Err(format!(
                "{} is not a directory of this account",
                self.key_dir.display()
            ));
        }
        if meta.mode() & 0o077 != 0 {
            fs::set_permissions(
                &self.key_dir,
                std::os::unix::fs::PermissionsExt::from_mode(DIR_MODE),
            )
            .map_err(|error| format!("{}: {error}", self.key_dir.display()))?;
        }
        Ok(())
    }
}

/// `CONFIG_020` für einen Schlüsselbund, der ohne den Rückfall in die Datei
/// nicht nahm oder nicht herausgab (HUM-523). Der Grund ist der Text des
/// Werkzeugs ohne den Wert.
fn keyring_failed(refused: Refused) -> Diagnostic {
    Diagnostic::builder(
        refused.trouble.map_or(CONFIG_020, Trouble::code),
        Severity::Error,
    )
    .why(refused.why)
    .maybe_fix(refused.fix)
    .build()
}

/// Warum der Schlüsselbund einen Schlüssel nicht nahm oder nicht herausgab,
/// und der eine Schritt dagegen, wo es einen gibt.
#[derive(Debug)]
struct Refused {
    why: String,
    fix: Option<FixAction>,
    /// Ein Zustand des Schlüsselbunds mit eigenem Code (GitHub #334).
    trouble: Option<Trouble>,
}

impl Refused {
    /// Der Code, wenn ein Eintrag deshalb nicht entfernt wurde.
    const fn clear_code(&self) -> DiagnosticCode {
        match self.trouble {
            Some(Trouble::Asked) => CONFIG_030,
            _ => CONFIG_020,
        }
    }
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self {
            why,
            fix: None,
            trouble: None,
        }
    }
}

/// Was `secret-tool search` zu einem Eintrag sagt, dessen Sammlung gesperrt
/// ist.
const LOCKED_ENTRY: &str = "Cannot get secret of a locked object";

/// Der Pfad des Schlüsselbunds „Login“ im Secret Service.
const LOGIN_COLLECTION: &str = "/org/freedesktop/secrets/collection/login";

/// Ein Schlüsselbund, der antwortet und trotzdem nichts herausgibt oder
/// nimmt (GitHub #334). Ohne diese Unterscheidung sah ein gesperrter wie
/// einer ohne Eintrag aus, und ein Befund schlug vor, den Schlüssel neu zu
/// hinterlegen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trouble {
    /// Gesperrt, und kein Fenster konnte nach dem Passwort fragen.
    Locked,
    /// Er fragte in einem Fenster nach einem Passwort, und in der Frist
    /// antwortete niemand.
    Asked,
    /// Es gibt keinen Schlüsselbund „Login“, und hier fragte kein Fenster
    /// nach dem Passwort eines neuen.
    NoLogin,
}

impl Trouble {
    /// Der Code des Befunds. Eine abgelaufene Frist beweist keinen
    /// gesperrten Eintrag und hat deshalb ihren eigenen.
    const fn code(self) -> DiagnosticCode {
        match self {
            Self::Locked => CONFIG_026,
            Self::Asked => CONFIG_030,
            Self::NoLogin => CONFIG_027,
        }
    }

    /// Der Code, wenn der Schlüssel deshalb in der Datei liegt: Die Codes
    /// von [`Trouble::code`] sagen, dass nichts abgelegt wurde.
    const fn stored_code(self) -> DiagnosticCode {
        match self {
            Self::Locked | Self::Asked => CONFIG_028,
            Self::NoLogin => CONFIG_029,
        }
    }

    /// Aus den Meldungen von `secret-tool` (libsecret und gnome-keyring).
    fn of(output: &ToolOutput) -> Option<Self> {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("in a locked collection") || stderr.contains(LOCKED_ENTRY) {
            Some(Self::Locked)
        } else if stderr.contains(LOGIN_COLLECTION) {
            // Den Satz davor schreibt gnome-keyring in seiner eigenen Sprache
            // (`GLib`); `LC_ALL` des Werkzeugs ändert ihn nicht. Allein der
            // Pfad ist in jeder Sprache derselbe.
            Some(Self::NoLogin)
        } else {
            None
        }
    }
}

/// Was der Schlüsselbund ohne Fenster über einen Eintrag sagt
/// ([`KeyStore::entry_state`]).
#[derive(Debug)]
enum Entry {
    /// Er liegt hinter einem gesperrten Schlüsselbund.
    Locked,
    /// Er liegt da, und sein Geheimnis ließ sich holen.
    Readable,
    /// Es gibt ihn nicht.
    Absent,
    /// Niemand weiß es: Der Schlüsselbund antwortete nicht in der Frist oder
    /// mit einem Fehler. Das heißt nie „gibt es nicht“.
    Unknown(Refused),
}

/// Ein Aufruf, der in die Frist `limit` lief ([`Trouble::Asked`]).
fn asked_refused(limit: Duration) -> Refused {
    Refused {
        why: format!(
            "secret-tool did not answer within {} s: the system keyring may be asking for a \
             password in a window, to unlock it or to create its login keyring; answer that \
             window when you try again, otherwise check that the session bus and the keyring run",
            limit.as_secs()
        ),
        fix: None,
        trouble: Some(Trouble::Asked),
    }
}

/// Ein Aufruf, der nicht endete: Lief er in die Frist `limit`, fragte der
/// Schlüsselbund wahrscheinlich in einem Fenster nach seinem Passwort.
fn stalled_refused(failed: ToolError, limit: Duration) -> Refused {
    if failed.stalled {
        asked_refused(limit)
    } else {
        failed.why.into()
    }
}

/// Warum hinter `secret-tool` niemand antwortet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unanswered {
    /// Der Sitzungsbus kennt keinen Dienst `org.freedesktop.secrets`.
    NoService,
    /// Es gibt keinen Sitzungsbus.
    NoBus,
}

impl Unanswered {
    /// Aus den Meldungen von `dbus-daemon`, `dbus-broker` und `GLib`. Eine
    /// Meldung, die hier niemand kennt, ist keines von beiden.
    fn of(output: &ToolOutput) -> Option<Self> {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let says = |words: &[&str]| words.iter().any(|word| stderr.contains(word));
        if says(&[
            "org.freedesktop.secrets was not provided",
            "name is not activatable",
        ]) {
            Some(Self::NoService)
        } else if says(&["Cannot autolaunch D-Bus", "Could not connect: "]) {
            Some(Self::NoBus)
        } else {
            None
        }
    }
}

/// Ob der Mensch an einem KDE-Desktop sitzt. Dort ist `KWallet` da und höchstens
/// ausgeschaltet.
fn is_kde(env: &crate::Env) -> bool {
    env.non_empty("KDE_FULL_SESSION").is_some()
        || env
            .non_empty("XDG_CURRENT_DESKTOP")
            .is_some_and(|names| names.split(':').any(|name| name == "KDE"))
}

/// Der Verweis auf den Schlüssel `name` an diesem Ort.
fn named_ref(store: StoreKind, name: &str) -> KeyRef {
    KeyRef {
        store,
        name: name.to_owned(),
    }
}

/// Die Argumente für `secret-tool <command>` mit den Attributen des Eintrags.
fn attributes(command: &str, name: &str) -> Vec<OsString> {
    [command, "service", SECRET_SERVICE_APP, "account", name]
        .into_iter()
        .map(OsString::from)
        .collect()
}

/// Die Argumente von `security <command>` für den Eintrag `name`.
fn keychain_item(command: &str, name: &str) -> Vec<OsString> {
    [command, "-s", SECRET_SERVICE_APP, "-a", name]
        .into_iter()
        .map(OsString::from)
        .collect()
}

/// Die eine Zeile für `security -i`, die `key` unter `name` ablegt oder den
/// Eintrag ersetzt (`-U`).
///
/// `security -i` kennt doppelte Anführungszeichen, in denen `\` das nächste
/// Zeichen schützt; gemessen kommt damit jedes druckbare ASCII-Zeichen exakt
/// zurück. `-X` mit Hexadezimaltext bräuchte kein Maskieren, verdoppelt aber
/// jede Länge und stößt schon bei 2000 Bytes an die Zeilengrenze.
///
/// # Errors
///
/// Ein Grund ohne den Schlüssel, wenn `security` diesen Schlüssel nicht
/// unverändert trüge: Bytes außerhalb von druckbarem ASCII kämen als
/// Hexadezimaltext zurück, und eine Zeile über [`MAX_KEYCHAIN_LINE`] würde
/// zerschnitten.
fn keychain_add_line(name: &str, key: &ApiKey) -> Result<Zeroizing<String>, String> {
    let text = key.expose();
    if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        return Err(
            "the key has characters outside printable ASCII, and /usr/bin/security would hand \
             them back in another form"
                .to_owned(),
        );
    }
    let head = format!(
        "add-generic-password -U -s {SECRET_SERVICE_APP} -a {name} -l \"Humanitl access key \
         ({name})\" -w \""
    );
    let escapes = text.bytes().filter(|byte| matches!(byte, b'"' | b'\\'));
    let length = head.len() + text.len() + escapes.count() + "\"\n".len();
    if length > MAX_KEYCHAIN_LINE {
        return Err(format!(
            "the key makes a command of {length} bytes, and /usr/bin/security takes \
             {MAX_KEYCHAIN_LINE}"
        ));
    }
    // Die volle Länge von Anfang an: Wüchse der Text, bliebe eine Kopie des
    // Schlüssels im alten Puffer stehen, die niemand überschreibt.
    let mut line = Zeroizing::new(String::with_capacity(length));
    line.push_str(&head);
    for character in text.chars() {
        if matches!(character, '"' | '\\') {
            line.push('\\');
        }
        line.push(character);
    }
    line.push_str("\"\n");
    Ok(line)
}

/// Der Schlüssel aus der Antwort eines Werkzeugs.
fn key_from_output(
    key_ref: &KeyRef,
    output: &ToolOutput,
    parse: ParseKey,
) -> Result<ApiKey, Diagnostic> {
    // Gelesen wird an Ort und Stelle: `stdout` wird beim Fallenlassen
    // überschrieben, eine Kopie als `String` würde es nicht.
    let text = std::str::from_utf8(&output.stdout).map_err(|_not_text| {
        unavailable(key_ref, "the keyring entry is not text", Some(set_again()))
    })?;
    // `secret-tool` hängt einen Zeilenumbruch an, wenn es an ein Terminal
    // schreibt, `security -w` immer; ein Schlüssel trägt keinen Leerraum
    // (`ApiKey::new`). Ein Eintrag, den eine ältere Fassung samt
    // Anführungszeichen abgelegt hat, wirkt trotzdem: dieselbe Bereinigung
    // wie beim Setzen (HUM-283).
    parse(text).map_err(|_refused| {
        unavailable(
            key_ref,
            "the keyring entry is not a usable key",
            Some(set_again()),
        )
    })
}

/// Der Befund eines Lesens, das der Schlüsselbund mit eigenem Code
/// verweigerte (`CONFIG_026`, `CONFIG_027`, `CONFIG_030`): Der Eintrag ist
/// nicht verloren, also kein Rat, ihn neu abzulegen.
fn refused_lookup(key_ref: &KeyRef, refused: Refused) -> Diagnostic {
    match refused.trouble {
        Some(trouble) => Diagnostic::builder(trouble.code(), Severity::Error)
            .why(format!(
                "the entry {key_ref} is not available: {}",
                refused.why
            ))
            .maybe_fix(refused.fix)
            .build(),
        None => unavailable(key_ref, &refused.why, refused.fix),
    }
}

/// Ob ein Befund des Lesens rät, den Schlüssel neu abzulegen: nur, wenn der
/// Speicher sagt, dass es den Eintrag nicht gibt oder er nicht taugt (GitHub
/// #334). Ein Aufrufer mit eigenem Befehl zum Ablegen setzt ihn dann ein; in
/// jedem anderen Fall gibt er den Schritt des Befunds weiter.
#[must_use]
pub fn asks_to_store_again(found: &Diagnostic) -> bool {
    found.code == LLM_009 && found.fix.as_ref() == Some(&set_again())
}

/// `LLM_009` mit Grund und Vorschlag. Der Satz nennt den Eintrag und nicht
/// die Einstellung, die auf ihn zeigt: Derselbe Speicher hält auch
/// Zugangsdaten eines Proxys und die Anmeldungen der Agenten.
fn unavailable(key_ref: &KeyRef, why: &str, fix: Option<FixAction>) -> Diagnostic {
    let builder = Diagnostic::builder(LLM_009, Severity::Error)
        .why(format!("the entry {key_ref} is not available: {why}"));
    match fix {
        Some(fix) => builder.fix(fix).build(),
        None => builder.build(),
    }
}

/// Der Vorschlag, den Schlüssel neu zu hinterlegen.
fn set_again() -> FixAction {
    FixAction::CopyCommand("humanitl llm key set".to_owned())
}

/// `O_NOFOLLOW`: Ein Symlink an der Stelle der Datei wird nicht verfolgt.
fn nofollow_flag() -> i32 {
    i32::try_from(rustix::fs::OFlags::NOFOLLOW.bits()).unwrap_or(0)
}

/// Was `secret-tool` und `security` von der Umgebung brauchen: den
/// Sitzungsbus, das Laufzeitverzeichnis mit seinem Socket, das
/// Heimverzeichnis (dort liegt der Schlüsselbund von macOS). Mehr bekommen sie
/// nicht, auch nicht die Sprache: Ihre Meldungen werden gelesen und kommen
/// deshalb immer auf Englisch ([`TOOL_LOCALE`]).
const TOOL_ENV: &[&str] = &["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR", "HOME"];

/// Englische Meldungen, und Namen in UTF-8 bleiben heil.
const TOOL_LOCALE: (&str, &str) = ("LC_ALL", "C.UTF-8");

/// Wie Befunde ein Werkzeug nennen.
struct ToolName {
    /// Der Name des Programms.
    name: &'static str,
    /// Was es heißt, wenn es nicht antwortet.
    stalled: &'static str,
}

const SECRET_TOOL: ToolName = ToolName {
    name: "secret-tool",
    stalled: "the session bus or the keyring does not respond",
};

const SECURITY_TOOL: ToolName = ToolName {
    name: "security",
    stalled: "the macOS Keychain does not respond, perhaps it waits for its password",
};

/// Was ein Werkzeug geantwortet hat.
struct ToolOutput {
    status: ExitStatus,
    /// Kann den Schlüssel tragen und wird deshalb überschrieben.
    stdout: Zeroizing<Vec<u8>>,
    stderr: Vec<u8>,
}

impl ToolOutput {
    /// Ob das Werkzeug gar nichts sagte. So endet `secret-tool` ohne den
    /// gesuchten Eintrag; ein Fehler trägt immer einen Text.
    fn is_silent(&self) -> bool {
        self.stdout.is_empty() && self.stderr.iter().all(u8::is_ascii_whitespace)
    }
}

/// Der Ausgang eines Aufrufs als kurzer Satz, ohne `stdout`.
fn describe(output: &ToolOutput, tool: &ToolName) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    sentence(output, tool, &stderr)
}

/// [`describe`] für `security -i`, dessen `stderr` nicht als Ganzes taugt:
/// Eine Eingabezeile, die es nicht versteht, wiederholt es dort wörtlich, und
/// die Zeile trägt den Schlüssel. In den Befund kommen deshalb nur die
/// Meldungen des Schlüsselbunds selbst.
fn describe_interactive(output: &ToolOutput) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let keychain = stderr
        .lines()
        .find(|line| line.starts_with("security: SecKeychain"))
        .unwrap_or_default();
    sentence(output, &SECURITY_TOOL, keychain)
}

/// Der Satz zu einem Ausgang und einem Ausschnitt von `stderr`.
fn sentence(output: &ToolOutput, tool: &ToolName, stderr: &str) -> String {
    let name = tool.name;
    let stderr: String = stderr
        .chars()
        .filter(|c| !c.is_control())
        .take(SHOWN_STDERR_CHARS)
        .collect();
    let code = output
        .status
        .code()
        .map_or_else(|| "a signal".to_owned(), |code| code.to_string());
    if stderr.trim().is_empty() {
        format!("{name} ended with {code}")
    } else {
        format!("{name} ended with {code}: {}", stderr.trim())
    }
}

/// Startet `program` mit `args` und nichts als [`KeyStore::env`] in der
/// Umgebung, schreibt `input` auf `stdin` und wartet höchstens
/// [`KeyStore::limit`] auf das Ende.
///
/// Blockierend; der Daemon ruft es auf einem eigenen Faden. Läuft die Frist ab,
/// wird das Programm beendet.
fn run_tool(
    program: &SystemTool,
    args: &[OsString],
    input: Option<&[u8]>,
    store: &KeyStore,
    tool: &ToolName,
) -> Result<ToolOutput, String> {
    run_tool_timed(program, args, input, store, tool).map_err(|failed| failed.why)
}

/// Ein Aufruf, der keine Antwort brachte.
struct ToolError {
    why: String,
    /// Er lief in die Frist.
    stalled: bool,
}

impl From<String> for ToolError {
    fn from(why: String) -> Self {
        Self {
            why,
            stalled: false,
        }
    }
}

/// [`run_tool`], das sagt, ob der Aufruf in die Frist lief.
fn run_tool_timed(
    program: &SystemTool,
    args: &[OsString],
    input: Option<&[u8]>,
    store: &KeyStore,
    tool: &ToolName,
) -> Result<ToolOutput, ToolError> {
    run_tool_within(program, args, input, store, tool, store.limit())
}

/// [`run_tool_timed`] mit der Frist `limit`.
fn run_tool_within(
    program: &SystemTool,
    args: &[OsString],
    input: Option<&[u8]>,
    store: &KeyStore,
    tool: &ToolName,
    limit: Duration,
) -> Result<ToolOutput, ToolError> {
    let mut child = program
        .command()
        .envs(store.env.iter().map(|(key, value)| (key, value)))
        .env(TOOL_LOCALE.0, TOOL_LOCALE.1)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            format!(
                "{} could not be started ({error})",
                program.path().display()
            )
        })?;
    if let Some(mut stdin) = child.stdin.take() {
        // Ein Programm, das `stdin` nicht liest, schließt es; dann zählt allein
        // sein Ausgang. Der Schlüssel ist kürzer als der Puffer einer Pipe,
        // also blockiert das Schreiben nicht.
        let _ignored = stdin.write_all(input.unwrap_or_default());
    }
    let status = wait_with_timeout(&mut child, limit, tool)?;
    let mut stdout = Zeroizing::new(Vec::new());
    if let Some(mut out) = child.stdout.take() {
        let _ignored = out.read_to_end(&mut stdout);
    }
    let mut stderr = Vec::new();
    if let Some(mut err) = child.stderr.take() {
        let _ignored = Read::take(&mut err, 4096).read_to_end(&mut stderr);
    }
    Ok(ToolOutput {
        status,
        stdout,
        stderr,
    })
}

/// Wartet auf `child`, höchstens `timeout` lang, und beendet es danach.
fn wait_with_timeout(
    child: &mut Child,
    timeout: Duration,
    tool: &ToolName,
) -> Result<ExitStatus, ToolError> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ignored = child.kill();
                let _ignored = child.wait();
                return Err(ToolError {
                    why: format!(
                        "{} did not answer within {} s; {}",
                        tool.name,
                        timeout.as_secs(),
                        tool.stalled
                    ),
                    stalled: true,
                });
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(error) => {
                return Err(format!("{} could not be awaited ({error})", tool.name).into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::test_support::write_executable;

    /// Eine Attrappe von `secret-tool`, die ihre Einträge als Dateien in
    /// `dir/store` ablegt. Der Schlüsselbund des Menschen bleibt unberührt.
    fn fake_tool(dir: &Path) -> SystemTool {
        let store = dir.join("store");
        fs::create_dir_all(&store).unwrap();
        let script = dir.join("secret-tool");
        write_executable(
            &script,
            &format!(
                "#!/bin/sh\nstore='{}'\nfor last; do :; done\nprintf '%s\\n' \"$*\" >> '{}'\n\
                 case \"$1\" in\n  store) cat > \"$store/$last\" ;;\n  \
                 lookup) [ -f \"$store/$last\" ] || exit 1; cat \"$store/$last\" ;;\n  \
                 clear) rm -f \"$store/$last\" ;;\nesac\n",
                store.display(),
                dir.join("argv.log").display()
            ),
        );
        SystemTool::stand_in(script)
    }

    /// Eine Attrappe, deren Sitzungsbus nie antwortet: Sie scheitert immer.
    fn broken_tool(dir: &Path) -> SystemTool {
        let script = dir.join("secret-tool-broken");
        write_executable(
            &script,
            "#!/bin/sh\necho 'Cannot autolaunch D-Bus without X11 $DISPLAY' >&2\nexit 1\n",
        );
        SystemTool::stand_in(script)
    }

    fn store_in(dir: &Path, tool: Option<SystemTool>) -> KeyStore {
        KeyStore {
            quiet: false,
            key_dir: dir.join("keys"),
            system: StoreKind::SecretService,
            secret_tool: SecretTool::Fixed(tool),
            keychain_tool: None,
            env: Vec::new(),
            on_kde: false,
            desktop_search: None,
            timeout: Duration::from_secs(5),
            patience: Duration::from_secs(5),
            waited_for: false,
            uid: process_uid(),
        }
    }

    const SECRET: &str = "sk-test-0123456789abcdef";

    #[test]
    fn a_reference_has_three_forms_and_nothing_else() {
        assert_eq!(
            KeyRef::parse("secret-service:humanitl/llm").unwrap(),
            KeyRef::secret_service("llm").unwrap()
        );
        assert_eq!(
            KeyRef::parse("file:llm").unwrap(),
            KeyRef::file("llm").unwrap()
        );
        for refused in [
            "",
            "llm",
            "secret-service:llm",
            "secret-service:other/llm",
            "file:",
            "file:../audit",
            "file:a/b",
            "file:LLM",
            "keyring:llm",
            "keychain:llm",
            "keychain:other/llm",
            "keychain:humanitl/LLM",
        ] {
            assert!(KeyRef::parse(refused).is_none(), "{refused:?}");
        }
        assert_eq!(
            KeyRef::secret_service("llm").unwrap().to_string(),
            "secret-service:humanitl/llm"
        );
        assert_eq!(KeyRef::file("llm").unwrap().to_string(), "file:llm");
        let keychain = KeyRef::parse("keychain:humanitl/llm").unwrap();
        assert_eq!(keychain, KeyRef::keychain("llm").unwrap());
        assert_eq!(keychain.store().as_str(), "keychain");
        assert_eq!(keychain.to_string(), "keychain:humanitl/llm");
    }

    #[test]
    fn proxy_credentials_are_user_colon_password_of_any_length() {
        // HUM-511: kein Mindestmaß wie beim Schlüssel, aber die Form
        // NUTZER:PASSWORT, ohne Leerraum.
        assert_eq!(ApiKey::credentials("u:p").unwrap().expose(), "u:p");
        assert_eq!(ApiKey::credentials(" \"u:p\"\n").unwrap().expose(), "u:p");
        assert_eq!(
            ApiKey::credentials("alice:a pass:word").unwrap().expose(),
            "alice:a pass:word",
            "a password may carry blanks and colons"
        );
        for refused in ["", "user", ":pass", "u s:p", "u:p\tq", "u:p\u{7}"] {
            let diagnostic = ApiKey::credentials(refused).unwrap_err();
            assert_eq!(diagnostic.code, CONFIG_020, "{refused:?}");
        }
        assert!(ApiKey::new("u:p").is_err(), "a key keeps its minimum");
    }

    #[test]
    fn short_proxy_credentials_come_back_from_the_file_and_the_keyring() {
        let dir = tempfile::tempdir().unwrap();
        let credentials = ApiKey::credentials("alice:pw").unwrap();
        let file = store_in(dir.path(), Some(broken_tool(dir.path())));
        let stored = file.store_named("egress-proxy", &credentials).unwrap();
        assert_eq!(stored.key_ref, KeyRef::file("egress-proxy").unwrap());
        assert_eq!(
            file.lookup_credentials(&stored.key_ref).unwrap().expose(),
            "alice:pw"
        );
        // Über den Weg eines Schlüssels sind sie zu kurz.
        assert!(file.lookup(&stored.key_ref).is_err());

        let keyring = store_in(dir.path(), Some(fake_tool(dir.path())));
        let stored = keyring.store_named("egress-proxy", &credentials).unwrap();
        assert_eq!(
            keyring
                .lookup_credentials(&stored.key_ref)
                .unwrap()
                .expose(),
            "alice:pw"
        );
    }

    #[test]
    fn the_key_never_shows_in_its_debug_form() {
        let key = ApiKey::new(SECRET).unwrap();
        let shown = format!("{key:?} {:?}", Some(&key));
        assert!(!shown.contains(SECRET), "{shown}");
        assert!(shown.contains(MASK), "{shown}");
    }

    #[test]
    fn a_key_with_white_space_or_nothing_is_config_020() {
        for refused in [
            "",
            "sk-0123456789abcdef 2",
            "sk-0123456789abcdef\n",
            "\tsk-0123456789abcdef",
        ] {
            let diagnostic = ApiKey::new(refused).unwrap_err();
            assert_eq!(diagnostic.code, CONFIG_020, "{refused:?}");
        }
        let long = "k".repeat(MAX_KEY_BYTES + 1);
        assert_eq!(ApiKey::new(&long).unwrap_err().code, CONFIG_020);
    }

    /// Ein eingefügter Schlüssel verliert Anführungszeichen und Leerraum
    /// außen und ist danach derselbe wie ohne; Leerraum im Inneren wird
    /// abgelehnt, und der Befund wiederholt den Schlüssel nicht (HUM-283).
    #[test]
    fn a_pasted_key_loses_its_quotes_and_inner_white_space_is_refused() {
        for pasted in [
            format!("\"{SECRET}\""),
            format!("'{SECRET}'"),
            format!("{SECRET}\""),
            format!("  {SECRET}\n"),
            format!("\" {SECRET} \"\r\n"),
        ] {
            let key = ApiKey::from_pasted(&pasted).unwrap();
            assert!(key.expose() == SECRET, "a pasted variant was not cleaned");
        }
        let inner = "sk-live-key 0123456789";
        let refused = ApiKey::from_pasted(&format!("\"{inner}\"")).unwrap_err();
        assert_eq!(refused.code, CONFIG_020);
        assert!(refused.why.contains("white space"), "{}", refused.why);
        assert!(
            !refused.why.contains("sk-live"),
            "the refusal repeats the key"
        );
        assert!(
            !refused.why.contains("0123456789"),
            "the refusal repeats the key"
        );
    }

    /// Ein Schlüssel unter 16 Zeichen ließe sich nicht verlässlich aus der
    /// Aufzeichnung halten (`?key=abc`) und wird abgelehnt, mit Grund und
    /// Ausweg; 16 Zeichen gehen (HUM-140, Review).
    #[test]
    fn a_key_too_short_to_mask_is_refused_with_why_and_fix() {
        let diagnostic = ApiKey::new("abc").unwrap_err();
        assert_eq!(diagnostic.code, CONFIG_020);
        assert!(diagnostic.why.contains("at least 16"), "{}", diagnostic.why);
        assert!(diagnostic.fix.is_some());
        let refused = ApiKey::new(&"k".repeat(MIN_KEY_CHARS - 1)).unwrap_err();
        assert_eq!(refused.code, CONFIG_020);
        assert!(ApiKey::new(&"k".repeat(MIN_KEY_CHARS)).is_ok());
    }

    #[test]
    fn the_keyring_takes_the_key_over_stdin_and_never_over_argv() {
        let dir = tempfile::tempdir().unwrap();
        let tool = fake_tool(dir.path());
        let store = store_in(dir.path(), Some(tool));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref, KeyRef::secret_service("llm").unwrap());
        assert!(stored.note.is_none());

        let argv = fs::read_to_string(dir.path().join("argv.log")).unwrap();
        assert!(argv.contains("store --label"), "{argv}");
        assert!(!argv.contains(SECRET), "the key reached argv: {argv}");
        assert_eq!(
            store.lookup(&stored.key_ref).unwrap().expose(),
            SECRET,
            "the key comes back over stdout"
        );
        assert!(
            !store.file_path("llm").exists(),
            "no plain file next to the keyring"
        );
    }

    #[test]
    fn without_a_keyring_the_key_lands_in_a_0600_file_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(broken_tool(dir.path())));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref, KeyRef::file("llm").unwrap());
        let fallback = stored.note.expect("the fallback is reported");
        assert_eq!(fallback.code, CONFIG_019);
        assert!(
            fallback.why.contains("Cannot autolaunch D-Bus"),
            "{}",
            fallback.why
        );

        let path = store.file_path("llm");
        let mode = fs::metadata(&path).unwrap().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dir_mode = fs::metadata(store.key_dir()).unwrap().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(store.lookup(&stored.key_ref).unwrap().expose(), SECRET);
    }

    /// Ein Schlüssel, den eine ältere Fassung samt Anführungszeichen und
    /// Zeilenumbruch abgelegt hat, wirkt beim Lesen, aus dem Schlüsselbund
    /// wie aus der Datei (HUM-283).
    #[test]
    fn a_key_stored_with_quotes_by_an_older_version_still_works() {
        let quoted = format!("\"{SECRET}\"\n");

        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(fake_tool(dir.path())));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        fs::write(dir.path().join("store").join("llm"), &quoted).unwrap();
        let key = store.lookup(&stored.key_ref).unwrap();
        assert!(key.expose() == SECRET, "the keyring entry was not cleaned");

        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(broken_tool(dir.path())));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        fs::write(store.file_path("llm"), &quoted).unwrap();
        let key = store.lookup(&stored.key_ref).unwrap();
        assert!(key.expose() == SECRET, "the key file was not cleaned");
    }

    /// Bleibt nach dem Ablegen im Schlüsselbund eine alte Datei des
    /// Rückfalls stehen, sagt der Befund es (HUM-140, Review).
    #[test]
    fn an_old_fallback_file_that_stays_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(fake_tool(dir.path())));
        // Ein Verzeichnis an der Stelle der Datei: `remove_file` scheitert.
        fs::create_dir_all(store.file_path("llm").join("blocker")).unwrap();
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref, KeyRef::secret_service("llm").unwrap());
        let note = stored.note.expect("the leftover is reported");
        assert_eq!(note.code, CONFIG_019);
        assert!(note.why.contains("could not be removed"), "{}", note.why);
        assert!(!note.why.contains(SECRET));
    }

    #[test]
    fn a_missing_key_is_llm_009_with_a_fix() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(fake_tool(dir.path())));
        for key_ref in [
            KeyRef::secret_service("llm").unwrap(),
            KeyRef::file("llm").unwrap(),
        ] {
            let diagnostic = store.lookup(&key_ref).unwrap_err();
            assert_eq!(diagnostic.code, LLM_009, "{key_ref}");
            assert_eq!(
                diagnostic.fix,
                Some(FixAction::CopyCommand("humanitl llm key set".to_owned())),
                "{key_ref}"
            );
        }
        let without_tool = store_in(dir.path(), None);
        let diagnostic = without_tool
            .lookup(&KeyRef::secret_service("llm").unwrap())
            .unwrap_err();
        assert_eq!(diagnostic.code, LLM_009);
        assert!(diagnostic.fix.is_some());
    }

    #[test]
    fn an_open_key_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), None);
        store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        let path = store.file_path("llm");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let diagnostic = store.lookup(&KeyRef::file("llm").unwrap()).unwrap_err();
        assert_eq!(diagnostic.code, LLM_009);
        assert!(!diagnostic.why.contains(SECRET));
        assert!(
            matches!(diagnostic.fix, Some(FixAction::CopyCommand(ref c)) if c.starts_with("chmod 600"))
        );
    }

    #[test]
    fn clearing_removes_the_entry_and_tolerates_a_missing_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(fake_tool(dir.path())));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        store.clear(&stored.key_ref).unwrap();
        assert_eq!(store.lookup(&stored.key_ref).unwrap_err().code, LLM_009);
        store.clear(&stored.key_ref).unwrap();
        store.clear(&KeyRef::file("llm").unwrap()).unwrap();
    }

    #[test]
    fn a_tool_that_never_answers_runs_into_the_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("secret-tool-hangs");
        write_executable(&script, "#!/bin/sh\nexec sleep 30\n");
        let store = store_in(dir.path(), Some(SystemTool::stand_in(script)))
            .with_timeout(Duration::from_millis(200));
        let started = Instant::now();
        let diagnostic = store
            .lookup(&KeyRef::secret_service("llm").unwrap())
            .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(10));
        // Wohl ein Fenster, das niemand beantwortete: kein verlorener
        // Eintrag (GitHub #334).
        assert_eq!(diagnostic.code, CONFIG_030);
        assert!(
            diagnostic.why.contains("did not answer"),
            "{}",
            diagnostic.why
        );
    }

    /// Eine Attrappe von `/usr/bin/security`, die sich verhält wie gemessen:
    /// `-i` liest den Befehl von `stdin`, `find -w` hängt einen Zeilenumbruch
    /// an, und ein fehlender Eintrag endet mit 44. Sie legt ihre Einträge als
    /// Dateien in `dir/keychain` ab; die Argumente landen in `argv.log`.
    fn fake_security(dir: &Path) -> SystemTool {
        let store = dir.join("keychain");
        fs::create_dir_all(&store).unwrap();
        let script = dir.join("security");
        write_executable(
            &script,
            &format!(
                r#"#!/bin/sh
store='{store}'
printf '%s\n' "$*" >> '{log}'
account=
if [ "$1" = -i ]; then
  line=$(cat)
  case "$line" in
    "add-generic-password -U -s humanitl -a "*) ;;
    *) echo "security: unknown command" >&2; exit 1 ;;
  esac
  account=$(printf '%s\n' "$line" | sed -e 's/.* -a \([a-z0-9_-]*\) .*/\1/')
  printf '%s' "$line" | sed -e 's/.* -w "//' -e 's/"$//' -e 's/\\\(.\)/\1/g' \
    > "$store/$account"
  exit 0
fi
command=$1
shift
while [ $# -gt 0 ]; do
  [ "$1" = -a ] && account=$2
  shift
done
[ -f "$store/$account" ] || {{
  echo 'security: SecKeychainSearchCopyNext: The specified item could not be found.' >&2
  exit 44
}}
case "$command" in
  find-generic-password) cat "$store/$account"; echo ;;
  delete-generic-password) rm -f "$store/$account" ;;
esac
"#,
                store = store.display(),
                log = dir.join("argv.log").display()
            ),
        );
        SystemTool::stand_in(script)
    }

    /// Eine Attrappe, die mit `body` antwortet, ohne etwas abzulegen.
    fn scripted_security(dir: &Path, body: &str) -> SystemTool {
        let script = dir.join("security-scripted");
        write_executable(&script, &format!("#!/bin/sh\ncat > /dev/null\n{body}\n"));
        SystemTool::stand_in(script)
    }

    fn keychain_in(dir: &Path, tool: Option<SystemTool>) -> KeyStore {
        store_in(dir, None).with_keychain_tool(tool)
    }

    fn paths_with(search: Option<&str>, dir: &Path) -> Paths {
        let mut pairs = vec![("HOME", dir.display().to_string())];
        if let Some(search) = search {
            pairs.push(("PATH", search.to_owned()));
        }
        Paths::new(crate::Env::from_pairs(pairs))
    }

    #[test]
    fn the_keychain_takes_the_key_over_stdin_and_never_over_argv() {
        let dir = tempfile::tempdir().unwrap();
        let store = keychain_in(dir.path(), Some(fake_security(dir.path())));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref, KeyRef::keychain("llm").unwrap());
        assert!(stored.note.is_none());

        let argv = fs::read_to_string(dir.path().join("argv.log")).unwrap();
        assert!(argv.starts_with("-i\n"), "{argv}");
        assert!(!argv.contains(SECRET), "the key reached argv: {argv}");
        assert_eq!(
            store.lookup(&stored.key_ref).unwrap().expose(),
            SECRET,
            "the key comes back over stdout, without the line break"
        );
        assert!(
            !store.file_path("llm").exists(),
            "no plain file next to the keychain"
        );
    }

    /// Der Befehl vertraut nur dem Werkzeug selbst: `-A` öffnete den Eintrag
    /// für jedes Programm, `-T` nähme ein weiteres auf.
    #[test]
    fn the_add_command_replaces_the_item_and_opens_it_to_nobody() {
        let key = ApiKey::new(SECRET).unwrap();
        let line = keychain_add_line("cloud", &key).unwrap();
        assert_eq!(
            line.as_str(),
            "add-generic-password -U -s humanitl -a cloud -l \
             \"Humanitl access key (cloud)\" -w \"sk-test-0123456789abcdef\"\n"
        );
        assert!(!line.contains(" -A"));
        assert!(!line.contains(" -T"));
    }

    /// Anführungszeichen und Backslash sind maskiert, und über die Attrappe,
    /// die so liest wie `security -i`, kommt der Schlüssel unverändert zurück.
    #[test]
    fn a_key_with_quotes_and_backslashes_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let store = keychain_in(dir.path(), Some(fake_security(dir.path())));
        for text in [
            r#"sk-"quoted"-0123456789"#,
            r"sk-back\slash-0123456789",
            r"sk-trailing-0123456789\",
            r#"sk-both-\"-0123456789"#,
            "sk-$HOME-`id`-'x'-0123456789",
        ] {
            let key = ApiKey::new(text).unwrap();
            let stored = store.store(&key).unwrap();
            assert_eq!(stored.key_ref, KeyRef::keychain("llm").unwrap(), "{text}");
            assert!(stored.note.is_none(), "{text}");
            let raw = fs::read(dir.path().join("keychain/llm")).unwrap();
            assert_eq!(raw, text.as_bytes(), "the item is not the key");
        }
        let line = keychain_add_line("llm", &ApiKey::new(r#"sk-a"b\c-0123456789"#).unwrap());
        assert!(
            line.unwrap()
                .ends_with("-w \"sk-a\\\"b\\\\c-0123456789\"\n"),
            "the line is not quoted"
        );
    }

    /// Ein scheiternder Befehl: `security -i` endet ungleich 0, der Schlüssel
    /// liegt in der Datei, und der Befund nennt das richtige Werkzeug und den
    /// richtigen Ausweg.
    #[test]
    fn a_failed_security_i_falls_back_to_the_file_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let tool = scripted_security(
            dir.path(),
            "echo 'security: SecKeychainItemCreateFromContent (<default>): User interaction is \
             not allowed.' >&2\necho 'add-generic-password: returned -25308' >&2\nexit 36",
        );
        let store = keychain_in(dir.path(), Some(tool));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref, KeyRef::file("llm").unwrap());
        let note = stored.note.expect("the fallback is reported");
        assert_eq!(note.code, CONFIG_019);
        assert_eq!(note.severity, Severity::Warning);
        assert!(
            note.why.starts_with("the macOS Keychain did not take"),
            "{}",
            note.why
        );
        assert!(
            note.why.contains("User interaction is not allowed"),
            "{}",
            note.why
        );
        assert!(note.why.contains("mode 0600"), "{}", note.why);
        assert!(!note.why.contains("secret-tool"), "{}", note.why);
        assert_eq!(
            note.fix,
            Some(FixAction::CopyCommand(
                "security unlock-keychain".to_owned()
            ))
        );
        assert_eq!(store.lookup(&stored.key_ref).unwrap().expose(), SECRET);
    }

    /// `security -i` meldet manche Fehler mit 0 und ohne Ausgabe. Ohne das
    /// Zurücklesen stünde dann ein Verweis auf einen Eintrag in der
    /// Konfiguration, den es nicht gibt, und der Schlüssel wäre verloren.
    #[test]
    fn a_silent_success_is_caught_by_reading_back() {
        let dir = tempfile::tempdir().unwrap();
        let tool = scripted_security(
            dir.path(),
            "case \"$1\" in -i) exit 0 ;; *) echo 'not-the-key'; exit 0 ;; esac",
        );
        let store = keychain_in(dir.path(), Some(tool));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref, KeyRef::file("llm").unwrap());
        let note = stored.note.expect("the fallback is reported");
        assert!(note.why.contains("does not read back"), "{}", note.why);
        assert!(!note.why.contains("not-the-key"), "{}", note.why);
        assert_eq!(store.lookup(&stored.key_ref).unwrap().expose(), SECRET);
    }

    /// `security -i` wiederholt eine Zeile, die es nicht versteht, wörtlich
    /// auf `stderr`. Davon erreicht nichts den Befund.
    #[test]
    fn the_stderr_of_security_i_never_carries_the_key_into_a_finding() {
        let dir = tempfile::tempdir().unwrap();
        let tool = scripted_security(
            dir.path(),
            &format!("echo 'security: unknown command \"{SECRET}\"' >&2\nexit 1"),
        );
        let store = keychain_in(dir.path(), Some(tool));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        let note = stored.note.expect("the fallback is reported");
        assert!(!note.why.contains(SECRET), "the key reached the finding");
        assert!(note.why.contains("security ended with 1"), "{}", note.why);

        // Auch wenn die Datei scheitert und der Fehler `CONFIG_020` wird.
        let blocked = keychain_in(dir.path(), store.keychain_tool.clone());
        fs::remove_dir_all(blocked.key_dir()).unwrap();
        fs::write(blocked.key_dir(), "a file where the directory belongs").unwrap();
        let refused = blocked.store(&ApiKey::new(SECRET).unwrap()).unwrap_err();
        assert_eq!(refused.code, CONFIG_020);
        assert!(
            refused.why.contains("the macOS Keychain did not take it"),
            "{}",
            refused.why
        );
        assert!(!refused.why.contains(SECRET), "the key reached the finding");
    }

    /// Was `security` nicht unverändert trüge, erreicht es gar nicht: Eine
    /// zu lange Zeile würde zerschnitten, Bytes außerhalb von ASCII kämen als
    /// Hexadezimaltext zurück. Beides landet in der Datei, ohne Vorschlag,
    /// der nicht hülfe.
    #[test]
    fn a_key_security_cannot_carry_stays_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = keychain_in(dir.path(), Some(fake_security(dir.path())));
        for text in ["k".repeat(MAX_KEY_BYTES), format!("sk-schlüssel-{SECRET}")] {
            let key = ApiKey::new(&text).unwrap();
            let stored = store.store(&key).unwrap();
            assert_eq!(stored.key_ref, KeyRef::file("llm").unwrap());
            let note = stored.note.expect("the fallback is reported");
            assert_eq!(note.code, CONFIG_019);
            assert!(note.fix.is_none(), "unlocking does not help here");
            assert!(!note.why.contains(&text), "the key reached the finding");
            assert_eq!(store.lookup(&stored.key_ref).unwrap(), key);
        }
        assert!(
            !dir.path().join("argv.log").exists(),
            "the tool was started"
        );
    }

    /// Die Grenze zählt die Maskierung mit, und bis zu ihr geht es durch.
    #[test]
    fn the_line_limit_counts_the_escapes() {
        let head = keychain_add_line("llm", &ApiKey::new(SECRET).unwrap())
            .unwrap()
            .len()
            - SECRET.len();
        let fits = "k".repeat(MAX_KEYCHAIN_LINE - head);
        let line = keychain_add_line("llm", &ApiKey::new(&fits).unwrap()).unwrap();
        assert_eq!(line.len(), MAX_KEYCHAIN_LINE);
        let doubled = "\"".repeat(MAX_KEYCHAIN_LINE - head);
        assert!(keychain_add_line("llm", &ApiKey::new(&doubled).unwrap()).is_err());
    }

    /// Ein Schlüssel, den der Rückfall als Datei abgelegt hat, wirkt weiter
    /// über seinen Verweis, und das nächste Setzen zieht ihn um.
    #[test]
    fn a_file_key_keeps_working_and_setting_moves_it_to_the_keychain() {
        let dir = tempfile::tempdir().unwrap();
        let old = keychain_in(dir.path(), None)
            .store(&ApiKey::new(SECRET).unwrap())
            .unwrap();
        assert_eq!(old.key_ref, KeyRef::file("llm").unwrap());
        let note = old.note.expect("the fallback is reported");
        assert!(note.why.starts_with("the macOS Keychain"), "{}", note.why);

        let store = keychain_in(dir.path(), Some(fake_security(dir.path())));
        assert_eq!(store.lookup(&old.key_ref).unwrap().expose(), SECRET);

        let moved = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(moved.key_ref, KeyRef::keychain("llm").unwrap());
        assert!(moved.note.is_none());
        assert!(!store.file_path("llm").exists(), "the file stayed");
        assert_eq!(store.lookup(&moved.key_ref).unwrap().expose(), SECRET);
    }

    /// Bleibt die alte Datei stehen, sagt der Befund es mit dem richtigen
    /// Namen des Schlüsselbunds.
    #[test]
    fn an_old_fallback_file_that_stays_names_the_keychain() {
        let dir = tempfile::tempdir().unwrap();
        let store = keychain_in(dir.path(), Some(fake_security(dir.path())));
        fs::create_dir_all(store.file_path("llm").join("blocker")).unwrap();
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref, KeyRef::keychain("llm").unwrap());
        let note = stored.note.expect("the leftover is reported");
        assert!(
            note.why
                .starts_with("the access key is in the macOS Keychain now")
        );
    }

    #[test]
    fn clearing_the_keychain_tolerates_a_missing_entry_and_reports_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let store = keychain_in(dir.path(), Some(fake_security(dir.path())));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        store.clear(&stored.key_ref).unwrap();
        assert_eq!(store.lookup(&stored.key_ref).unwrap_err().code, LLM_009);
        store.clear(&stored.key_ref).unwrap();

        let tool = scripted_security(dir.path(), "echo 'security: refused' >&2\nexit 51");
        let refused = keychain_in(dir.path(), Some(tool))
            .clear(&stored.key_ref)
            .unwrap_err();
        assert_eq!(refused.code, CONFIG_020);
        assert!(
            refused.why.contains("security ended with 51"),
            "{}",
            refused.why
        );
    }

    #[test]
    fn a_missing_keychain_entry_and_a_refusing_keychain_read_differently() {
        let dir = tempfile::tempdir().unwrap();
        let key_ref = KeyRef::keychain("llm").unwrap();
        let store = keychain_in(dir.path(), Some(fake_security(dir.path())));
        let missing = store.lookup(&key_ref).unwrap_err();
        assert_eq!(missing.code, LLM_009);
        assert!(
            missing.why.contains("holds no such entry"),
            "{}",
            missing.why
        );

        let tool = scripted_security(dir.path(), "echo 'security: locked' >&2\nexit 36");
        let locked = keychain_in(dir.path(), Some(tool))
            .lookup(&key_ref)
            .unwrap_err();
        assert_eq!(locked.code, CONFIG_026);
        assert!(locked.why.contains("is still stored"), "{}", locked.why);
        assert!(
            locked.why.contains("the macOS Keychain is locked"),
            "{}",
            locked.why
        );
        let unlock = Some(FixAction::CopyCommand(
            "security unlock-keychain".to_owned(),
        ));
        assert_eq!(locked.fix, unlock);
        let only_there = keychain_in(
            dir.path(),
            Some(scripted_security(
                dir.path(),
                "echo 'security: locked' >&2\nexit 36",
            )),
        )
        .lookup_in_keyring("agents-depot")
        .unwrap_err();
        assert_eq!(only_there.code, CONFIG_026);
        assert_eq!(only_there.fix, unlock);

        let tool = scripted_security(dir.path(), "echo 'security: denied' >&2\nexit 51");
        let refused = keychain_in(dir.path(), Some(tool))
            .lookup(&key_ref)
            .unwrap_err();
        assert_eq!(refused.code, LLM_009);
        assert!(refused.why.contains("did not hand out"), "{}", refused.why);
        assert!(!asks_to_store_again(&refused));
    }

    /// Die Frist und ihr Text gelten auch für `security`.
    #[test]
    fn a_keychain_that_never_answers_runs_into_the_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("security-hangs");
        write_executable(&script, "#!/bin/sh\nexec sleep 30\n");
        let store = keychain_in(dir.path(), Some(SystemTool::stand_in(script)))
            .with_timeout(Duration::from_millis(200));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        let note = stored.note.expect("the fallback is reported");
        assert!(note.why.contains("security did not answer"), "{}", note.why);
        assert!(!note.why.contains("secret-tool"), "{}", note.why);
    }

    /// Eine Konfiguration, die zwischen den Systemen wandert, nennt einen Ort,
    /// den es hier nicht gibt. Der Befund sagt das, und auf macOS schlägt er
    /// kein Paket von Linux vor.
    #[test]
    fn a_reference_of_the_other_system_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let on_macos = keychain_in(dir.path(), Some(fake_security(dir.path())));
        let foreign = on_macos
            .lookup(&KeyRef::secret_service("llm").unwrap())
            .unwrap_err();
        assert_eq!(foreign.code, LLM_009);
        assert!(foreign.why.contains("Linux desktop"), "{}", foreign.why);
        assert_eq!(foreign.fix, Some(set_again()));

        let on_linux = store_in(dir.path(), None);
        let foreign = on_linux
            .lookup(&KeyRef::keychain("llm").unwrap())
            .unwrap_err();
        assert_eq!(foreign.code, LLM_009);
        assert!(foreign.why.contains("macOS Keychain"), "{}", foreign.why);
        assert_eq!(foreign.fix, Some(set_again()));
    }

    /// Eine Attrappe, die nichts tut als mit diesem Fehlertext zu enden.
    fn tool_that_says(dir: &Path, stderr: &str) -> SystemTool {
        let script = dir.join("secret-tool-says");
        write_executable(
            &script,
            &format!("#!/bin/sh\necho '{stderr}' >&2\nexit 1\n"),
        );
        SystemTool::stand_in(script)
    }

    /// Ist `secret-tool` da und kein Schlüsselbund dahinter, nennt der Befund
    /// den fehlenden Dienst und nie das Paket von `secret-tool`.
    #[test]
    fn a_missing_key_store_is_told_from_a_missing_tool() {
        let no_service = "secret-tool: The name org.freedesktop.secrets was not provided by any \
                          .service files";
        let keyring = Some(FixAction::CopyCommand(
            "sudo apt-get install gnome-keyring".to_owned(),
        ));
        for (stderr, says, fix) in [
            (
                no_service,
                "gnome-keyring or KWallet is missing or not running",
                keyring.clone(),
            ),
            (
                "secret-tool: The name is not activatable",
                "gnome-keyring or KWallet",
                keyring,
            ),
            (
                "Cannot autolaunch D-Bus without X11",
                "there is no session bus",
                None,
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let store = store_in(dir.path(), Some(tool_that_says(dir.path(), stderr)));
            assert_eq!(store.keyring_tool_fix(), None, "the tool is there");
            let key = ApiKey::new(SECRET).unwrap();
            let note = store
                .store(&key)
                .unwrap()
                .note
                .expect("the fallback is reported");
            assert_eq!(note.code, CONFIG_019);
            assert!(note.why.contains(says), "{}", note.why);
            assert!(note.why.contains("it is stored in"), "{}", note.why);
            assert_eq!(note.fix, fix, "{stderr}");

            let only_there = store.lookup_in_keyring("llm").expect_err("nothing answers");
            assert!(only_there.why.contains(says), "{}", only_there.why);
            assert_eq!(only_there.fix, fix, "{stderr}");
        }
    }

    /// Ein `secret-tool` vor einem Schlüsselbund im Zustand `state`, wie
    /// gnome-keyring 48 und libsecret 0.21 ihn in einer VM meldeten (GitHub
    /// #334): `locked` mit dem Eintrag `llm` und `agents-depot`, `empty`
    /// gesperrt ohne Einträge, `nologin` ohne Schlüsselbund „Login“, `asks`
    /// mit einem Fenster, das niemand beantwortet; `nologin-de` wie `nologin`
    /// mit dem Satz eines deutschen gnome-keyring, `locked-asks` gesperrt mit
    /// dem Eintrag, wo `lookup` und `store` ein Fenster öffneten, `slow` ein
    /// offener, der erst nach einer Sekunde antwortet.
    fn keyring_in_state(dir: &Path, state: &str) -> SystemTool {
        let script = dir.join(format!("secret-tool-{state}"));
        let body = match state {
            "locked" => {
                "case \"$1\" in\n  lookup) exit 1 ;;\n  \
                 search) printf '[/1]\\nlabel = x\\n'; \
                 echo 'secret-tool: Cannot get secret of a locked object' >&2 ;;\n  \
                 store) cat >/dev/null; \
                 echo 'secret-tool: Cannot create an item in a locked collection' >&2; exit 1 ;;\n  \
                 clear) exit 1 ;;\n\
                 esac\n"
            }
            "locked-asks" => {
                "case \"$1\" in\n  \
                 search) printf '[/1]\\nlabel = x\\n'; \
                 echo 'secret-tool: Cannot get secret of a locked object' >&2 ;;\n  \
                 *) exec sleep 30 ;;\nesac\n"
            }
            "nologin-de" => {
                "case \"$1\" in\n  lookup) exit 1 ;;\n  search) : ;;\n  \
                 store) cat >/dev/null; echo 'secret-tool: Objekt existiert nicht unter dem Pfad \
                 \u{201e}/org/freedesktop/secrets/collection/login\u{201c}' >&2; exit 1 ;;\n\
                 esac\n"
            }
            "slow" => {
                "case \"$1\" in\n  lookup) sleep 1; printf 'sk-slow-key-0123456789' ;;\n  \
                 store) cat >/dev/null; sleep 1 ;;\n  search) : ;;\nesac\n"
            }
            "empty" => {
                "case \"$1\" in\n  lookup) exit 1 ;;\n  search) : ;;\n  \
                 store) cat >/dev/null; \
                 echo 'secret-tool: Cannot create an item in a locked collection' >&2; exit 1 ;;\n\
                 esac\n"
            }
            "nologin" => {
                "case \"$1\" in\n  lookup) exit 1 ;;\n  search) : ;;\n  \
                 store) cat >/dev/null; echo 'secret-tool: Object does not exist at path \
                 \u{201c}/org/freedesktop/secrets/collection/login\u{201d}' >&2; exit 1 ;;\n\
                 esac\n"
            }
            "asks" => "case \"$1\" in\n  search) : ;;\n  *) exec sleep 30 ;;\nesac\n",
            // Der Eintrag ist lesbar, und das Ablegen scheitert mit einem
            // Satz, den hier niemand kennt.
            "refuses" => {
                "case \"$1\" in\n  search) printf '[/1]\\nlabel = x\\n' ;;\n  \
                 store) cat >/dev/null; echo 'secret-tool: no space left' >&2; exit 1 ;;\nesac\n"
            }
            // Nur `search` antwortet nie; `lookup` hinterlässt eine Spur.
            "search-hangs" => {
                "case \"$1\" in\n  search) exec sleep 30 ;;\n  \
                 lookup) : > \"$0.looked\"; exit 1 ;;\n  \
                 store) cat >/dev/null; \
                 echo 'secret-tool: Cannot create an item in a locked collection' >&2; exit 1 ;;\n\
                 esac\n"
            }
            // Der Mensch schloss das Fenster für einen neuen Schlüsselbund.
            "closed" => {
                "case \"$1\" in\n  store) cat >/dev/null; exit 1 ;;\n  lookup) exit 1 ;;\nesac\n"
            }
            "slow-clear" => "case \"$1\" in\n  clear) sleep 1 ;;\nesac\n",
            other => panic!("no state {other}"),
        };
        write_executable(&script, &format!("#!/bin/sh\n{body}"));
        SystemTool::stand_in(script)
    }

    /// Gesperrt ist nicht leer: Lesen sagt, dass der Schlüsselbund gesperrt
    /// ist und der Eintrag noch da, und schlägt nie vor, den Schlüssel neu zu
    /// hinterlegen; der Schlüssel der Anmeldedateien wird nicht als fehlend
    /// gemeldet (dann entstünde ein neuer). Speichern legt den Schlüssel in
    /// die Datei, mit eigenem Code.
    ///
    /// Mutationsbeweis: ohne die Frage `entry_state` in `lookup_secret_service`
    /// und `keyring_lookup` fällt der Test (alter Text "holds no such entry",
    /// `Ok(None)`).
    #[test]
    fn a_locked_keyring_is_not_a_missing_entry() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(keyring_in_state(dir.path(), "locked")));
        let key_ref = KeyRef::secret_service("llm").unwrap();

        let read = store.lookup(&key_ref).unwrap_err();
        assert_eq!(read.code, CONFIG_026, "{}", read.why);
        assert!(
            read.why
                .contains("the system keyring is locked and was not unlocked"),
            "{}",
            read.why
        );
        assert!(read.why.contains("is still stored"), "{}", read.why);
        assert!(!read.why.contains("holds no such entry"), "{}", read.why);
        assert_ne!(read.fix, Some(set_again()), "{}", read.why);
        assert!(!asks_to_store_again(&read));

        let only_there = store.lookup_in_keyring("agents-depot").unwrap_err();
        assert_eq!(only_there.code, CONFIG_026, "{}", only_there.why);

        let key = ApiKey::new(SECRET).unwrap();
        let stored = store.store(&key).unwrap();
        assert_eq!(stored.key_ref.store(), StoreKind::File);
        let note = stored.note.expect("the fallback is reported");
        assert_eq!(note.code, CONFIG_028, "{}", note.why);
        assert!(
            note.why.contains("the system keyring is locked"),
            "{}",
            note.why
        );
        assert!(note.why.contains("it is stored in"), "{}", note.why);
        assert!(
            note.why
                .contains(&store.file_path("llm").display().to_string()),
            "{}",
            note.why
        );
        assert!(
            note.why.contains("stays in the locked keyring"),
            "{}",
            note.why
        );
        assert!(!note.why.contains("Cannot create"), "{}", note.why);

        // Entfernen meldet Erfolg nur, wenn der Eintrag weg ist: Gesperrt
        // endet `secret-tool clear` mit 1, und der Eintrag bleibt.
        let kept = store.clear(&key_ref).unwrap_err();
        assert!(kept.why.contains("still there"), "{}", kept.why);
        let file_ref = KeyRef::file("llm").unwrap();
        store.clear(&file_ref).unwrap();
        let leftover = store
            .clear_leftover(&file_ref)
            .expect("the entry in the locked keyring is named");
        assert_eq!(leftover.code, CONFIG_026);
        assert_eq!(leftover.severity, Severity::Warning);
        // Der Satz sagt nichts über eine Datei: Es muss keine gegeben haben.
        assert!(
            leftover.why.starts_with("an earlier entry humanitl/llm"),
            "{}",
            leftover.why
        );
        assert_eq!(
            leftover.fix,
            Some(FixAction::CopyCommand(
                "secret-tool clear service humanitl account llm".to_owned()
            ))
        );

        let refused = store.store_in_keyring("agents-depot", &key).unwrap_err();
        assert_eq!(refused.code, CONFIG_026);
    }

    /// Ein gesperrter Schlüsselbund ohne den Eintrag hält wirklich keinen:
    /// Das bleibt "holds no such entry" mit dem Vorschlag, ihn zu hinterlegen.
    #[test]
    fn a_locked_keyring_without_the_entry_still_holds_none() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(keyring_in_state(dir.path(), "empty")));
        let key_ref = KeyRef::secret_service("llm").unwrap();
        let read = store.lookup(&key_ref).unwrap_err();
        assert!(read.why.contains("holds no such entry"), "{}", read.why);
        assert_eq!(read.fix, Some(set_again()));
        assert!(asks_to_store_again(&read));
        assert_eq!(store.lookup_in_keyring("agents-depot").unwrap(), None);
        assert_eq!(
            store.clear_leftover(&KeyRef::file("llm").unwrap()),
            None,
            "nothing stays"
        );
    }

    /// Ohne Schlüsselbund „Login“ sagt der Befund das, mit eigenem Code, und
    /// der Schlüssel liegt in der Datei, die Humanitl schon anbietet.
    ///
    /// Mutationsbeweis: ohne den Fall `NoLogin` in `Trouble::of` steht wieder
    /// der rohe Text "Object does not exist" unter `CONFIG_019`.
    ///
    /// gnome-keyring schreibt den Satz in seiner eigenen Sprache; erkannt
    /// wird er am Pfad allein (Review zu GitHub #334). Mutationsbeweis: die
    /// alte Bedingung mit "does not exist at path" lässt `nologin-de` fallen.
    #[test]
    fn without_a_login_keyring_the_key_goes_to_the_file() {
        for state in ["nologin", "nologin-de"] {
            let dir = tempfile::tempdir().unwrap();
            let store = store_in(dir.path(), Some(keyring_in_state(dir.path(), state)));
            let key = ApiKey::new(SECRET).unwrap();
            let stored = store.store(&key).unwrap();
            assert_eq!(stored.key_ref.store(), StoreKind::File);
            let note = stored.note.expect("the fallback is reported");
            assert_eq!(note.code, CONFIG_029, "{state}: {}", note.why);
            assert!(note.why.contains("has no login keyring"), "{}", note.why);
            assert!(note.why.contains("it is stored in"), "{}", note.why);
            assert!(!note.why.contains("Object does not exist"), "{}", note.why);
            assert!(!note.why.contains("Objekt existiert"), "{}", note.why);
            assert_eq!(note.fix, None);

            let refused = store.store_in_keyring("agents-depot", &key).unwrap_err();
            assert_eq!(refused.code, CONFIG_027, "{state}: {}", refused.why);
        }
    }

    /// Ein Stand öffnet kein Fenster: Liegt der Eintrag hinter einem
    /// gesperrten Schlüsselbund, sagt `lookup_without_window` das sofort,
    /// ohne `lookup`, das hier ein Fenster öffnete und in die Frist liefe.
    ///
    /// Mutationsbeweis: `quietly`, das immer `Ok(())` gibt, lässt den Test
    /// fallen (der Befund nennt dann ein Fenster, das niemand beantwortete);
    /// ebenso ein `lookup_as`, das `quiet` nicht liest.
    #[test]
    fn a_status_never_opens_a_window() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(
            dir.path(),
            Some(keyring_in_state(dir.path(), "locked-asks")),
        )
        .with_timeout(Duration::from_millis(300));
        let key_ref = KeyRef::secret_service("llm").unwrap();
        let found = store.lookup_without_window(&key_ref).unwrap_err();
        assert_eq!(found.code, CONFIG_026);
        assert!(found.why.contains("is still stored"), "{}", found.why);
        assert!(!found.why.contains("did not answer"), "{}", found.why);
        let found = store
            .lookup_credentials_without_window(&key_ref)
            .unwrap_err();
        assert_eq!(found.code, CONFIG_026);
    }

    /// Ein Fehler, den hier niemand kennt, ist keine Antwort „gibt es nicht“:
    /// Der Eintrag kann noch da sein, und niemand soll ihn neu ablegen.
    ///
    /// Mutationsbeweis: `lookup_secret_service`, das jeden Fehler ohne
    /// Ausgabe als fehlenden Eintrag liest, lässt den Test fallen.
    #[test]
    fn an_unknown_error_is_not_a_missing_entry() {
        for said in [
            "secret-tool: GDBus.Error:org.freedesktop.DBus.Error.NoReply: Remote peer disconnected",
            "secret-tool: Failed to activate service: timed out (service_start_timeout=120000ms)",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let store = store_in(dir.path(), Some(tool_that_says(dir.path(), said)));
            let key_ref = KeyRef::secret_service("llm").unwrap();
            for found in [
                store.lookup(&key_ref).unwrap_err(),
                store.lookup_without_window(&key_ref).unwrap_err(),
            ] {
                assert_eq!(found.code, LLM_009);
                assert!(found.why.contains("did not answer"), "{}", found.why);
                assert!(!found.why.contains("no such entry"), "{}", found.why);
                assert_eq!(found.fix, None);
                assert!(!asks_to_store_again(&found));
            }
            // Auch wenn die Suche danach leer antwortet, zählt der Fehler.
            let script = dir.path().join("secret-tool-empty-search");
            write_executable(
                &script,
                &format!("#!/bin/sh\n[ \"$1\" = search ] && exit 0\necho '{said}' >&2\nexit 1\n"),
            );
            let store = store_in(dir.path(), Some(SystemTool::stand_in(script)));
            let found = store.lookup(&key_ref).unwrap_err();
            assert!(found.why.contains("did not answer"), "{}", found.why);
            assert!(!asks_to_store_again(&found));
        }
    }

    /// Findet die Suche den Eintrag, den `lookup` nicht herausgab, wurde der
    /// Schlüsselbund dazwischen entsperrt: `lookup` bekommt eine zweite Frage,
    /// und schweigt es wieder, fehlt der Eintrag trotzdem nicht.
    ///
    /// Mutationsbeweis: `Entry::Readable` als „nicht da“ in `ask_entry` lässt
    /// den Test fallen.
    #[test]
    fn an_entry_the_search_finds_is_never_missing() {
        let key_ref = KeyRef::secret_service("llm").unwrap();
        for (state, second) in [
            (
                "unlocked",
                "[ -e \"$0.asked\" ] && printf 'sk-second-key-0123456789' && exit 0",
            ),
            ("silent", ":"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let script = dir.path().join(format!("secret-tool-{state}"));
            write_executable(
                &script,
                &format!(
                    "#!/bin/sh\n[ \"$1\" = search ] && printf '[/1]\\nlabel = x\\n' && exit 0\n\
                     {second}\n: > \"$0.asked\"\nexit 1\n"
                ),
            );
            let asked = dir.path().join(format!("secret-tool-{state}.asked"));
            let store = store_in(dir.path(), Some(SystemTool::stand_in(script)));
            let read = store.lookup(&key_ref);
            let _ = std::fs::remove_file(&asked);
            let only_there = store.lookup_in_keyring("llm");
            if state == "unlocked" {
                assert_eq!(read.unwrap().expose(), "sk-second-key-0123456789");
                assert!(only_there.unwrap().is_some());
            } else {
                let read = read.unwrap_err();
                assert!(read.why.contains("did not hand it out"), "{}", read.why);
                assert!(!asks_to_store_again(&read));
                let only_there = only_there.expect_err("the entry is there");
                assert!(only_there.why.contains("did not hand it out"));
            }
        }
    }

    /// Antwortet `secret-tool search` nicht in der Frist, weiß niemand, ob
    /// der Eintrag hinter einem gesperrten Schlüsselbund liegt. Ein Stand
    /// fragt dann nicht weiter, und kein Lesen meldet ihn als fehlend.
    ///
    /// Mutationsbeweis: `entry_state`, das eine abgelaufene Frist als
    /// „nicht da“ liest, lässt den Test fallen.
    #[test]
    fn a_search_without_an_answer_is_not_a_missing_entry() {
        let dir = tempfile::tempdir().unwrap();
        let tool = keyring_in_state(dir.path(), "search-hangs");
        let looked = dir.path().join("secret-tool-search-hangs.looked");
        let store = store_in(dir.path(), Some(tool)).with_timeout(Duration::from_millis(300));
        let key_ref = KeyRef::secret_service("llm").unwrap();

        let quiet = store.lookup_without_window(&key_ref).unwrap_err();
        assert_eq!(quiet.code, CONFIG_030, "{}", quiet.why);
        assert!(!looked.exists(), "a status asked on and may open a window");

        let read = store.lookup(&key_ref).unwrap_err();
        assert!(looked.exists());
        assert_eq!(read.code, CONFIG_030, "{}", read.why);
        assert!(!asks_to_store_again(&read));
        // Sonst entstünde ein neuer Schlüssel über dem alten.
        let only_there = store.lookup_in_keyring("agents-depot").unwrap_err();
        assert_eq!(only_there.code, CONFIG_030, "{}", only_there.why);
    }

    /// Nach dem Ablegen sucht der Speicher den früheren Eintrag mit der
    /// kurzen Frist: Die lange gilt nur, wo ein Fenster fragen kann.
    ///
    /// Mutationsbeweis: `entry_state` mit der Frist des Ablegens lässt den
    /// Test fallen.
    #[test]
    fn the_search_after_storing_keeps_the_short_limit() {
        let dir = tempfile::tempdir().unwrap();
        let tool = keyring_in_state(dir.path(), "search-hangs");
        let mut store = store_in(dir.path(), Some(tool));
        store.timeout = Duration::from_millis(300);
        store.patience = Duration::from_secs(20);
        let started = Instant::now();
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(stored.note.unwrap().code, CONFIG_028);
    }

    /// Scheitert das Ablegen aus einem anderen Grund, und liegt ein früherer
    /// Eintrag lesbar im Schlüsselbund, nennt der Befund ihn.
    ///
    /// Mutationsbeweis: die Frage nur bei gesperrtem Schlüsselbund lässt den
    /// Test fallen.
    #[test]
    fn an_earlier_entry_that_stays_is_named_whatever_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(keyring_in_state(dir.path(), "refuses")));
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref.store(), StoreKind::File);
        let note = stored.note.unwrap();
        assert_eq!(note.code, CONFIG_019);
        for part in [
            "the earlier entry humanitl/llm stays in the system keyring",
            "`secret-tool clear service humanitl account llm`",
        ] {
            assert!(note.why.contains(part), "{}", note.why);
        }
        assert!(!note.why.contains("locked"), "{}", note.why);
    }

    /// Wer das Fenster für einen neuen Schlüsselbund schließt, bekommt von
    /// `secret-tool` keinen Text. Der Befund sagt trotzdem, dass dort nichts
    /// abgelegt wurde.
    #[test]
    fn a_closed_window_says_that_nothing_was_stored() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(keyring_in_state(dir.path(), "closed")));
        let key = ApiKey::new(SECRET).unwrap();
        let refused = store.store_in_keyring("agents-depot", &key).unwrap_err();
        let note = store.store(&key).unwrap().note.unwrap();
        for (why, says) in [
            (refused.why, "nothing was stored in the system keyring"),
            (note.why, "the system keyring did not take the access key"),
        ] {
            assert!(why.contains(says), "{why}");
            assert!(why.contains("password window that was closed"), "{why}");
        }
    }

    /// Auch beim Entfernen wartet ein Mensch: Der Schlüsselbund bekommt die
    /// lange Frist für sein Fenster.
    ///
    /// Mutationsbeweis: `clear` ohne `patient()` meldet, dass der Schlüssel
    /// nicht entfernt wurde.
    #[test]
    fn removing_waits_as_long_as_storing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = store_in(dir.path(), Some(keyring_in_state(dir.path(), "slow-clear")));
        store.timeout = Duration::from_millis(300);
        store.patience = Duration::from_secs(10);
        store
            .clear(&KeyRef::secret_service("llm").unwrap())
            .unwrap();
    }

    /// Wer ablegt, wartet länger als wer liest: Der Schlüsselbund bekommt
    /// beim Ablegen [`PERSON_TIMEOUT`], damit ein Mensch sein Fenster
    /// beantworten kann (GitHub #334).
    ///
    /// Mutationsbeweis: `store_named` ohne `patient()` legt den Schlüssel in
    /// die Datei, weil die kurze Frist abläuft.
    #[test]
    fn storing_waits_longer_than_reading() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = store_in(dir.path(), Some(keyring_in_state(dir.path(), "slow")));
        store.timeout = Duration::from_millis(300);
        store.patience = Duration::from_secs(10);
        let key_ref = KeyRef::secret_service("llm").unwrap();
        let read = store.lookup(&key_ref).unwrap_err();
        assert!(read.why.contains("did not answer within"), "{}", read.why);
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref.store(), StoreKind::SecretService);
        assert!(stored.note.is_none(), "{:?}", stored.note);
        assert_eq!(
            store.patient().lookup(&key_ref).unwrap().expose(),
            "sk-slow-key-0123456789"
        );
    }

    /// Fragt der Schlüsselbund in einem Fenster nach seinem Passwort und
    /// antwortet niemand, sagt der Befund das, statt einen Bus zu nennen, der
    /// nicht antwortet; neu hinterlegen schlägt er nicht vor.
    ///
    /// Mutationsbeweis: `stalled_refused`, das die Frist wie jeden anderen
    /// Fehler behandelt, lässt den Test fallen.
    #[test]
    fn a_keyring_that_asks_in_a_window_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path(), Some(keyring_in_state(dir.path(), "asks")))
            .with_timeout(Duration::from_millis(200));
        let key_ref = KeyRef::secret_service("llm").unwrap();
        let read = store.lookup(&key_ref).unwrap_err();
        assert!(
            read.why
                .contains("may be asking for a password in a window"),
            "{}",
            read.why
        );
        assert_eq!(read.code, CONFIG_030);
        assert_eq!(read.fix, None);
        let refused = store
            .store_in_keyring("agents-depot", &ApiKey::new(SECRET).unwrap())
            .unwrap_err();
        assert_eq!(refused.code, CONFIG_030);
    }

    /// Der Schritt zum Entsperren nennt nur ein Programm, das da ist: unter
    /// KDE die Verwaltung von `KWallet`, sonst `seahorse`, ohne beides keines.
    ///
    /// Mutationsbeweis: ein `unlock_step`, das immer `seahorse` vorschlägt,
    /// lässt den Fall ohne Programm fallen.
    #[test]
    fn the_unlock_step_names_only_a_program_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let tool = keyring_in_state(dir.path(), "locked");
        let desktop = dir.path().join("desktop");
        fs::create_dir_all(&desktop).unwrap();
        crate::system_tool::stand_ins_in(&desktop);
        let search = Some(desktop.display().to_string());
        let key_ref = KeyRef::secret_service("llm").unwrap();
        let fix_of = |on_kde: bool| {
            let mut store =
                store_in(dir.path(), Some(tool.clone())).with_desktop_search(search.clone());
            store.on_kde = on_kde;
            let found = store.lookup(&key_ref).unwrap_err();
            (found.why, found.fix)
        };

        let (why, fix) = fix_of(false);
        assert_eq!(fix, None, "{why}");
        assert!(why.contains("the keyring program of your desktop"), "{why}");
        assert!(!why.contains("seahorse"), "{why}");

        write_executable(&desktop.join("seahorse"), "#!/bin/sh\n");
        let (why, fix) = fix_of(false);
        assert_eq!(fix, Some(FixAction::CopyCommand("seahorse".to_owned())));
        assert!(why.contains("Passwords and Keys"), "{why}");

        write_executable(&desktop.join("kwalletmanager6"), "#!/bin/sh\n");
        let (why, fix) = fix_of(true);
        assert_eq!(
            fix,
            Some(FixAction::CopyCommand("kwalletmanager6".to_owned()))
        );
        assert!(why.contains("KDE Wallet Manager"), "{why}");
        let (_, fix) = fix_of(false);
        assert_eq!(fix, Some(FixAction::CopyCommand("seahorse".to_owned())));
        crate::system_tool::stand_ins_out(&desktop);
    }

    /// Unter KDE ist `KWallet` der Schlüsselbund: einschalten, nichts
    /// installieren.
    #[test]
    fn on_kde_the_key_store_to_switch_on_is_kwallet() {
        for (key, value, on_kde) in [
            ("XDG_CURRENT_DESKTOP", "KDE", true),
            ("XDG_CURRENT_DESKTOP", "ubuntu:KDE", true),
            ("KDE_FULL_SESSION", "true", true),
            ("XDG_CURRENT_DESKTOP", "ubuntu:GNOME", false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().display().to_string();
            let paths = Paths::new(crate::Env::from_pairs([
                ("HOME", home.as_str()),
                (key, value),
            ]));
            let stderr = "The name org.freedesktop.secrets was not provided by any .service files";
            let found = KeyStore::for_system(&paths, StoreKind::SecretService)
                .with_secret_tool(Some(tool_that_says(dir.path(), stderr)))
                .lookup_in_keyring("llm")
                .expect_err("nothing answers");
            assert_eq!(
                found.why.contains("switch on KWallet"),
                on_kde,
                "{}",
                found.why
            );
            assert_eq!(found.fix.is_none(), on_kde, "{value}");
        }
    }

    /// Ein Werkzeug, dessen Meldungen der Sprache des Menschen folgen, wird
    /// trotzdem verstanden.
    #[test]
    fn a_translated_tool_is_asked_in_english() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("secret-tool-translated");
        write_executable(
            &script,
            "#!/bin/sh\ncase \"${LC_ALL:-$LANG}\" in\n  \
             de*) echo 'D-Bus kann nicht automatisch gestartet werden' ;;\n  \
             *) echo 'Cannot autolaunch D-Bus without X11' ;;\nesac >&2\nexit 1\n",
        );
        let home = dir.path().display().to_string();
        let paths = Paths::new(crate::Env::from_pairs([
            ("HOME", home.as_str()),
            ("LANG", "de_DE.UTF-8"),
            ("LC_ALL", "de_DE.UTF-8"),
        ]));
        let found = KeyStore::for_system(&paths, StoreKind::SecretService)
            .with_secret_tool(Some(SystemTool::stand_in(script)))
            .lookup(&KeyRef::secret_service("llm").unwrap())
            .expect_err("nothing answers");
        assert!(
            found.why.contains("there is no session bus"),
            "{}",
            found.why
        );
    }

    /// Ein Verweis, hinter dem kein Schlüsselbund antwortet, ist kein
    /// fehlender Eintrag.
    #[test]
    fn a_reference_without_a_key_store_names_the_key_store() {
        let dir = tempfile::tempdir().unwrap();
        let tool = tool_that_says(
            dir.path(),
            "The name org.freedesktop.secrets was not provided by any .service files",
        );
        let found = store_in(dir.path(), Some(tool))
            .lookup(&KeyRef::secret_service("llm").unwrap())
            .expect_err("nothing answers");
        assert_eq!(found.code, LLM_009);
        assert!(found.why.contains("gnome-keyring"), "{}", found.why);
        assert!(!found.why.contains("holds no such entry"), "{}", found.why);
        assert_eq!(
            found.fix,
            Some(FixAction::CopyCommand(
                "sudo apt-get install gnome-keyring".to_owned()
            ))
        );
    }

    /// Die Texte unter Linux bleiben, wie sie waren.
    #[test]
    fn the_linux_fallback_keeps_its_words() {
        let dir = tempfile::tempdir().unwrap();
        let stored = store_in(dir.path(), None)
            .store(&ApiKey::new(SECRET).unwrap())
            .unwrap();
        let note = stored.note.expect("the fallback is reported");
        assert_eq!(
            note.why,
            format!(
                "the system keyring did not take the access key (secret-tool is not installed); \
                 it is stored in {} with mode 0600 instead, readable by this account only",
                dir.path().join("keys/llm.key").display()
            )
        );
        assert_eq!(
            note.fix,
            Some(FixAction::CopyCommand(
                "sudo apt-get install libsecret-tools".to_owned()
            ))
        );
    }

    /// Nur `/usr/bin` im Suchpfad öffnet den Schlüsselbund von macOS. Ohne
    /// das erreichten die Tests mit Wegwerf-Pfaden den des Menschen.
    #[test]
    fn the_keychain_tool_needs_usr_bin_on_the_search_path() {
        let dir = tempfile::tempdir().unwrap();
        for (search, expected) in [
            (None, None),
            (Some("/does/not/exist"), None),
            (Some("/opt/x:/usr/bin:/bin"), Some(KEYCHAIN_TOOL)),
            (Some("/opt/x:/usr/bin/:/bin"), Some(KEYCHAIN_TOOL)),
        ] {
            let paths = paths_with(search, dir.path());
            let store = KeyStore::for_system(&paths, StoreKind::Keychain);
            assert_eq!(store.system, StoreKind::Keychain);
            assert_eq!(
                store.keychain_tool.as_ref().map(SystemTool::path),
                expected.map(Path::new).filter(|tool| tool.exists())
            );
        }
        let paths = paths_with(Some("/usr/bin"), dir.path());
        let linux = KeyStore::for_system(&paths, StoreKind::SecretService);
        assert!(linux.keychain_tool.is_none());
    }

    /// Ein Werkzeug bekommt den Sitzungsbus, das Laufzeitverzeichnis, das
    /// Heimverzeichnis, sonst nichts aus der Umgebung. Seine Meldungen sind
    /// englisch, was auch der Mensch eingestellt hat.
    #[test]
    fn a_tool_gets_only_what_it_needs_from_the_environment() {
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("seen");
        let tool = dir.path().join("tool");
        write_executable(
            &tool,
            &format!("#!/bin/sh\n/usr/bin/env > '{}'\nexit 1\n", seen.display()),
        );
        let paths = Paths::new(crate::Env::from_pairs([
            ("HOME", "/home/u"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/x/bus"),
            ("XDG_RUNTIME_DIR", "/run/x"),
            ("LANG", "de_DE.UTF-8"),
            ("LANGUAGE", "de"),
            ("LC_ALL", "de_DE.UTF-8"),
            ("LC_MESSAGES", "de_DE.UTF-8"),
            ("PATH", "/nonexistent"),
            ("LD_PRELOAD", "/nonexistent.so"),
        ]));
        KeyStore::for_paths(&paths)
            .with_secret_tool(Some(SystemTool::stand_in(tool)))
            .lookup(&KeyRef::secret_service("llm").unwrap())
            .unwrap_err();
        let seen = fs::read_to_string(seen).unwrap();
        let mut keys: Vec<&str> = seen
            .lines()
            .filter_map(|line| line.split('=').next())
            // What a shell sets itself.
            .filter(|key| !matches!(*key, "PWD" | "SHLVL" | "_" | "OLDPWD"))
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "DBUS_SESSION_BUS_ADDRESS",
                "HOME",
                "LC_ALL",
                "XDG_RUNTIME_DIR"
            ],
            "{seen}"
        );
        assert!(seen.contains("unix:path=/run/x/bus"), "{seen}");
        assert!(seen.contains("LC_ALL=C.UTF-8\n"), "{seen}");
    }

    /// Ein `secret-tool`, das erst nach dem Bau des Speichers kommt, zählt
    /// beim nächsten Gebrauch: Der Hintergrunddienst baut ihn einmal beim
    /// Start, und ein Paket, das danach kam, braucht keinen Neustart.
    #[test]
    fn a_secret_tool_installed_after_the_start_counts_without_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        crate::system_tool::stand_ins_in(&bin);
        let search = bin.display().to_string();
        let store = KeyStore::for_system(
            &paths_with(Some(&search), dir.path()),
            StoreKind::SecretService,
        );
        assert_eq!(store.keyring_ref("llm"), None, "no secret-tool yet");

        fake_tool(&bin);
        assert_eq!(
            store.keyring_ref("llm"),
            Some(KeyRef::secret_service("llm").unwrap())
        );
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref, KeyRef::secret_service("llm").unwrap());
        assert!(stored.note.is_none(), "{:?}", stored.note);
        assert_eq!(store.lookup(&stored.key_ref).unwrap().expose(), SECRET);
    }

    /// Ein `secret-tool`, das beim Bau des Speichers zählte, wird nicht mehr
    /// gefragt, sobald es nach der Regel nicht mehr zählt, etwa weil sein
    /// Ordner inzwischen auch für andere schreibbar ist. Der Befund nennt das
    /// übergangene.
    #[test]
    fn a_secret_tool_that_no_longer_counts_is_not_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        fake_tool(&bin);
        crate::system_tool::stand_ins_in(&bin);
        let search = bin.display().to_string();
        let store = KeyStore::for_system(
            &paths_with(Some(&search), dir.path()),
            StoreKind::SecretService,
        );
        let stored = store.store(&ApiKey::new(SECRET).unwrap()).unwrap();
        assert_eq!(stored.key_ref, KeyRef::secret_service("llm").unwrap());
        let argv = bin.join("argv.log");
        let asked = fs::read_to_string(&argv).unwrap();

        crate::system_tool::stand_ins_out(&bin);
        let refused = store.lookup(&stored.key_ref).unwrap_err();
        assert!(refused.why.contains("was passed over"), "{}", refused.why);
        assert_eq!(store.keyring_ref("llm"), None);
        assert_eq!(
            fs::read_to_string(&argv).unwrap(),
            asked,
            "the program was started after it stopped counting"
        );
    }

    /// Ein `secret-tool` im Suchpfad von macOS wird nicht gefunden, also
    /// meldet ein kopierter Verweis den fremden Ort, statt es zu fragen.
    #[test]
    fn a_secret_tool_on_the_search_path_of_macos_is_never_asked() {
        let dir = tempfile::tempdir().unwrap();
        // Die Suche nennt den Ort ohne Verweise; unter macOS liegt `/var`
        // hinter einem (`/private/var`).
        let root = fs::canonicalize(dir.path()).unwrap();
        let tool = fake_tool(&root);
        crate::system_tool::stand_ins_in(&root);
        let search = root.display().to_string();
        let paths = paths_with(Some(&search), &root);
        assert_eq!(
            KeyStore::for_system(&paths, StoreKind::SecretService)
                .secret_tool()
                .ok(),
            Some(tool)
        );
        let on_macos = KeyStore::for_system(&paths, StoreKind::Keychain);
        assert!(matches!(on_macos.secret_tool(), Err(None)));
        let foreign = on_macos
            .lookup(&KeyRef::secret_service("llm").unwrap())
            .unwrap_err();
        assert!(foreign.why.contains("Linux desktop"), "{}", foreign.why);
        assert!(!root.join("argv.log").exists(), "the tool was started");
    }

    /// Ein Verweis des anderen Systems lässt sich entfernen, ohne ein
    /// Werkzeug zu starten; der eigene Schlüsselbund scheitert weiter.
    #[test]
    fn clearing_a_reference_of_the_other_system_counts_as_gone() {
        let dir = tempfile::tempdir().unwrap();
        let broken = scripted_security(dir.path(), "exit 51");
        let on_macos = keychain_in(dir.path(), Some(broken));
        on_macos
            .clear(&KeyRef::secret_service("llm").unwrap())
            .unwrap();
        assert!(on_macos.clear(&KeyRef::keychain("llm").unwrap()).is_err());

        let on_linux = store_in(dir.path(), Some(broken_tool(dir.path())));
        on_linux.clear(&KeyRef::keychain("llm").unwrap()).unwrap();
        // Die Attrappe endet bei `clear` mit 1: Der eigene Ort wird gefragt.
        assert!(
            on_linux
                .clear(&KeyRef::secret_service("llm").unwrap())
                .is_err()
        );
    }

    /// Der Befehl zum Entfernen von Hand gehört zu Ort und System.
    #[test]
    fn the_manual_clear_names_the_tool_of_this_system() {
        let dir = tempfile::tempdir().unwrap();
        let command = |text: &str| Some(FixAction::CopyCommand(text.to_owned()));
        let on_linux = store_in(dir.path(), None);
        assert_eq!(
            on_linux.manual_clear(&KeyRef::secret_service("cloud").unwrap()),
            command("secret-tool clear service humanitl account cloud")
        );
        assert_eq!(
            on_linux.manual_clear(&KeyRef::keychain("cloud").unwrap()),
            None
        );

        let on_macos = keychain_in(dir.path(), None);
        assert_eq!(
            on_macos.manual_clear(&KeyRef::keychain("cloud").unwrap()),
            command("security delete-generic-password -s humanitl -a cloud")
        );
        assert_eq!(
            on_macos.manual_clear(&KeyRef::secret_service("cloud").unwrap()),
            None
        );

        let expected = format!("rm {}", shell_path(&on_macos.file_path("cloud")));
        assert_eq!(
            on_macos.manual_clear(&KeyRef::file("cloud").unwrap()),
            command(&expected)
        );
    }

    /// `with_secret_tool(None)` heißt für die Tests: gar kein Schlüsselbund,
    /// auch dort, wo der Speicher sonst den von macOS nähme.
    #[test]
    fn no_secret_tool_means_no_keyring_on_every_system() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_with(Some("/usr/bin"), dir.path());
        let store = KeyStore::for_system(&paths, StoreKind::Keychain).with_secret_tool(None);
        assert_eq!(store.system, StoreKind::SecretService);
        assert!(store.keychain_tool.is_none());
    }

    /// HUM-523: Der Schlüssel der verschlüsselten Zugangsdateien liegt nur im
    /// Schlüsselbund. Ohne Schlüsselbund wird nichts abgelegt und keine Datei
    /// angelegt; ein fehlender Eintrag ist `None`, ein Schlüsselbund, der
    /// nicht antwortet, ein Fehler.
    #[test]
    fn the_keyring_only_way_never_writes_the_fallback_file() {
        let dir = tempfile::tempdir().unwrap();
        let key = ApiKey::new(SECRET).unwrap();

        let keyring = store_in(dir.path(), Some(fake_tool(dir.path())));
        assert_eq!(keyring.lookup_in_keyring("agents-depot").unwrap(), None);
        let stored = keyring.store_in_keyring("agents-depot", &key).unwrap();
        assert_eq!(stored, KeyRef::secret_service("agents-depot").unwrap());
        assert_eq!(
            keyring.lookup_in_keyring("agents-depot").unwrap(),
            Some(key.clone())
        );

        let broken = store_in(dir.path(), Some(broken_tool(dir.path())));
        assert!(broken.lookup_in_keyring("agents-depot").is_err());
        assert!(broken.store_in_keyring("agents-depot", &key).is_err());

        let none = store_in(dir.path(), None);
        assert!(none.keyring_ref("agents-depot").is_none());
        let refused = none.store_in_keyring("agents-depot", &key).unwrap_err();
        assert_eq!(refused.code, CONFIG_020);
        assert!(refused.why.contains("secret-tool"), "{}", refused.why);
        assert!(none.lookup_in_keyring("agents-depot").is_err());

        assert!(
            !dir.path().join("keys").exists(),
            "no fallback file, not even its directory"
        );
    }
}
