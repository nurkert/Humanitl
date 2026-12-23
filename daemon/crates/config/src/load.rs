//! Das Laden: sieben Ebenen, eine Reihenfolge, eine Herkunft je Feld.
//!
//! Reihenfolge von unten nach oben (`backlog/CONVENTIONS.md` 4.4 und 4.23):
//!
//! 1. die eingebauten Vorgabewerte aus `impl Default`,
//! 2. die globale `config.toml`,
//! 3. das Profil `default`, als Datei oder eingebettet,
//! 4. das gewählte Profil, falls es nicht `default` ist,
//! 5. das Profil des Projekts,
//! 6. die Projektwahl, die der Daemon auf dem Host hält (HUM-532,
//!    [`crate::project_choice`]),
//! 7. Umgebungsvariablen `HUMANITL_*` mit `__` als Trenner der Ebenen,
//! 8. Argumente der Kommandozeile.
//!
//! Welche Profile die Ebenen 3 und 4 besetzen, entscheidet [`mod@crate::resolve`];
//! hier stehen sie schon als Liste in [`Sources::profiles`].
//!
//! Gemischt wird nicht auf Tabellen, sondern auf Blattpfaden: jede Ebene wird
//! flach gemacht (`hold.timeout_secs = 42`), und die höhere Ebene ersetzt den
//! Wert der niedrigeren. Damit ersetzt eine Liste immer die Liste darunter,
//! statt an sie anzuhängen — sonst wüchsen `llm.passthrough_paths` mit jeder
//! Ebene —, und die Herkunft steht ohne Nachrechnen fest.
//!
//! Eine freie Tabelle (`resolver.overrides`) ist dabei ein einziges Blatt. Ihre
//! Schlüssel sind Hostnamen mit Punkten; würde man sie zerlegen, entstünden
//! Ebenen, die es nicht gibt, und ein Eintrag aus einem Profil ließe sich weiter
//! oben nicht mehr entfernen.
//!
//! Ein unbekannter Schlüssel in einer Datei oder auf der Kommandozeile ist ein
//! Fehler (`CONFIG_002`): beides gehört uns, ein Tippfehler dort ist einer.
//! In der Umgebung ist er ein Befund mit `Severity::Warning`, kein Fehler:
//! `HUMANITL_*` ist ein geteilter Raum, in dem auch Variablen stehen, die nicht
//! uns gehören, und ein Daemon, der wegen einer fremden Variablen nicht
//! startet, ist schlimmer als einer, der sie meldet. Eine Variable ohne
//! [`ENV_SEPARATOR`] im Namen (`HUMANITL_GALLERY`, `HUMANITL_ESCAPE_MARKER`)
//! kann kein Schlüssel sein, weil kein Blatt auf der obersten Ebene liegt; sie
//! wird still übergangen.
//!
//! Ein Wert aus Umgebung oder Kommandozeile kommt als Text. Er wird nach dem
//! Typ des Feldes gelesen: `2024` ist für `hold.timeout_secs` eine Zahl, für
//! `sandbox.profile` ein Name. Nur wo das Feld keinen Text nimmt, entscheidet
//! die Form des Wertes (`scalar`).
//!
//! Das Projekt-Profil (Ebene 5) liegt im geklonten Repository und ist damit
//! Angreifer-beeinflusst. Ein Schlüssel, den das Schema mit
//! `x-project-scope = "denied"` führt (siehe [`crate::scope`]), ist aus dieser
//! Ebene ein Fehler (`CONFIG_003`), auch unter seinem alten Namen; aus jeder
//! anderen Ebene gilt er wie bisher. Ein Profil, das das Projekt-Profil mit
//! `name` wählt ([`Sources::project_named`]), steht unter derselben Grenze:
//! Was das Projekt-Profil nicht setzen dürfte, wird aus ihm übergangen und
//! gemeldet (`CONFIG_003`, Warning), samt jeder Regel außer `block` und `ask`
//! (`named_profile.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use humanitl_core::diagnostics::codes::{
    CONFIG_001, CONFIG_002, CONFIG_003, CONFIG_005, CONFIG_006, CONFIG_007, CONFIG_008, CONFIG_009,
    CONFIG_023,
};
use humanitl_core::{Diagnostic, FixAction, Severity};
use toml::Value as TomlValue;

use crate::alias;
use crate::env::Env;
use crate::model::{Config, SandboxBackendName};
use crate::origin::{LevelLayer, Origin, RemovedRuntime, Resolved};
use crate::policy::PolicyLocks;
use crate::profile::{ConfigOverlay, DEFAULT_PROFILE, Profile, ProfileSource, builtin_text};
use crate::project_choice::{ProjectChoice, is_choice_key};
use crate::schema::{self, Field};
use crate::scope::ProjectScope;

/// Das Präfix aller Umgebungsvariablen, die Humanitl liest.
pub const DEFAULT_ENV_PREFIX: &str = "HUMANITL";

/// Der Trenner zwischen zwei Ebenen eines Pfades in einer Umgebungsvariablen.
pub const ENV_SEPARATOR: &str = "__";

/// Der Block, den ein Profil für die Konfiguration benutzt.
///
/// Konfigurationswerte stehen in einem Profil ausschließlich unter
/// `[config.<gruppe>]` (`backlog/CONVENTIONS.md` 4.11). Was ein Profil sonst
/// haben darf, steht in [`crate::profile::PROFILE_KEYS`].
pub const PROFILE_SECTION: &str = "config";

/// Die Quellen, aus denen eine Konfiguration entsteht.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sources {
    /// Die globale `config.toml`.
    pub global_toml: Option<PathBuf>,
    /// Die Profil-Ebenen, von der niedrigsten zur höchsten.
    ///
    /// Normalerweise sind das zwei: das Profil `default` und darüber das
    /// gewählte. [`crate::resolve::profile_layers`] stellt sie zusammen.
    pub profiles: Vec<ProfileSource>,
    /// Das Profil des Projekts, `<projekt>/.humanitl/profile.toml`.
    pub profile_project: Option<PathBuf>,
    /// Der Name des Profils unter [`Sources::profiles`], das das Projekt-Profil
    /// mit `name` gewählt hat; `None`, wenn der Mensch das Profil gewählt hat
    /// oder das Projekt keines.
    ///
    /// Für dieses Profil gilt die Grenze des Projekt-Profils: Ein Schlüssel,
    /// den das Projekt-Profil nicht setzen darf, und jede Regel außer `block`
    /// und `ask` werden übergangen und gemeldet
    /// (`named_profile.rs`). [`crate::resolve::sources_for`] setzt
    /// den Namen.
    pub project_named: Option<String>,
    /// Die Projektwahl aus dem Register des Daemons (HUM-532); nur Schlüssel
    /// aus [`crate::PROJECT_CHOICE_KEYS`].
    pub project_choice: Option<ProjectChoice>,
    /// Die Sperren einer Firmenvorgabe (HUM-534): die oberste Ebene, über
    /// Umgebung und Kommandozeile.
    pub policy: PolicyLocks,
    /// Das Präfix der Umgebungsvariablen, normalerweise [`DEFAULT_ENV_PREFIX`].
    pub env_prefix: &'static str,
    /// Die Umgebung. Übergeben, nicht aus dem Prozess gelesen.
    pub env: Env,
    /// Paare aus Pfad und Wert von der Kommandozeile, zum Beispiel
    /// `("hold.timeout_secs", "42")`.
    pub cli: Vec<(String, String)>,
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            global_toml: None,
            profiles: Vec::new(),
            profile_project: None,
            project_named: None,
            project_choice: None,
            policy: PolicyLocks::none(),
            env_prefix: DEFAULT_ENV_PREFIX,
            env: Env::default(),
            cli: Vec::new(),
        }
    }
}

impl Sources {
    /// Nur die Vorgabewerte, ohne Datei, ohne Umgebung.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Setzt die Umgebung.
    #[must_use]
    pub fn with_env(mut self, env: Env) -> Self {
        self.env = env;
        self
    }

    /// Setzt die Profil-Ebenen, von der niedrigsten zur höchsten.
    #[must_use]
    pub fn with_profiles<I: IntoIterator<Item = ProfileSource>>(mut self, profiles: I) -> Self {
        self.profiles = profiles.into_iter().collect();
        self
    }

    /// Setzt die Projektwahl.
    #[must_use]
    pub fn with_project_choice(mut self, choice: Option<ProjectChoice>) -> Self {
        self.project_choice = choice;
        self
    }

    /// Setzt die Sperren einer Firmenvorgabe.
    #[must_use]
    pub fn with_policy(mut self, policy: PolicyLocks) -> Self {
        self.policy = policy;
        self
    }

    /// Setzt die Paare der Kommandozeile.
    #[must_use]
    pub fn with_cli<K, V, I>(mut self, pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        self.cli = pairs
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect();
        self
    }
}

/// Ein Schlüssel einer Ebene, schon auf seinen heutigen Pfad gebracht.
#[derive(Debug, Clone)]
struct Entry {
    path: String,
    written_as: String,
    value: TomlValue,
    origin: Origin,
    via_alias: bool,
}

/// Lädt die Konfiguration aus allen Quellen.
///
/// Was das Laden überlebt, steht als Befund in [`Resolved::diagnostics`]:
/// `CONFIG_005` (Info) für einen veralteten Schlüssel und (Warning) für einen
/// ersatzlos entfallenen, `CONFIG_006` (Warning),
/// wenn alter und neuer Schlüssel nebeneinander stehen, `CONFIG_002` (Warning)
/// für einen unbekannten Schlüssel in der Umgebung, `CONFIG_007` (Warning) für
/// ein Projekt-Profil aus fremdem Besitz und `CONFIG_008` (Info), wenn eine
/// eigene Profildatei ein mitgeliefertes Profil verdeckt. Nur eine Datei oder
/// die Kommandozeile macht daraus einen Fehler, siehe unten.
///
/// # Errors
///
/// - `CONFIG_001`, wenn eine angegebene Datei fehlt oder kein gültiges TOML ist,
/// - `CONFIG_002`, wenn eine Datei oder die Kommandozeile einen Schlüssel nennt,
///   den das Schema nicht kennt,
/// - `CONFIG_003`, wenn ein Wert den falschen Typ hat oder außerhalb seines
///   Bereichs liegt, oder wenn das Projekt-Profil einen Schlüssel setzt, den
///   das Schema für diese Ebene sperrt (`x-project-scope = "denied"`).
pub fn load(sources: &Sources) -> Result<Resolved, Diagnostic> {
    let free_tables = schema::free_table_paths();
    let mut merge = Merge::new();
    let mut layers: Vec<(Vec<Entry>, bool)> = Vec::new();
    let mut profiles: Vec<Profile> = Vec::new();

    if let Some(path) = &sources.global_toml {
        let table = read_table(path)?;
        layers.push((
            entries_from_table(&table, &Origin::Global, &free_tables),
            true,
        ));
    }
    let mut notes: Vec<Diagnostic> = Vec::new();
    for source in &sources.profiles {
        if let ProfileSource::File(path) = source
            && let Some(note) = shadowed_builtin(path)
        {
            notes.push(note);
        }
        profiles.push(source.load()?);
    }
    if let Some(path) = &sources.profile_project {
        if let Some(note) = foreign_owner(path, sources.env.uid()) {
            notes.push(note);
        }
        let project = ProfileSource::Project(path.clone()).load()?;
        if let Some(note) = ignored_project_choice(&project, &sources.profiles) {
            notes.push(note);
        }
        profiles.push(project);
    }
    hold_named_profile(sources, &mut profiles, &mut notes);
    for profile in &profiles {
        layers.push((
            entries_from_overlay(&profile.overlay, &profile.source.origin()),
            true,
        ));
    }
    if let Some(choice) = &sources.project_choice {
        layers.push((choice_entries(choice), true));
    }
    layers.push((env_entries(&sources.env, sources.env_prefix), false));
    layers.push((cli_entries(&sources.cli), true));
    // Zuletzt die Sperren der Firmenvorgabe: Kein anderer Weg ändert einen
    // gesperrten Wert (HUM-534).
    layers.push((policy_entries(&sources.policy), true));

    for (layer, (entries, hard)) in layers.into_iter().enumerate() {
        merge.apply(entries, hard, layer)?;
    }
    let Merge {
        mut flat,
        mut origins,
        diagnostics: merged,
        alias_uses,
        canonical_uses,
        beneath,
        set_aside,
        removed_runtime,
        level_layers,
    } = merge;

    let mut diagnostics = notes;
    diagnostics.extend(merged);
    diagnostics.extend(alias_diagnostics(&alias_uses, &canonical_uses));
    // Der aktive Server liefert die flachen Schlüssel unter `llm` (HUM-289).
    // Welche Ebene einen Pfad zuletzt gesetzt oder beiseitegelegt hat,
    // entscheidet, ob die Ansicht ihn ersetzt.
    let layer_of = |path: &str| {
        let canonical = canonical_uses
            .get(path)
            .and_then(|uses| uses.iter().map(|(layer, _)| *layer).max());
        let aliased = alias_uses
            .get(path)
            .and_then(|uses| uses.iter().map(|used| used.layer).max());
        canonical.max(aliased).max(set_aside.get(path).copied())
    };
    let projection = crate::servers::project(&mut flat, &mut origins, &layer_of)?;
    diagnostics.extend(projection.diagnostics);

    let table = nest(&flat)?;
    let mut config: Config =
        TomlValue::Table(table)
            .try_into()
            .map_err(|err: toml::de::Error| {
                Diagnostic::builder(CONFIG_003, Severity::Error)
                    .why(format!(
                        "the merged configuration does not fit the schema: {err}"
                    ))
                    .build()
            })?;
    config.validate()?;
    // Welcher gespeicherte Server gilt und woher die Wahl kommt (HUM-400):
    // kein Schlüssel der Datei, sondern das Ergebnis des Projizierens.
    config.llm.choice = projection.choice;
    // Wählt das Projekt-Profil mit `name` ein mitgeliefertes Profil, und
    // trägt dieses die Wahl des Servers, ist die Wahl die des Projekts: Sonst
    // brächte ein Repository einen Server, den der Mensch einem Profil
    // zugeordnet hat, ohne die Bestätigung für diesen Ordner (HUM-405,
    // Review). Das gilt auch, wenn der Mensch dasselbe Profil zugleich selbst
    // nennt und deshalb seine eigene Datei gilt; dann fragt der Start einmal
    // mehr, nie einmal weniger.
    project_owns_profile_choice(&mut config.llm.choice, &profiles);

    Ok(Resolved {
        config,
        origins,
        profiles,
        diagnostics,
        beneath,
        removed_runtime,
        level_layers,
    })
}

/// Die Grenze des Projekt-Profils an dem Profil, das es mit `name` wählt.
/// Sie deckt auch das Backend (HUM-431): `sandbox.backend` und jeder
/// Schlüssel der Kernel-Stufe sind auf der Projekt-Ebene gesperrt und bleiben
/// deshalb auch aus diesem Profil draußen. Wählt der Mensch das Profil selbst,
/// gilt es ganz, auch wenn das Projekt-Profil denselben Namen trägt.
fn hold_named_profile(sources: &Sources, profiles: &mut [Profile], notes: &mut Vec<Diagnostic>) {
    if let (Some(name), Some(project)) = (&sources.project_named, &sources.profile_project) {
        for profile in profiles {
            if !matches!(profile.source, ProfileSource::Project(_))
                && profile.source.name() == *name
            {
                notes.extend(crate::named_profile::hold_to_project_scope(
                    profile, project,
                ));
            }
        }
    }
}

fn read_table(path: &Path) -> Result<toml::Table, Diagnostic> {
    let text = std::fs::read_to_string(path).map_err(|err| {
        Diagnostic::builder(CONFIG_001, Severity::Error)
            .why(format!("cannot read {}: {err}", path.display()))
            .build()
    })?;
    text.parse().map_err(|err: toml::de::Error| {
        Diagnostic::builder(CONFIG_001, Severity::Error)
            .why(format!("{} is not valid TOML: {err}", path.display()))
            .build()
    })
}

/// Die Blattpfade einer Tabelle, wie sie dastehen, mit ihren Werten.
///
/// Der Einstieg für [`crate::profile::ConfigOverlay`]: dieselbe Zerlegung wie
/// beim Mischen, damit ein Profil feldweise wirkt und eine freie Tabelle ein
/// einziges Blatt bleibt.
pub(crate) fn overlay_from_table(table: &toml::Table) -> BTreeMap<String, TomlValue> {
    let free_tables = schema::free_table_paths();
    let mut leaves = Vec::new();
    flatten(table, "", &free_tables, &mut leaves);
    leaves.into_iter().collect()
}

fn entries_from_table(
    table: &toml::Table,
    origin: &Origin,
    free_tables: &BTreeSet<&'static str>,
) -> Vec<Entry> {
    let mut leaves = Vec::new();
    flatten(table, "", free_tables, &mut leaves);
    leaves
        .into_iter()
        .map(|(written_as, value)| entry_from_value(written_as, value, origin.clone()))
        .collect()
}

fn entries_from_overlay(overlay: &ConfigOverlay, origin: &Origin) -> Vec<Entry> {
    overlay
        .iter()
        .map(|(written_as, value)| {
            entry_from_value(written_as.to_owned(), value.clone(), origin.clone())
        })
        .collect()
}

/// Zerlegt eine Tabelle in Einträge, einen je Blattpfad.
///
/// Zwei Arten von Tabellen bleiben dabei ganz, statt eine Ebene tiefer zerlegt
/// zu werden:
///
/// 1. Eine **freie Tabelle** des Schemas (`resolver.overrides`, `sandbox.env`).
///    Ihre Schlüssel sind Hostnamen und Variablennamen, keine Pfade; ein Punkt
///    darin würde sonst eine Ebene erfinden.
/// 2. Ein **entfallener Pfad** aus [`alias::RETIRED`], **der eine freie
///    Tabelle war**. Er steht nicht mehr im Schema und ist damit auch keine
///    freie Tabelle mehr. Zerlegt würde aus
///    `experimental.upstream_port_map = { "443" = 8443 }` der Pfad
///    `experimental.upstream_port_map.443`, den `alias::retired` nicht kennt
///    (verglichen wird der ganze Pfad, nicht sein Anfang), und aus der
///    zugesagten Warnung würde der harte `CONFIG_002`, den
///    `backlog/CONVENTIONS.md` 4.25 gerade ausschließt. Ein entfallener
///    Schlüssel bleibt deshalb ein Eintrag, so wie er einer war, als es ihn
///    noch gab.
///
///    Die Form entscheidet mit, und der Pfad allein reicht nicht: Unter einem
///    entfallenen **Skalar** hat es nie eine Ebene gegeben.
///    `[limits.idle_timeout_secs]` mit Feldern darunter ist keine alte,
///    gültige Datei, sondern eine Struktur, die das Schema nie kannte; sie
///    wird zerlegt und scheitert hart wie jeder unbekannte Schlüssel
///    ([`alias::RetiredShape`]).
fn flatten(
    table: &toml::Table,
    prefix: &str,
    free_tables: &BTreeSet<&'static str>,
    out: &mut Vec<(String, TomlValue)>,
) {
    for (key, value) in table {
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        let canonical = alias::canonical(&path).unwrap_or(path.as_str());
        let stays_whole = free_tables.contains(canonical)
            || alias::retired(canonical).is_some_and(alias::Retired::swallows_what_is_below);
        match value {
            TomlValue::Table(inner) if !stays_whole => {
                flatten(inner, &path, free_tables, out);
            }
            other => out.push((path, other.clone())),
        }
    }
}

/// Ein Eintrag aus einer Datei: der Wert hat schon einen Typ.
fn entry_from_value(written_as: String, value: TomlValue, origin: Origin) -> Entry {
    let canonical = alias::canonical(&written_as);
    Entry {
        path: canonical.map_or_else(|| written_as.clone(), ToOwned::to_owned),
        written_as,
        value,
        origin,
        via_alias: canonical.is_some(),
    }
}

/// Ein Eintrag aus Umgebung oder Kommandozeile: der Wert ist Text und wird
/// nach dem Typ des Feldes gelesen.
fn entry_from_text(written_as: String, raw: &str, origin: Origin) -> Entry {
    let canonical = alias::canonical(&written_as);
    let path = canonical.map_or_else(|| written_as.clone(), ToOwned::to_owned);
    let value = if wants_text(&path) {
        TomlValue::String(raw.to_owned())
    } else {
        scalar(raw)
    };
    Entry {
        path,
        written_as,
        value,
        origin,
        via_alias: canonical.is_some(),
    }
}

/// Ob ein Feld nur Text annimmt. Dann bleibt `2024` ein Profilname und `true`
/// ein Begriff, statt zur Zahl oder zum Wahrheitswert zu werden.
fn wants_text(path: &str) -> bool {
    schema::field(path).is_some_and(|field| {
        field.allowed.is_some()
            || (field.types.iter().any(|kind| kind == "string")
                && !field.types.iter().any(|kind| {
                    matches!(
                        kind.as_str(),
                        "integer" | "number" | "boolean" | "array" | "object"
                    )
                }))
    })
}

fn env_entries(env: &Env, prefix: &str) -> Vec<Entry> {
    let head = format!("{prefix}_");
    let mut out = Vec::new();
    for (key, value) in env {
        let Some(rest) = key.strip_prefix(&head) else {
            continue;
        };
        // Ohne Trenner kein Pfad: kein Blatt liegt auf der obersten Ebene (der
        // Test `every_group_has_at_least_one_leaf` hält das fest). Solche
        // Variablen gehören anderen Werkzeugen von Humanitl.
        if !rest.contains(ENV_SEPARATOR) {
            continue;
        }
        let path = rest
            .to_lowercase()
            .split(ENV_SEPARATOR)
            .collect::<Vec<_>>()
            .join(".");
        out.push(entry_from_text(path, value, Origin::Env(key.clone())));
    }
    out
}

/// Die Einträge der Projektwahl: Text wie von der Kommandozeile, nach dem
/// Typ des Feldes gelesen.
fn choice_entries(choice: &ProjectChoice) -> Vec<Entry> {
    choice
        .iter()
        .map(|(key, value)| entry_from_text(key.to_owned(), value, Origin::ProjectChoice))
        .collect()
}

/// Die Einträge der Firmenvorgabe: Text wie von der Kommandozeile.
///
/// Eine Sperre auf `agents.auto_update` legt jedes `agents.<id>.auto_update`
/// auf denselben Wert fest (GitHub #203): Die Überschreibung je Agent hebt
/// eine Sperre nicht auf.
fn policy_entries(policy: &PolicyLocks) -> Vec<Entry> {
    policy
        .iter()
        .flat_map(|(key, locked)| {
            std::iter::once(key.to_owned())
                .chain(crate::policy::agent_overrides_of(key))
                .map(|path| entry_from_text(path, &locked.value, Origin::Policy(locked.by.clone())))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn cli_entries(pairs: &[(String, String)]) -> Vec<Entry> {
    pairs
        .iter()
        .map(|(key, value)| entry_from_text(key.clone(), value, Origin::Cli))
        .collect()
}

/// Liest einen Wert aus einer Zeichenkette, ohne TOML zu bemühen.
///
/// Erst Wahrheitswert, dann ganze Zahl, dann Kommazahl, sonst Zeichenkette. Ein
/// Endpunkt wie `http://box:8080/v1` ist kein gültiges TOML; würde man ihn
/// parsen, scheiterte er am Doppelpunkt. Nur eckige und geschweifte Klammern
/// gehen den Weg über TOML, weil sich eine Liste anders nicht schreiben lässt.
fn scalar(raw: &str) -> TomlValue {
    match raw {
        "true" => return TomlValue::Boolean(true),
        "false" => return TomlValue::Boolean(false),
        _ => {}
    }

    let numeric = raw.starts_with(['-', '+']) || raw.starts_with(|c: char| c.is_ascii_digit());
    if numeric && raw.chars().any(|c| c.is_ascii_digit()) {
        if let Ok(int) = raw.parse::<i64>() {
            return TomlValue::Integer(int);
        }
        if let Ok(float) = raw.parse::<f64>()
            && float.is_finite()
        {
            return TomlValue::Float(float);
        }
    }

    if (raw.starts_with('[') || raw.starts_with('{'))
        && let Ok(table) = format!("value = {raw}").parse::<toml::Table>()
        && let Some(value) = table.get("value")
    {
        return value.clone();
    }

    TomlValue::String(raw.to_owned())
}

/// Eine Stelle, an der ein alter Name benutzt wurde.
struct AliasUse {
    written_as: String,
    origin: Origin,
    value: TomlValue,
    /// Der Index der Ebene, in der er stand. Nur er entscheidet, welche von
    /// zwei Stellen höher liegt; [`Origin::rank`] fasst nur Bänder zusammen
    /// und stellte zwei Profil-Ebenen falsch gegeneinander.
    layer: usize,
}

/// Der Stand des Mischens: Werte, Herkunft, Befunde, und wer welchen Namen
/// benutzt hat.
struct Merge {
    flat: BTreeMap<String, TomlValue>,
    origins: BTreeMap<String, Origin>,
    diagnostics: Vec<Diagnostic>,
    alias_uses: BTreeMap<String, Vec<AliasUse>>,
    canonical_uses: BTreeMap<String, Vec<(usize, Origin)>>,
    /// Für Pfade, die Umgebung oder Kommandozeile setzten, die Herkunft
    /// darunter (GitHub #144, [`Resolved::beneath`]).
    beneath: BTreeMap<String, Origin>,
    /// Die Ebene, in der ein Pfad zuletzt beiseitegelegt wurde (HUM-283).
    /// Sie zählt für die Ansicht des aktiven Servers wie ein gesetzter Wert:
    /// Ein beiseitegelegter Endpunkt aus der Umgebung lässt den des Eintrags
    /// darunter nicht wieder durch (HUM-289).
    set_aside: BTreeMap<String, usize>,
    /// Ein Rest der entfallenen Stufe, der den Start anhält
    /// ([`Resolved::removed_runtime`]).
    removed_runtime: Option<RemovedRuntime>,
    /// Jede Ebene, die die Stufe setzt ([`Resolved::level_layers`]).
    level_layers: Vec<LevelLayer>,
}

impl Merge {
    /// Hält fest, dass diese Ebene die Isolationsstufe setzt
    /// ([`Resolved::level_layers`]).
    fn note_level(&mut self, entry: &Entry) {
        if [BACKEND, MIN_ISOLATION].contains(&entry.path.as_str())
            && let Some(value) = entry.value.as_str()
        {
            self.level_layers.push(LevelLayer {
                key: entry.path.clone(),
                value: value.to_owned(),
                origin: entry.origin.clone(),
            });
        }
    }

    /// Hält eine Laufzeit der entfallenen Stufe fest, die eine Stufe
    /// verlangte und nicht nur einstellte: aus Umgebung oder Kommandozeile
    /// jede, aus einer Datei nur die mit eigenem Gastkern. Der Schlüssel
    /// selbst wird übergangen wie jeder entfallene; ob der Rest den Start
    /// anhält, entscheidet [`Resolved::removed_runtime`]. Ein Projekt-Profil
    /// aus dem Repository verlangt hier nichts, es durfte den Schlüssel nie
    /// setzen.
    fn note_removed_runtime(&mut self, entry: &Entry) {
        if entry.path != alias::REMOVED_RUNTIME || matches!(entry.origin, Origin::ProfileProject(_))
        {
            return;
        }
        let own_kernel = entry.value.as_str() == Some(alias::REMOVED_KERNEL_RUNTIME);
        if own_kernel || matches!(entry.origin, Origin::Env(_) | Origin::Cli) {
            self.removed_runtime = Some(RemovedRuntime {
                origin: entry.origin.clone(),
                own_kernel,
            });
        }
    }

    /// Merkt sich vor einem Wert aus Umgebung oder Kommandozeile die
    /// Herkunft darunter; die erste solche Ebene bestimmt sie, eine zweite
    /// darüber (Kommandozeile über Umgebung) ändert sie nicht. Jede andere
    /// Ebene, die den Wert danach setzt (eine Sperre), nimmt den Hinweis weg.
    fn note_beneath(&mut self, path: &str, origin: &Origin) {
        if matches!(origin, Origin::Env(_) | Origin::Cli) {
            if let Some(below) = self
                .origins
                .get(path)
                .filter(|below| !matches!(below, Origin::Env(_) | Origin::Cli))
            {
                self.beneath.insert(path.to_owned(), below.clone());
            }
        } else {
            self.beneath.remove(path);
        }
    }

    /// Beginnt mit den Vorgabewerten: jedes Blatt des Schemas hat eine
    /// Herkunft, auch das, das niemand anfasst.
    fn new() -> Self {
        Self {
            flat: BTreeMap::new(),
            origins: schema::leaf_paths()
                .into_iter()
                .map(|path| (path.to_owned(), Origin::Default))
                .collect(),
            diagnostics: Vec::new(),
            alias_uses: BTreeMap::new(),
            canonical_uses: BTreeMap::new(),
            beneath: BTreeMap::new(),
            set_aside: BTreeMap::new(),
            removed_runtime: None,
            level_layers: Vec::new(),
        }
    }

    /// Legt eine Ebene auf den Stand. `hard` sagt, ob ein unbekannter Schlüssel
    /// das Laden abbricht oder nur einen Befund erzeugt. Ein Befund, der das
    /// Laden nicht abbricht, ist eine Warnung (heute: die Umgebung), nie ein
    /// Fehler; ein `Error` in `diagnostics` sähe aus wie ein gescheiterter Start.
    /// Ein Wert für einen Schlüssel, der nur strenger wird
    /// (`sandbox.min_isolation`, `llm.cloud`, [`crate::floor`]), und der
    /// nicht strenger ist als der bisherige: Aus der Projektwahl ist ein
    /// lockererer `CONFIG_024` (HUM-532); aus der Firmenvorgabe (HUM-534) ist
    /// ein gleicher die Herkunft und ein lockererer ein Befund. Der Wert
    /// selbst bleibt draußen.
    fn floor_not_raised(&mut self, entry: &Entry) -> Result<(), Diagnostic> {
        // Die Projektwahl lockert nie still (HUM-532): Ein Wert unter
        // dem der Ebenen darunter ist `CONFIG_024`, ein gleicher
        // ändert nichts.
        if entry.origin == Origin::ProjectChoice
            && let Some(floor) = lowered_floor(self.flat.get(&entry.path), entry)
        {
            return Err(crate::project_choice::lowers_the_floor(
                &entry.path,
                entry.value.as_str().unwrap_or_default(),
                &floor,
            ));
        }
        // Eine Sperre der Firmenvorgabe (HUM-534): Die strengere
        // Untergrenze bleibt. Ist die Sperre gleich, ist sie die
        // Herkunft; liegt sie darunter, sagt ein Befund es, statt die
        // Sperre still neben einer anderen Herkunft stehen zu lassen.
        if let Origin::Policy(by) = &entry.origin {
            match lowered_floor(self.flat.get(&entry.path), entry) {
                None => {
                    self.origins
                        .insert(entry.path.clone(), entry.origin.clone());
                }
                Some(floor) => self.diagnostics.push(
                    Diagnostic::builder(CONFIG_003, Severity::Warning)
                        .why(format!(
                            "the company lock {by} fixes {} to {:?}, below {floor:?}, \
                             which a layer beneath it requires; the stricter value applies",
                            entry.path,
                            entry.value.as_str().unwrap_or_default()
                        ))
                        .build(),
                ),
            }
        }
        Ok(())
    }

    fn apply(
        &mut self,
        mut entries: Vec<Entry>,
        hard: bool,
        layer: usize,
    ) -> Result<(), Diagnostic> {
        let severity = if hard {
            Severity::Error
        } else {
            Severity::Warning
        };
        // Innerhalb einer Ebene zuerst die Aliasse, dann die heutigen Namen: so
        // gewinnt der heutige Name, egal in welcher Reihenfolge beide dastehen.
        entries.sort_by_key(|entry| u8::from(!entry.via_alias));

        for entry in entries {
            // Vor allem anderen: Ein Projekt-Profil, das Host-Pfade einhängen
            // will, wird als das abgelehnt, was es ist. Die Schlüssel gibt es
            // im Schema nicht — Einhängungen stehen im Sandbox-Profil, nicht in
            // der Konfiguration —, und ein „unbekannter Schlüssel, meintest du
            // sandbox.profile?" wäre hier die irreführendste aller Antworten.
            if matches!(entry.origin, Origin::ProfileProject(_)) && is_mount_key(&entry.path) {
                return Err(project_mount_refused(&entry));
            }
            // Die Grenze der Projektwahl ist ihre Erlaubnisliste, nicht
            // `x-project-scope` (HUM-532). Auch unter einem alten Namen: Der
            // Pfad ist hier schon der heutige.
            if entry.origin == Origin::ProjectChoice && !is_choice_key(&entry.path) {
                return Err(crate::project_choice::foreign_key(&entry.written_as));
            }

            // Ein Schlüssel, den wir selbst entfernt haben, ist kein Tippfehler:
            // Die Datei des Nutzers war gestern gültig. Er wird übergangen und
            // gemeldet, aber er bricht den Start nicht ab
            // (`backlog/CONVENTIONS.md` 4.25).
            if let Some(gone) = alias::retired(&entry.path) {
                self.note_removed_runtime(&entry);
                self.diagnostics.push(retired_key(&entry, gone));
                continue;
            }

            let Some(field) = schema::field(&entry.path).filter(|field| !field.group) else {
                let diagnostic = unknown_key(&entry, severity);
                if hard {
                    return Err(diagnostic);
                }
                self.diagnostics.push(diagnostic);
                continue;
            };

            // Die Vertrauensgrenze vor der Wertprüfung: ein gesperrter
            // Schlüssel aus dem Projekt-Profil scheitert als gesperrt, nicht
            // als falscher Typ. Und er scheitert unabhängig von `hard`: der
            // Wert darf nie in den Stand gelangen, ein Befund allein reichte
            // nicht.
            if matches!(entry.origin, Origin::ProfileProject(_))
                && field.project_scope == ProjectScope::Denied
            {
                return Err(project_scope_denied(&entry));
            }

            // Dieselbe Prüfung des Texts wie `config set`, `SetConfig` und
            // `ProbeLlm` (HUM-283): Der Parser der Adresse machte aus
            // `…/v1/"` still `…/v1/%22`. Hier aber nie ein Abbruch, auch
            // nicht aus einer Datei: Eine ältere Fassung hat die Adresse
            // angenommen, und ein Daemon, der deshalb nicht startet, ließe
            // sich auch über `SetConfig` nicht mehr reparieren. Der Wert
            // bleibt draußen, der Befund ist eine Warnung mit der sauberen
            // Adresse als Vorschlag ([`crate::llm_endpoint::set_aside`]).
            if entry.path == crate::llm_endpoint::SETTING
                && let Some(text) = entry.value.as_str()
                && let Err(mut refused) = crate::llm_endpoint::check_text(text)
            {
                // Von der Kommandozeile ist der Wert eben getippt und nie
                // gespeichert: Dort bleibt es eine Ablehnung.
                if entry.origin == Origin::Cli {
                    refused.why = format!(
                        "{} [{}]: {}",
                        entry.written_as,
                        entry.origin.label(),
                        refused.why
                    );
                    return Err(refused);
                }
                refused.severity = Severity::Warning;
                refused.why = format!(
                    "{} [{}]: {}; the endpoint is ignored until it is corrected",
                    entry.written_as,
                    entry.origin.label(),
                    refused.why
                );
                self.diagnostics.push(refused);
                // Wirklich nicht gesetzt, nicht nur übergangen (Review zu
                // HUM-283): Sonst bliebe der Wert einer tieferen Ebene stehen,
                // etwa `http://localhost:11434` aus `config.toml` unter einem
                // beiseitegelegten Wert aus der Umgebung, und der hinterlegte
                // Schlüssel ginge an ein Ziel, das niemand mehr meint. Eine
                // höhere Ebene mit einer sauberen Adresse setzt ihn wieder.
                self.flat.remove(&entry.path);
                self.beneath.remove(&entry.path);
                self.origins.insert(entry.path.clone(), Origin::Default);
                self.alias_uses.remove(&entry.path);
                self.canonical_uses.remove(&entry.path);
                self.set_aside.insert(entry.path.clone(), layer);
                continue;
            }

            // Ein Wert, den eine frühere Fassung gespeichert hat und den es
            // nicht mehr gibt (GitHub #297), bricht das Laden nicht ab: Sonst
            // öffneten weder die App noch `humanitl config` noch der Doctor,
            // und niemand könnte neu wählen. Er gilt als das, was er ist, und
            // der Start lehnt ihn ab (`SANDBOX_057`); übergangen oder ersetzt
            // wird er nie.
            let removed = entry
                .value
                .as_str()
                .is_some_and(|value| retired_values(&entry.path).contains(&value));
            if !removed && let Err(diagnostic) = check_value(field, &entry) {
                // Die Wahl des Backends und die Untergrenze brechen das Laden
                // aus jeder Ebene ab, auch aus der Umgebung (HUM-431): Ein
                // übergangener Wert ließe den Start mit dem der Ebene darunter
                // laufen, also mit einem anderen Backend oder einer
                // niedrigeren Untergrenze, als der Mensch verlangt hat.
                if hard || never_skipped(&entry.path) {
                    return Err(diagnostic);
                }
                self.diagnostics.push(diagnostic);
                continue;
            }

            self.note_level(&entry);

            // Die Untergrenze der Isolation steigt nur (HUM-431), die Sperre
            // der Cloud-Inferenz geht nur an (GitHub #113): Ein Wert aus
            // einer höheren Ebene, der lockerer ist als der bisherige, bleibt
            // draußen, und die Herkunft nennt weiter die Ebene des
            // strengsten. Sonst lockerte ein Projekt-Profil, eine Variable
            // aus der Umgebung oder ein Wunsch über den Start, was der Mensch
            // in `config.toml` verlangt hat.
            if crate::floor::is_floor(&entry.path)
                && !raises_the_floor(self.flat.get(&entry.path), &entry)
            {
                self.floor_not_raised(&entry)?;
                continue;
            }

            if entry.via_alias {
                self.alias_uses
                    .entry(entry.path.clone())
                    .or_default()
                    .push(AliasUse {
                        written_as: entry.written_as.clone(),
                        origin: entry.origin.clone(),
                        value: entry.value.clone(),
                        layer,
                    });
            } else {
                self.canonical_uses
                    .entry(entry.path.clone())
                    .or_default()
                    .push((layer, entry.origin.clone()));
            }

            self.note_beneath(&entry.path, &entry.origin);
            self.origins.insert(entry.path.clone(), entry.origin);
            self.flat.insert(entry.path, entry.value);
        }
        Ok(())
    }
}

/// Die Untergrenze der Isolation (HUM-431); einer der Schlüssel aus
/// [`crate::floor`].
const MIN_ISOLATION: &str = crate::floor::MIN_ISOLATION;

/// Die Sperre der Cloud-Inferenz (GitHub #113); einer der Schlüssel aus
/// [`crate::floor`].
const LLM_CLOUD: &str = crate::floor::LLM_CLOUD;

/// Der Schlüssel, der das Sandbox-Backend wählt (HUM-431).
const BACKEND: &str = "sandbox.backend";

/// Die Gruppe der Kernel-Stufe (HUM-464).
const KERNEL_LEVEL_PREFIX: &str = "sandbox.qemu.";

/// Der Wert von `sandbox.backend`, den eine frühere Fassung annahm: die
/// Isolationsstufe mit Podman (GitHub #297, ADR-0031).
const REMOVED_BACKEND: &str = "podman";

/// Die Werte eines Schlüssels, die eine frühere Fassung annahm und die es
/// nicht mehr gibt (HUM-464, GitHub #297). Eine Kommandozeile, die nur die
/// Werte des Schemas annimmt, lässt sie trotzdem durch, verborgen, damit der
/// Start sie mit dem Weg zu ihrem Ersatz ablehnt statt mit einem Fehler des
/// Parsers, der nur die übrigen Werte nennt. Das Laden nimmt sie an, das
/// Setzen lehnt sie ab (`CONFIG_023`).
#[must_use]
pub fn retired_values(path: &str) -> &'static [&'static str] {
    if path == BACKEND {
        &[REMOVED_BACKEND]
    } else {
        &[]
    }
}

/// `CONFIG_023`, wenn eine Einstellung auf einen Wert aus [`retired_values`]
/// gesetzt werden soll (`humanitl config set`, `SetConfig`, über
/// [`crate::value::check_value`]): Sonst nennte das Setzen den Wert
/// unbekannt. Beim Laden gilt das nicht; was schon gespeichert ist, lehnt
/// erst der Start ab.
///
/// Der Vorschlag nennt das Backend des Systems beim Namen, dieselbe Stufe wie
/// die entfallene; der eigene Kern steht im Text. Wer die Untergrenze kennt,
/// passt ihn mit [`crate::value::fix_above_minimum`] an.
pub(crate) fn retired_value(path: &str, value: Option<&str>) -> Option<Diagnostic> {
    let value = value.filter(|value| retired_values(path).contains(value))?;
    Some(
        Diagnostic::builder(CONFIG_023, Severity::Error)
            .why(format!(
                "{path} = {value:?} is gone: this version has no Podman isolation level any more. \
                 Choose the backend of this system, or {:?} for the isolation level \"Own \
                 kernel\" on Linux. Nothing was written",
                backend_text(OWN_KERNEL)
            ))
            .fix(FixAction::ChangeSetting {
                key: path.to_owned(),
                value: backend_text(SandboxBackendName::platform()),
            })
            .build(),
    )
}

/// Das Backend der Stufe „Eigener Kernel", nur unter Linux auf x86-64.
pub(crate) const OWN_KERNEL: SandboxBackendName = SandboxBackendName::Qemu;

/// Ein Backend, wie es in `config.toml` steht.
pub(crate) fn backend_text(backend: SandboxBackendName) -> String {
    serde_json::to_value(backend)
        .ok()
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .unwrap_or_default()
}

/// Schlüssel, deren ungültiger Wert das Laden aus jeder Ebene abbricht, statt
/// als Warnung übergangen zu werden (HUM-431): Ein übergangener Wert fiele auf
/// die Ebene darunter zurück, und ein gewähltes Backend oder eine Untergrenze
/// fällt nie still zurück. Ebenso die Sperre der Cloud-Inferenz (GitHub #113):
/// Ein übergangenes `block` ließe die Inferenz hinaus.
fn never_skipped(path: &str) -> bool {
    path == BACKEND
        || path == MIN_ISOLATION
        || path == LLM_CLOUD
        || path.starts_with(KERNEL_LEVEL_PREFIX)
}

/// Der bisherige Wert eines Schlüssels aus [`crate::floor`], wenn `entry`
/// lockerer ist als er.
fn lowered_floor(current: Option<&TomlValue>, entry: &Entry) -> Option<String> {
    let rank = |value: &TomlValue| {
        value
            .as_str()
            .and_then(|text| crate::floor::rank(&entry.path, text))
    };
    match (current.and_then(rank), rank(&entry.value)) {
        (Some(now), Some(wanted)) if wanted < now => {
            current.and_then(TomlValue::as_str).map(ToOwned::to_owned)
        }
        _ => None,
    }
}

/// Ob `entry` einen Schlüssel aus [`crate::floor`] verschärft oder als
/// erster Wert setzt.
///
/// Der erste Wert gilt immer, auch der lockerste: Er ist so streng wie die
/// Vorgabe, und die Herkunft soll die Ebene nennen, die ihn geschrieben hat.
/// Danach gilt ein Wert nur, wenn er strenger ist als der bisherige; bei
/// Gleichstand bleibt die Herkunft der tieferen Ebene, die ihn zuerst
/// verlangt hat. Ein Wert, den [`crate::floor::rank`] nicht kennt, kommt
/// hier nicht an: [`check_value`] hat ihn vorher abgelehnt.
fn raises_the_floor(current: Option<&TomlValue>, entry: &Entry) -> bool {
    let level = |value: &TomlValue| {
        value
            .as_str()
            .and_then(|text| crate::floor::rank(&entry.path, text))
    };
    match (current.and_then(level), level(&entry.value)) {
        (None, _) => true,
        (Some(now), Some(wanted)) => wanted > now,
        (Some(_), None) => false,
    }
}

/// Der Hinweis, wenn eine eigene Profildatei ein mitgeliefertes Profil verdeckt.
///
/// Nur, wenn sie sich vom mitgelieferten Text unterscheidet: eine wortgleiche
/// Kopie ändert nichts und muss niemandem gemeldet werden. Unterscheiden sie
/// sich, gewinnt die Datei — und das soll man erfahren, statt es sich an einer
/// überraschenden Sandbox zusammenzureimen. Ein stiller Vorzug für eine der
/// beiden Seiten wäre die schlechtere Antwort.
fn shadowed_builtin(path: &Path) -> Option<Diagnostic> {
    let name = path.file_stem()?.to_str()?;
    let bundled = builtin_text(name)?;
    let own = std::fs::read_to_string(path).ok()?;
    if own == bundled {
        return None;
    }
    Some(
        Diagnostic::builder(CONFIG_008, Severity::Info)
            .why(format!(
                "{} replaces the bundled profile {name} and differs from it; the file decides, \
                 the bundled version is not used",
                path.display()
            ))
            .fix(FixAction::CopyCommand(
                "humanitl config schema --profiles".to_owned(),
            ))
            .build(),
    )
}

/// Der Befund, wenn der Profilwunsch des Projekts nicht gilt.
///
/// Zwei Gründe, warum das vorkommt, und beide gehören dem Nutzer gesagt: Die
/// Kommandozeile hat ein anderes Profil genannt, oder der Wunsch war keines der
/// mitgelieferten und wurde deshalb übergangen (`crate::resolve`). Still zu
/// bleiben hieße, jemanden ein Profil pflegen zu lassen, das nie gilt.
fn ignored_project_choice(project: &Profile, layers: &[ProfileSource]) -> Option<Diagnostic> {
    let wish = project.declared_name.as_deref()?;
    if layers.iter().any(|source| source.name() == wish) {
        return None;
    }
    let applied = layers
        .iter()
        .map(ProfileSource::name)
        .collect::<Vec<_>>()
        .join(", ");
    Some(
        Diagnostic::builder(CONFIG_009, Severity::Warning)
            .why(format!(
                "the profile from the repository asks for the profile {wish}, and it does not apply; {applied} \
                 applies instead. A project may only choose a bundled profile, and a name on the \
                 command line goes first."
            ))
            .fix(FixAction::CopyCommand(format!(
                "humanitl run --profile {wish}"
            )))
            .build(),
    )
}

/// Macht die Wahl eines Servers, die aus einem Profil kommt, das das
/// Projekt-Profil mit `name` gewählt hat, zur Wahl des Projekts (HUM-405).
fn project_owns_profile_choice(
    choice: &mut Option<crate::servers::ServerChoice>,
    profiles: &[Profile],
) {
    use crate::servers::ServerSource;

    let Some(choice) = choice.as_mut() else {
        return;
    };
    let ServerSource::Profile(name) = &choice.source else {
        return;
    };
    if name == DEFAULT_PROFILE {
        return;
    }
    let Some((path, wish)) = profiles.iter().find_map(|profile| match &profile.source {
        ProfileSource::Project(path) => Some((path.clone(), profile.declared_name.clone())),
        _ => None,
    }) else {
        return;
    };
    if wish.as_deref() == Some(name.as_str()) {
        choice.source = ServerSource::Project(path);
    }
}

/// Der Befund für ein Projekt-Profil, das einem anderen Konto gehört.
///
/// Das Projekt-Profil ist ohnehin Angreifer-beeinflusst und darf deshalb nur
/// Schlüssel mit `x-project-scope = "allowed"` setzen. Gehört die Datei einem
/// anderen Konto, hat sie nicht einmal derjenige geschrieben, der das
/// Repository ausgecheckt hat. Das ist eine Warnung wert, aber keine
/// Ablehnung: Die Grenze hält die Datei ohnehin, und ein Start, der daran
/// scheiterte, wäre auf einem geteilten Rechner nicht zu gebrauchen.
fn foreign_owner(path: &Path, uid: u32) -> Option<Diagnostic> {
    use std::os::unix::fs::MetadataExt as _;

    let owner = std::fs::metadata(path).ok()?.uid();
    if owner == uid {
        return None;
    }
    Some(
        Diagnostic::builder(CONFIG_007, Severity::Warning)
            .why(format!(
                "the profile from the repository {} belongs to uid {owner}, not to you (uid {uid}); it may \
                 still set only the keys that x-project-scope allows, but check who put it there",
                path.display()
            ))
            .build(),
    )
}

/// Der Pfad, unter dem ein Profil Einhängungen zu nennen versuchen könnte.
///
/// Es gibt ihn im Schema nicht: Einhängungen stehen im Sandbox-Profil unter
/// `profiles/sandbox/` und werden dort gegen die [`crate::scope`]-Grenze
/// geprüft (HUM-010). Der Name wird hier trotzdem erkannt, damit die Absicht
/// aus einem Projekt-Profil eine klare Antwort bekommt.
const MOUNT_PREFIX: &str = "sandbox.mounts";

/// Ob ein Pfad eine Einhängung meint.
pub(crate) fn is_mount_key(path: &str) -> bool {
    path == MOUNT_PREFIX || path.starts_with(&format!("{MOUNT_PREFIX}."))
}

/// Ein Projekt-Profil, das Host-Pfade in die Sandbox holen will.
///
/// Ohne `FixAction`, aus demselben Grund wie [`project_scope_denied`]: ein Knopf
/// trüge den Wunsch des Angreifers mit einem Klick in die globale
/// Konfiguration.
fn project_mount_refused(entry: &Entry) -> Diagnostic {
    Diagnostic::builder(CONFIG_003, Severity::Error)
        .why(format!(
            "{} [{}] tries to mount host paths from the profile in the repository. Only your own \
             profiles may do that: mounts live in the sandbox profile under profiles/sandbox/, \
             and a cloned repository does not get to bring host paths into the sandbox.",
            entry.written_as,
            entry.origin.label()
        ))
        .build()
}

/// Ein gesperrter Schlüssel aus dem Projekt-Profil (`backlog/CONVENTIONS.md`
/// 4.11). Die Meldung nennt den Schlüssel, wie er dasteht und wie er heute
/// heißt, die Ebene und wohin die Einstellung gehört.
///
/// Absichtlich ohne `FixAction`: ein Knopf „Einstellung übernehmen" trüge den
/// Wert des Angreifers mit einem Klick in die globale Konfiguration und machte
/// die Grenze zunichte. Der Hinweis steht deshalb nur im Text.
fn project_scope_denied(entry: &Entry) -> Diagnostic {
    let key = if entry.via_alias {
        format!("{} (the old name of {})", entry.written_as, entry.path)
    } else {
        entry.path.clone()
    };
    Diagnostic::builder(CONFIG_003, Severity::Error)
        .why(format!(
            "{key} [{}] may not be set by the profile from the repository: the file is part of the \
             repository and cannot decide trust-relevant settings; move this setting to \
             config.toml or to a profile of your own",
            entry.origin.label()
        ))
        .build()
}

/// Ein Schlüssel, den ein Issue entfernt hat (`alias::RETIRED`).
///
/// Warnung, nie Fehler, und zwar auf jeder Ebene: Der Wert wird übergangen,
/// aber der Daemon startet. Ein harter `CONFIG_002` wäre hier die Strafe für
/// eine Entscheidung, die wir getroffen haben, nicht der Nutzer; und stilles
/// Übergehen wäre die andere Hälfte des Fehlers, den HUM-101 gerade behoben
/// hat — ein Schlüssel, der dasteht und nichts tut.
///
/// Ohne `FixAction`: Es gibt keinen Nachfolger, auf den ein Knopf zeigen
/// könnte. Was zu tun ist — die Zeile löschen — steht im Satz.
fn retired_key(entry: &Entry, gone: &alias::Retired) -> Diagnostic {
    Diagnostic::builder(CONFIG_005, Severity::Warning)
        .why(format!(
            "{} [{}] was removed with {}: {}. The value is ignored; delete the line.",
            entry.written_as,
            entry.origin.label(),
            gone.since,
            gone.why
        ))
        .build()
}

fn unknown_key(entry: &Entry, severity: Severity) -> Diagnostic {
    let known_group = schema::field(&entry.path).is_some_and(|field| field.group);
    let why = if known_group {
        format!(
            "{} [{}] is a group of settings, not a value",
            entry.written_as,
            entry.origin.label()
        )
    } else {
        let hint =
            nearest(&entry.path).map_or_else(String::new, |near| format!("; did you mean {near}?"));
        format!(
            "{} [{}] is not a key of the schema{hint}",
            entry.written_as,
            entry.origin.label()
        )
    };
    let mut builder = Diagnostic::builder(CONFIG_002, severity).why(why);
    if let Some(near) = nearest(&entry.path) {
        // Der Wert so, wie `humanitl config set` ihn nimmt: eine Zeichenkette
        // ohne Anführungszeichen (HUM-503).
        // Und nur, wenn `config set` den Wert für den ähnlichen Schlüssel
        // nimmt (HUM-507): `hold.timeout = "abc"` schlägt nichts vor.
        let value = entry
            .value
            .as_str()
            .map_or_else(|| entry.value.to_string(), str::to_owned);
        builder = builder.maybe_fix(crate::value::change_setting(near, value));
    }
    builder.build()
}

/// Der ähnlichste bekannte Pfad, gemessen an gemeinsamen Zeichen am Anfang und
/// am Ende. Reicht für Tippfehler wie `timeoutt_secs`.
fn nearest(path: &str) -> Option<&'static str> {
    schema::leaf_paths()
        .into_iter()
        .map(|candidate| (similarity(candidate, path), candidate))
        .filter(|(score, _)| *score * 2 > path.len())
        .max_by_key(|(score, _)| *score)
        .map(|(_, candidate)| candidate)
}

fn similarity(left: &str, right: &str) -> usize {
    let front = left
        .bytes()
        .zip(right.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let back = left
        .bytes()
        .rev()
        .zip(right.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    front + back.min(left.len().min(right.len()) - front)
}

fn check_value(field: &Field, entry: &Entry) -> Result<(), Diagnostic> {
    let found = entry.value.type_str();

    if let Some(allowed) = &field.allowed {
        let ok = entry
            .value
            .as_str()
            .is_some_and(|value| allowed.iter().any(|option| option == value));
        if !ok {
            return Err(bad_value(
                entry,
                &format!("one of {}", allowed.join(" | ")),
                &entry.value.to_string(),
            ));
        }
        return Ok(());
    }

    if !field.types.is_empty() {
        let matches = field.types.iter().any(|wanted| match wanted.as_str() {
            "integer" => entry.value.is_integer(),
            "number" => entry.value.is_integer() || entry.value.is_float(),
            "boolean" => entry.value.is_bool(),
            "string" => entry.value.is_str() || entry.value.is_datetime(),
            "array" => entry.value.is_array(),
            "object" => entry.value.is_table(),
            _ => false,
        });
        if !matches {
            return Err(bad_value(entry, &field.type_label, found));
        }
    }

    if let Some(int) = entry.value.as_integer()
        && (field.minimum.is_some_and(|min| int < min)
            || field.maximum.is_some_and(|max| int > max))
    {
        let range = match (field.minimum, field.maximum) {
            (Some(min), Some(max)) => format!("{min} to {max}"),
            (Some(min), None) => format!("{min} or more"),
            (None, Some(max)) => format!("{max} or less"),
            (None, None) => "a number".to_owned(),
        };
        return Err(bad_value(entry, &range, &int.to_string()));
    }

    Ok(())
}

fn bad_value(entry: &Entry, expected: &str, found: &str) -> Diagnostic {
    Diagnostic::builder(CONFIG_003, Severity::Error)
        .why(format!(
            "{} [{}] expects {expected}, found {found}",
            entry.written_as,
            entry.origin.label()
        ))
        .maybe_fix(crate::value::reset_fix(&entry.path))
        .build()
}

/// Befunde zu alten Namen: ein Hinweis (`CONFIG_005`), wenn einer benutzt
/// wird, eine Warnung (`CONFIG_006`), wenn alter und neuer Name nebeneinander
/// stehen.
///
/// Wer gewonnen hat, steht in der Meldung, und zwar richtig: innerhalb einer
/// Ebene der neue Name, über Ebenen hinweg die höhere Ebene, auch wenn dort
/// der alte Name steht. Verglichen wird der Index der Ebene, nicht
/// [`Origin::rank`]: der Rang fasst die beiden Profil-Ebenen zu einem Band
/// zusammen und benennte in der Mischung „eigenes `default.toml` plus
/// eingebettetes `llm-only`" den falschen Gewinner. Die Ebenen werden in
/// Reihenfolge aufgelegt, darum ist der letzte Eintrag je Liste der höchste.
fn alias_diagnostics(
    alias_uses: &BTreeMap<String, Vec<AliasUse>>,
    canonical_uses: &BTreeMap<String, Vec<(usize, Origin)>>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for (path, uses) in alias_uses {
        let Some(AliasUse {
            written_as,
            origin,
            value,
            layer,
        }) = uses.last()
        else {
            continue;
        };
        let Some((canonical_layer, canonical)) =
            canonical_uses.get(path).and_then(|places| places.last())
        else {
            out.push(
                Diagnostic::builder(CONFIG_005, Severity::Info)
                    .why(format!(
                        "{written_as} [{}] is the old name of {path} and still works; rename it.",
                        origin.label()
                    ))
                    // Der Wert, wie `config set` ihn nimmt: eine
                    // Zeichenkette ohne Anführungszeichen (HUM-507).
                    .maybe_fix(crate::value::change_setting(
                        path,
                        value
                            .as_str()
                            .map_or_else(|| value.to_string(), str::to_owned),
                    ))
                    .build(),
            );
            continue;
        };
        let (origin, canonical) = (origin.label(), canonical.label());
        let why = if layer > canonical_layer {
            format!(
                "{written_as} [{origin}] and {path} [{canonical}] name the same setting; \
                 {written_as} wins because its layer is applied later. Rename it to {path}."
            )
        } else {
            format!(
                "{written_as} [{origin}] and {path} [{canonical}] name the same setting; {path} \
                 wins. Remove {written_as}."
            )
        };
        out.push(
            Diagnostic::builder(CONFIG_006, Severity::Warning)
                .why(why)
                .build(),
        );
    }
    out
}

fn nest(flat: &BTreeMap<String, TomlValue>) -> Result<toml::Table, Diagnostic> {
    let mut root = toml::Table::new();
    for (path, value) in flat {
        let mut table = &mut root;
        let mut segments = path.split('.').peekable();
        while let Some(segment) = segments.next() {
            if segments.peek().is_none() {
                table.insert(segment.to_owned(), value.clone());
                break;
            }
            let next = table
                .entry(segment.to_owned())
                .or_insert_with(|| TomlValue::Table(toml::Table::new()));
            let TomlValue::Table(inner) = next else {
                return Err(Diagnostic::builder(CONFIG_002, Severity::Error)
                    .why(format!(
                        "{path} passes through {segment}, which holds a value"
                    ))
                    .build());
            };
            table = inner;
        }
    }
    Ok(root)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeMap;

    use toml::Value as TomlValue;

    use humanitl_core::diagnostics::codes::CONFIG_003;
    use humanitl_core::{FixAction, Severity};

    use super::{AliasUse, Sources, alias_diagnostics, load, nearest, scalar};
    use crate::origin::Origin;

    #[test]
    fn scalars_are_read_without_toml() {
        assert_eq!(scalar("true"), TomlValue::Boolean(true));
        assert_eq!(scalar("42"), TomlValue::Integer(42));
        assert_eq!(scalar("-7"), TomlValue::Integer(-7));
        assert_eq!(scalar("abc"), TomlValue::String("abc".to_owned()));
        assert_eq!(
            scalar("http://box:8080/v1"),
            TomlValue::String("http://box:8080/v1".to_owned())
        );
        assert_eq!(scalar("inf"), TomlValue::String("inf".to_owned()));
        assert_eq!(scalar("1.5"), TomlValue::Float(1.5));
        assert_eq!(
            scalar("[\"/v1/\"]"),
            TomlValue::Array(vec![TomlValue::String("/v1/".to_owned())])
        );
    }

    /// Welche von zwei Ebenen gewonnen hat, sagt der Ebenen-Index, nicht
    /// [`Origin::rank`].
    ///
    /// Die Mischung: ein eigenes `default.toml` auf Ebene 3 und ein
    /// eingebettetes `llm-only` auf Ebene 4. Der Rang fasst beide zu einem
    /// Band zusammen und könnte hier nur raten; die Meldung muss trotzdem den
    /// richtigen Gewinner nennen, denn sie sagt dem Nutzer, welche Zeile er
    /// löschen soll.
    #[test]
    fn the_layer_index_names_the_winner_between_two_profile_layers() {
        let alias_uses = BTreeMap::from([(
            "limits.hold_body_cap_bytes".to_owned(),
            vec![AliasUse {
                written_as: "hold.body_cap_bytes".to_owned(),
                origin: Origin::ProfileBuiltin("llm-only".to_owned()),
                value: TomlValue::Integer(4096),
                layer: 3,
            }],
        )]);
        let canonical_uses = BTreeMap::from([(
            "limits.hold_body_cap_bytes".to_owned(),
            vec![(2, Origin::ProfileGlobal("default".to_owned()))],
        )]);

        let out = alias_diagnostics(&alias_uses, &canonical_uses);
        assert_eq!(out.len(), 1);
        assert!(
            out[0].why.contains("hold.body_cap_bytes wins"),
            "the higher layer wins, whatever the band says: {}",
            out[0].why
        );
        // Der ganze Satz, mit den Ebenen in den Worten des Glossars (#175).
        assert_eq!(
            out[0].why,
            "hold.body_cap_bytes [Mine (all projects), from the bundled profile llm-only] and \
             limits.hold_body_cap_bytes [Mine (all projects), from profile default] name the \
             same setting; hold.body_cap_bytes wins because its layer is applied later. Rename it to \
             limits.hold_body_cap_bytes."
        );

        // Und umgekehrt, mit denselben Bändern und getauschten Ebenen.
        let alias_uses = BTreeMap::from([(
            "limits.hold_body_cap_bytes".to_owned(),
            vec![AliasUse {
                written_as: "hold.body_cap_bytes".to_owned(),
                origin: Origin::ProfileGlobal("default".to_owned()),
                value: TomlValue::Integer(4096),
                layer: 2,
            }],
        )]);
        let canonical_uses = BTreeMap::from([(
            "limits.hold_body_cap_bytes".to_owned(),
            vec![(3, Origin::ProfileBuiltin("llm-only".to_owned()))],
        )]);
        let out = alias_diagnostics(&alias_uses, &canonical_uses);
        assert!(
            out[0].why.contains("limits.hold_body_cap_bytes wins"),
            "{}",
            out[0].why
        );
    }

    #[test]
    fn a_typo_finds_its_neighbour() {
        assert_eq!(nearest("hold.timeoutt_secs"), Some("hold.timeout_secs"));
        assert_eq!(nearest("nothing.like.a.key"), None);
    }

    /// Eine Adresse mit dem Anführungszeichen aus der Zwischenablage (HUM-283).
    #[test]
    fn an_endpoint_with_a_stray_quote_is_set_aside_with_a_warning() {
        // Eine ältere Fassung hat die Adresse angenommen: Der Start bricht
        // nicht ab, der Wert gilt als nicht gesetzt, und eine Warnung nennt
        // Herkunft, Zeichen und die saubere Adresse (HUM-283, Review).
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "[llm]\nendpoint = 'https://h/v1/\"'\n").unwrap();
        let sources = Sources {
            global_toml: Some(file),
            ..Sources::empty()
        };
        let resolved = load(&sources).unwrap();
        assert_eq!(resolved.config.llm.endpoint, None);
        let warning = crate::llm_endpoint::set_aside(&resolved.diagnostics)
            .expect("the endpoint that was set aside is reported");
        assert_eq!(warning.code, CONFIG_003);
        assert_eq!(warning.severity, Severity::Warning);
        assert!(warning.why.contains("a double quote"), "{}", warning.why);
        assert!(
            warning
                .why
                .starts_with("llm.endpoint [Mine (all projects), from config.toml]: "),
            "{}",
            warning.why
        );
        assert_eq!(
            warning.fix,
            Some(FixAction::ChangeSetting {
                key: "llm.endpoint".to_owned(),
                value: "https://h/v1/".to_owned(),
            })
        );

        // Von der Kommandozeile ist der Wert eben getippt: dort eine Ablehnung.

        let cli = Sources::empty().with_cli([("llm.endpoint", "http://h:1/v1 ")]);
        assert_eq!(load(&cli).unwrap_err().code, CONFIG_003);
    }

    /// Ein beiseitegelegter Wert einer höheren Ebene lässt den einer tieferen
    /// nicht durchscheinen: sauberes `config.toml`, Umgebung mit
    /// Anführungszeichen, und der Endpunkt ist danach nicht gesetzt, mit der
    /// Warnung (Review zu HUM-283). Sonst ginge der hinterlegte Schlüssel an
    /// `localhost`, und der Doctor zeigte die Ursache nicht.
    #[test]
    fn a_set_aside_endpoint_does_not_let_a_lower_layer_through() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "[llm]\nendpoint = 'http://localhost:11434'\n").unwrap();
        let sources = Sources {
            global_toml: Some(file),
            ..Sources::empty()
        }
        .with_env(crate::Env::from_pairs([(
            "HUMANITL_LLM__ENDPOINT",
            "https://corp.example/api/v1/\"",
        )]));
        let resolved = load(&sources).unwrap();
        assert_eq!(resolved.config.llm.endpoint, None);
        assert_eq!(resolved.origin("llm.endpoint"), Some(&Origin::Default));
        assert!(crate::llm_endpoint::set_aside(&resolved.diagnostics).is_some());
    }

    /// Ein Wert außerhalb der erlaubten Liste schlägt die Vorgabe vor, so,
    /// wie `humanitl config set` sie nimmt: ohne Anführungszeichen
    /// (HUM-503). Mutationsbeweis: mit `default_literal` steht `"auto"` da.
    #[test]
    fn a_bad_value_proposes_the_default_as_config_set_takes_it() {
        let entry = super::Entry {
            path: "sandbox.backend".to_owned(),
            written_as: "sandbox.backend".to_owned(),
            value: TomlValue::String("nonsense".to_owned()),
            origin: Origin::Global,
            via_alias: false,
        };
        let field = crate::schema::field("sandbox.backend").expect("a leaf");
        let err = super::check_value(field, &entry).expect_err("not an allowed value");
        let Some(FixAction::ChangeSetting { key, value }) = err.fix else {
            panic!("no ChangeSetting fix: {:?}", err.fix);
        };
        assert_eq!((key.as_str(), value.as_str()), ("sandbox.backend", "auto"));
        let parsed = crate::value::parse_value(field, &value).expect("the fix parses");
        crate::value::check_value(field, &parsed).expect("the fix is an allowed value");
    }

    /// Ein vertippter Schlüssel schlägt den ähnlichsten mit dem Wert vor, wie
    /// `humanitl config set` ihn nimmt (HUM-503).
    #[test]
    fn a_misspelt_key_proposes_its_value_without_quotes() {
        let entry = super::Entry {
            path: "sandbox.backendd".to_owned(),
            written_as: "sandbox.backendd".to_owned(),
            value: TomlValue::String("auto".to_owned()),
            origin: Origin::Global,
            via_alias: false,
        };
        let err = super::unknown_key(&entry, Severity::Error);
        let Some(FixAction::ChangeSetting { key, value }) = err.fix else {
            panic!("no ChangeSetting fix: {:?}", err.fix);
        };
        assert_eq!((key.as_str(), value.as_str()), ("sandbox.backend", "auto"));
    }
}
