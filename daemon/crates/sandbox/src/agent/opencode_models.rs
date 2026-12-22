//! Die mitgelieferten Vorlagen des `OpenCode`-Adapters.
//!
//! Vier Dateien aus `agents/opencode/` beziehungsweise `rules/` sind
//! einkompiliert. Zur Laufzeit wird nichts davon vom Dateisystem gelesen: was
//! in der Sandbox landet, steht im Binary, und niemand kann es zwischen Bau und
//! Start austauschen.
//!
//! - [`CONFIG_TEMPLATE`] wird zu `opencode.json`, der Konfiguration des Agenten.
//! - [`MODELS_TEMPLATE`] wird zu `models.json` und ersetzt den Modellkatalog,
//!   den `OpenCode` sonst aus dem Netz holt (`agents/opencode/README.md`).
//! - [`TUI_TEMPLATE`] wird zu `tui.json`, der Tastenbelegung der Oberfläche
//!   (HUM-353).
//! - [`DEFAULT_RULES`] ist der mitgelieferte Regelsatz (HUM-038); er gilt für
//!   jeden Adapter und steht seit GitHub #197 in [`crate::agent::common`].
//!
//! Beide JSON-Vorlagen tragen ihre Platzhalter als Werte, nicht als
//! Textfragmente, und werden geparst statt ersetzt. `llm.endpoint` und die
//! Modellnamen kommen aus der Konfiguration; ein Modellname mit einem
//! Anführungszeichen darf keine fremde Struktur in die Datei schreiben können
//! (HUM-037, Fallstrick 5).

use humanitl_core::Diagnostic;
use serde_json::{Map, Value};

pub(crate) use crate::agent::common::broken;
pub use crate::agent::common::{DEFAULT_RULES, PLACEHOLDER_MODEL, PROVIDER_ID, effective_models};

/// Die Vorlage für `opencode.json`.
pub const CONFIG_TEMPLATE: &str = include_str!("../../../../../agents/opencode/opencode.json.tmpl");

/// Die Vorlage für den Modellkatalog `models.json`.
pub const MODELS_TEMPLATE: &str = include_str!("../../../../../agents/opencode/models.json");

/// Die Vorlage für `tui.json`, die Konfiguration der Oberfläche (HUM-353).
pub const TUI_TEMPLATE: &str = include_str!("../../../../../agents/opencode/tui.json.tmpl");

/// Die Belegung von `app_exit`, die [`TUI_TEMPLATE`] trägt (HUM-353).
///
/// Die Vorgabe von `OpenCode` 1.18.31 ist `ctrl+c,ctrl+d,<leader>q`. Ohne
/// `ctrl+c`: Im Terminal von Humanitl geht `Ctrl+C` als `0x03` an den Agenten,
/// und ein Griff aus Gewohnheit, um zu kopieren, beendete sonst `OpenCode` und
/// die Sitzung. `ctrl+d` bleibt, weil es in jeder Shell das bewusste Ende
/// einer leeren Eingabe ist und kein Kopiergriff; `<leader>q` (`Ctrl+X q`)
/// bleibt als ausdrücklicher Weg.
pub const APP_EXIT_KEYS: &str = "ctrl+d,<leader>q";

/// Der Schlüssel, unter dem in [`MODELS_TEMPLATE`] der Musterdatensatz eines
/// Modells steht.
const MODEL_PLACEHOLDER_KEY: &str = "{{MODEL_ID}}";

/// Liest eine Vorlage als JSON-Objekt.
fn parse_object(file: &str, text: &str) -> Result<Map<String, Value>, Diagnostic> {
    let value: Value =
        serde_json::from_str(text).map_err(|err| broken(file, &format!("invalid JSON ({err})")))?;
    match value {
        Value::Object(map) => Ok(map),
        other => Err(broken(
            file,
            &format!("the top level is {}, not an object", kind_of(&other)),
        )),
    }
}

/// Der Name eines JSON-Typs, für die Fehlermeldung.
fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// Holt ein Unterobjekt heraus, mit einer Meldung statt eines Index-Zugriffs.
fn object_mut<'a>(
    file: &str,
    parent: &'a mut Map<String, Value>,
    key: &str,
) -> Result<&'a mut Map<String, Value>, Diagnostic> {
    parent
        .get_mut(key)
        .ok_or_else(|| broken(file, &format!("the key {key:?} is missing")))?
        .as_object_mut()
        .ok_or_else(|| broken(file, &format!("the key {key:?} is not an object")))
}

/// Rendert `opencode.json` für einen Endpunkt und eine Modell-Liste.
///
/// Gesetzt werden genau drei Stellen: die Basis-Adresse des Providers, seine
/// Modelle und das voreingestellte Modell. Alles andere bleibt so, wie es in
/// `agents/opencode/opencode.json.tmpl` steht und dort nachzulesen ist.
///
/// Mit `api_key_file` kommt eine vierte dazu: `options.apiKey` als Verweis
/// `{file:<pfad>}` auf die Datei mit dem Zugangsschlüssel (HUM-140). Der
/// Schlüssel selbst steht nie in dieser Datei.
///
/// # Errors
///
/// Ein [`Diagnostic`] mit `AGENT_003`, wenn die Vorlage nicht die erwartete
/// Form hat.
pub fn render_config(
    base_url: &str,
    models: &[String],
    api_key_file: Option<&str>,
) -> Result<String, Diagnostic> {
    const FILE: &str = "agents/opencode/opencode.json.tmpl";

    let models = effective_models(models);
    let mut doc = parse_object(FILE, CONFIG_TEMPLATE)?;

    {
        let providers = object_mut(FILE, &mut doc, "provider")?;
        let provider = object_mut(FILE, providers, PROVIDER_ID)?;
        let options = object_mut(FILE, provider, "options")?;
        options.insert("baseURL".to_owned(), Value::String(base_url.to_owned()));
        if let Some(path) = api_key_file {
            options.insert(
                "apiKey".to_owned(),
                Value::String(format!("{{file:{path}}}")),
            );
        }

        let mut entries = Map::new();
        for model in &models {
            let mut entry = Map::new();
            entry.insert("name".to_owned(), Value::String(model.clone()));
            entries.insert(model.clone(), Value::Object(entry));
        }
        provider.insert("models".to_owned(), Value::Object(entries));
    }

    let default_model = models
        .first()
        .ok_or_else(|| broken(FILE, "the model list came out empty"))?;
    doc.insert(
        "model".to_owned(),
        Value::String(format!("{PROVIDER_ID}/{default_model}")),
    );

    serde_json::to_string_pretty(&Value::Object(doc))
        .map(|mut text| {
            text.push('\n');
            text
        })
        .map_err(|err| broken(FILE, &format!("could not be written back ({err})")))
}

/// Rendert `opencode.json` ohne `provider` und ohne `model` (GitHub #112).
///
/// Für `agents.opencode.inference = "own"` und für eine Shell ohne
/// Modellserver: `OpenCode` behält seine eigenen Provider und wählt sein
/// Modell selbst. Alles andere bleibt wie in der Vorlage, also
/// `permission`, `share` und `autoupdate`.
///
/// # Errors
///
/// Ein [`Diagnostic`] mit `AGENT_003`, wenn die Vorlage kein JSON-Objekt ist
/// oder `provider` oder `model` nicht trägt.
pub fn render_config_without_provider() -> Result<String, Diagnostic> {
    const FILE: &str = "agents/opencode/opencode.json.tmpl";

    let mut doc = parse_object(FILE, CONFIG_TEMPLATE)?;
    for key in ["provider", "model"] {
        // Fehlt der Schlüssel, ist die Vorlage eine andere als die, gegen die
        // dieser Weg gebaut ist; das ist ein Fehler im Build.
        doc.remove(key)
            .ok_or_else(|| broken(FILE, &format!("the key {key:?} is missing")))?;
    }
    serde_json::to_string_pretty(&Value::Object(doc))
        .map(|mut text| {
            text.push('\n');
            text
        })
        .map_err(|err| broken(FILE, &format!("could not be written back ({err})")))
}

/// Der Wert von `$schema`, wie in der Vorlage `opencode.json.tmpl`.
const CONFIG_SCHEMA: &str = "https://opencode.ai/config.json";

/// Je gespeicherter Anmeldung ein leerer Eintrag unter `provider`, als
/// `opencode.jsonc` (GitHub #304); `None` ohne Anmeldung. Der Provider von
/// Humanitl steht schon in `opencode.json` und bleibt weg, ebenso ein Name mit
/// einer geschweiften Klammer: `OpenCode` 1.x ersetzt `{file:...}` und
/// `{env:...}` im rohen Text der Datei, auch in einem Schlüssel. Warum es die Datei
/// gibt, steht an [`crate::agent::opencode::LOGINS_DST`].
///
/// # Errors
///
/// Ein [`Diagnostic`] mit `AGENT_003`, wenn sich das JSON nicht schreiben
/// lässt.
pub fn render_logins(names: &[String]) -> Result<Option<String>, Diagnostic> {
    let providers: Map<String, Value> = names
        .iter()
        .filter(|name| *name != PROVIDER_ID && !name.contains(['{', '}']))
        .map(|name| (name.clone(), Value::Object(Map::new())))
        .collect();
    if providers.is_empty() {
        return Ok(None);
    }
    // Ohne `$schema` schriebe `OpenCode` 1.x es selbst in die Datei.
    let doc = Map::from_iter([
        ("$schema".to_owned(), CONFIG_SCHEMA.into()),
        ("provider".to_owned(), Value::Object(providers)),
    ]);
    serde_json::to_string(&Value::Object(doc))
        .map(Some)
        .map_err(|err| broken("opencode.jsonc", &format!("could not be written ({err})")))
}

/// Die Berechtigungen aus der Vorlage, als kompaktes JSON.
///
/// Denselben Block trägt `opencode.json`; hier kommt er noch einmal für die
/// Umgebungsvariable `OPENCODE_PERMISSION`, die `OpenCode` als Letztes über
/// alles andere mergt. Quelle ist die Vorlage, damit beide Wege nicht
/// auseinanderlaufen können.
///
/// # Errors
///
/// Ein [`Diagnostic`] mit `AGENT_003`, wenn die Vorlage keinen Block
/// `permission` trägt.
pub fn permission_json() -> Result<String, Diagnostic> {
    const FILE: &str = "agents/opencode/opencode.json.tmpl";

    let mut doc = parse_object(FILE, CONFIG_TEMPLATE)?;
    let permission = object_mut(FILE, &mut doc, "permission")?.clone();
    serde_json::to_string(&Value::Object(permission))
        .map_err(|err| broken(FILE, &format!("permission could not be written ({err})")))
}

/// Werkzeuge, die `OpenCode` 2 unter einem anderen Namen prüft als
/// Fassung 1 (`packages/core/src/config/normalize.ts`, `renameTools`, Tag
/// `v2.6.4`). Ein Verbot in der Vorlage nennt den Namen von Fassung 1; die
/// Richtlinie in [`with_managed_policies`] braucht den von Fassung 2.
const VERSION_TWO_TOOL_NAMES: &[(&str, &str)] = &[("bash", "shell")];

/// Die Richtlinien (`policies`) für das verwaltete Verzeichnis von
/// `OpenCode` 2, abgeleitet aus jedem `"deny"` im Block `permission` der
/// Vorlage.
///
/// Je verbotenem Werkzeug eine Anweisung `tool.use` mit `<werkzeug>:*` und
/// `deny`, für `websearch` zusätzlich `websearch.use` mit `*` und `deny`, das
/// jeden Anbieter der Websuche entfernt. Ab `OpenCode` 2.0.29 gewinnt ein
/// Verbot dort gegen jede Berechtigung, die ein Agent hat
/// (`packages/core/src/managed-policy.ts`, `packages/core/src/permission.ts`).
/// Eine Anweisung kann nur verbieten; eine Freigabe der Vorlage (`allow`)
/// erscheint hier nicht.
///
/// Aus der Vorlage abgeleitet und nicht eigens geschrieben, damit Verbot und
/// Richtlinie nicht auseinanderlaufen können. Nur Verbote als Zeichenkette
/// zählen; ein Werkzeug mit Mustern (`{"<muster>": "deny"}`) hat die Vorlage
/// nicht.
///
/// # Errors
///
/// Ein [`Diagnostic`] mit `AGENT_003`, wenn die Vorlage keinen Block
/// `permission` trägt.
pub fn managed_policies() -> Result<Vec<Value>, Diagnostic> {
    const FILE: &str = "agents/opencode/opencode.json.tmpl";

    let mut doc = parse_object(FILE, CONFIG_TEMPLATE)?;
    let permission = object_mut(FILE, &mut doc, "permission")?;
    let statement = |action: &str, resource: String| {
        let mut entry = Map::new();
        entry.insert("action".to_owned(), Value::String(action.to_owned()));
        entry.insert("resource".to_owned(), Value::String(resource));
        entry.insert("effect".to_owned(), Value::String("deny".to_owned()));
        Value::Object(entry)
    };
    let mut policies = Vec::new();
    for (tool, effect) in permission.iter() {
        if effect.as_str() != Some("deny") {
            continue;
        }
        let name = VERSION_TWO_TOOL_NAMES
            .iter()
            .find(|(one, _)| *one == tool.as_str())
            .map_or(tool.as_str(), |(_, two)| *two);
        policies.push(statement("tool.use", format!("{name}:*")));
        if name == "websearch" {
            policies.push(statement("websearch.use", "*".to_owned()));
        }
    }
    Ok(policies)
}

/// Dieselbe Konfiguration mit den Richtlinien aus [`managed_policies`], für
/// das verwaltete Verzeichnis `/etc/opencode`, das nur `OpenCode` 2 liest.
///
/// Nur dort: Fassung 1 kennt den Schlüssel nicht, und Fassungen bis 1.18.15
/// verwerfen eine Datei mit einem unbekannten Schlüssel ganz
/// (`packages/opencode/src/config/parse.ts`, `topLevelExtraKeys`). Fassung 1
/// liest ihr verwaltetes Verzeichnis deshalb an anderer Stelle
/// ([`crate::agent::opencode::ENV_MANAGED_CONFIG_DIR`]).
///
/// # Errors
///
/// Ein [`Diagnostic`] mit `AGENT_003`, wenn `config` kein JSON-Objekt ist
/// oder die Vorlage keinen Block `permission` trägt.
pub fn with_managed_policies(config: &str) -> Result<String, Diagnostic> {
    const FILE: &str = "agents/opencode/opencode.json.tmpl";

    let mut doc = parse_object(FILE, config)?;
    doc.insert("policies".to_owned(), Value::Array(managed_policies()?));
    serde_json::to_string_pretty(&Value::Object(doc))
        .map(|mut text| {
            text.push('\n');
            text
        })
        .map_err(|err| broken(FILE, &format!("could not be written back ({err})")))
}

/// Rendert `tui.json`, die Konfiguration der Oberfläche (HUM-353).
///
/// Die Vorlage hat keine Platzhalter. Gelesen wird sie trotzdem, damit eine
/// kaputte Vorlage als `AGENT_003` beim Start auffällt und nicht als
/// Warnung von `OpenCode`, die im Vollbild niemand liest, und damit
/// `keybinds.app_exit` genau [`APP_EXIT_KEYS`] ist: Ohne den Wert stünde
/// `ctrl+c` wieder in der Vorgabe.
///
/// # Errors
///
/// Ein [`Diagnostic`] mit `AGENT_003`, wenn die Vorlage nicht die erwartete
/// Form hat.
pub fn render_tui() -> Result<String, Diagnostic> {
    const FILE: &str = "agents/opencode/tui.json.tmpl";

    let mut doc = parse_object(FILE, TUI_TEMPLATE)?;
    let keybinds = object_mut(FILE, &mut doc, "keybinds")?;
    if keybinds.get("app_exit").and_then(Value::as_str) != Some(APP_EXIT_KEYS) {
        return Err(broken(
            FILE,
            &format!("keybinds.app_exit is not {APP_EXIT_KEYS:?}"),
        ));
    }
    serde_json::to_string_pretty(&Value::Object(doc))
        .map(|mut text| {
            text.push('\n');
            text
        })
        .map_err(|err| broken(FILE, &format!("could not be written back ({err})")))
}

/// Rendert den Modellkatalog `models.json` für eine Modell-Liste.
///
/// Der Eintrag unter `{{MODEL_ID}}` ist die Vorlage eines Modelleintrags; sie
/// wird einmal je Modell angelegt, mit gesetztem `id` und `name`. Alle übrigen
/// Felder — Kontextgrenze, Modalitäten, das Platzhalter-Datum — stehen in
/// `agents/opencode/models.json` und sind dort begründet.
///
/// # Errors
///
/// Ein [`Diagnostic`] mit `AGENT_003`, wenn die Vorlage nicht die erwartete
/// Form hat.
pub fn render_models(models: &[String]) -> Result<String, Diagnostic> {
    const FILE: &str = "agents/opencode/models.json";

    let models = effective_models(models);
    let mut doc = parse_object(FILE, MODELS_TEMPLATE)?;

    {
        let provider = object_mut(FILE, &mut doc, PROVIDER_ID)?;
        let template = object_mut(FILE, provider, "models")?
            .get(MODEL_PLACEHOLDER_KEY)
            .ok_or_else(|| {
                broken(
                    FILE,
                    &format!("the model template {MODEL_PLACEHOLDER_KEY:?} is missing"),
                )
            })?
            .as_object()
            .ok_or_else(|| {
                broken(
                    FILE,
                    &format!("the model template {MODEL_PLACEHOLDER_KEY:?} is not an object"),
                )
            })?
            .clone();

        let mut entries = Map::new();
        for model in &models {
            let mut entry = template.clone();
            entry.insert("id".to_owned(), Value::String(model.clone()));
            entry.insert("name".to_owned(), Value::String(model.clone()));
            entries.insert(model.clone(), Value::Object(entry));
        }
        provider.insert("models".to_owned(), Value::Object(entries));
    }

    serde_json::to_string_pretty(&Value::Object(doc))
        .map(|mut text| {
            text.push('\n');
            text
        })
        .map_err(|err| broken(FILE, &format!("could not be written back ({err})")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use serde_json::Value;

    use super::{
        APP_EXIT_KEYS, PLACEHOLDER_MODEL, PROVIDER_ID, VERSION_TWO_TOOL_NAMES, effective_models,
        managed_policies, render_config, render_models, render_tui, with_managed_policies,
    };

    /// Jedes Verbot der Vorlage wird eine Richtlinie für `OpenCode` 2, mit
    /// dessen Namen des Werkzeugs, und keine Freigabe wird eine.
    ///
    /// Mutationsbeweis: eine leere Liste in `managed_policies`, ein
    /// `"external_directory": "allow"` in der Vorlage oder ein fehlender
    /// Eintrag in `VERSION_TWO_TOOL_NAMES` machen diesen Test rot.
    #[test]
    fn every_denied_tool_becomes_a_policy_with_its_version_two_name() {
        let policies = managed_policies().unwrap();
        let triples: Vec<(&str, &str, &str)> = policies
            .iter()
            .map(|policy| {
                (
                    policy["action"].as_str().unwrap(),
                    policy["resource"].as_str().unwrap(),
                    policy["effect"].as_str().unwrap(),
                )
            })
            .collect();
        for wanted in [
            ("tool.use", "websearch:*", "deny"),
            ("websearch.use", "*", "deny"),
            ("tool.use", "external_directory:*", "deny"),
        ] {
            assert!(triples.contains(&wanted), "{wanted:?} missing: {triples:?}");
        }
        assert!(
            triples.iter().all(|(_, _, effect)| *effect == "deny"),
            "{triples:?}"
        );
        for allowed in ["webfetch", "bash", "shell"] {
            assert!(
                triples
                    .iter()
                    .all(|(_, resource, _)| !resource.starts_with(&format!("{allowed}:"))),
                "{allowed} is allowed in the template: {triples:?}"
            );
        }
        let names: Vec<_> = VERSION_TWO_TOOL_NAMES.iter().collect();
        assert_eq!(names, [&("bash", "shell")]);

        let text = with_managed_policies("{\"share\": \"disabled\"}").unwrap();
        let doc: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(doc["share"], "disabled");
        assert_eq!(doc["policies"], Value::Array(policies));
    }

    #[test]
    fn the_tui_template_renders_with_app_exit_without_ctrl_c() {
        let doc: Value = serde_json::from_str(&render_tui().unwrap()).unwrap();
        assert_eq!(doc["keybinds"]["app_exit"], APP_EXIT_KEYS);
        assert!(!APP_EXIT_KEYS.split(',').any(|key| key.trim() == "ctrl+c"));
    }

    #[test]
    fn empty_model_list_becomes_the_placeholder() {
        assert_eq!(effective_models(&[]), vec![PLACEHOLDER_MODEL.to_owned()]);
        assert_eq!(
            effective_models(&["  ".to_owned()]),
            vec![PLACEHOLDER_MODEL.to_owned()]
        );
    }

    #[test]
    fn a_model_name_with_a_quote_stays_inside_its_string() {
        let evil = "\", \"injected\": {\"name\": \"x\"}, \"a\": \"".to_owned();
        let text = render_config("http://x:1/v1", std::slice::from_ref(&evil), None).unwrap();
        let doc: Value = serde_json::from_str(&text).unwrap();
        let models = &doc["provider"][PROVIDER_ID]["models"];
        assert_eq!(models.as_object().unwrap().len(), 1);
        assert_eq!(models[&evil]["name"], Value::String(evil.clone()));
        assert!(doc.get("injected").is_none());
    }

    #[test]
    fn the_catalog_keeps_the_required_fields_of_the_template() {
        let text = render_models(&["qwen3".to_owned()]).unwrap();
        let doc: Value = serde_json::from_str(&text).unwrap();
        let model = &doc[PROVIDER_ID]["models"]["qwen3"];
        for field in [
            "id",
            "name",
            "release_date",
            "attachment",
            "reasoning",
            "temperature",
            "tool_call",
            "limit",
        ] {
            assert!(model.get(field).is_some(), "{field} is missing");
        }
        assert_eq!(model["id"], Value::String("qwen3".to_owned()));
        assert!(doc[PROVIDER_ID]["models"].get("{{MODEL_ID}}").is_none());
    }
}
