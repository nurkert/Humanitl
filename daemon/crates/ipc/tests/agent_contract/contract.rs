//! Der Vertrag zwischen Register und Stellvertretern (GitHub #201).
//!
//! Jeder Agent im Register ([`AdapterRegistry::builtin`]) braucht einen
//! Stellvertreter unter `tests/agent-contract/stand-ins/<id>.sh`. Dessen
//! Zeilen `# contract:` sagen, welche Fähigkeiten der Gang des Tests mit ihm
//! abdeckt und welche Form er hat. Hier steht, was ein Agent erklärt
//! ([`declared`]), wie ein Stellvertreter gelesen wird ([`StandInAgent`]) und
//! was fehlt ([`gaps`]). Der Gang selbst steht in `agent_contract.rs`;
//! dieselben Zeilen liest der Gang durch Hintergrunddienst und
//! Kommandozeile des Pakets (`tests/agent-contract/clean-machine/walk.sh`).
//!
//! [`AdapterRegistry::builtin`]: humanitl_sandbox::agent::AdapterRegistry::builtin

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use humanitl_sandbox::agent::depot::{LoginFlow, VendorSource, VendorVersion};
use humanitl_sandbox::agent::{AgentCapabilities, AgentDescriptor};

/// Die Version, die jeder Stellvertreter nennt.
pub const VERSION: &str = "9.0.1";

/// Eine Fähigkeit, die ein Agent erklärt und der Gang abdecken muss.
pub const ISOLATED_INSTALL: &str = "isolated-install";
/// Ein Anmeldelauf endet in einem Token, das der Hintergrunddienst hält.
pub const TOKEN_SIGN_IN: &str = "token-sign-in";
/// Ein Anmeldelauf endet in einer Zugangsdatei, die das Depot zurücknimmt.
pub const CREDENTIAL_FILE: &str = "credential-file";
/// Der Agent nimmt einen eigenen Schlüssel (`agents.<id>.api_key_ref`).
pub const OWN_KEY_CAP: &str = "own-key";
/// Der Agent erreicht ein Modell über den Modellserver.
pub const MODEL_SERVER: &str = "model-server";
/// Der Agent hat eigene Anbieter (`agents.<id>.inference = "own"`).
pub const OWN_INFERENCE: &str = "own-inference";
/// Eine Variable zeigt den Agenten auf die Kopie seines Ordners.
pub const CONFIG_DIR: &str = "config-dir";
/// Variablen schalten das Selbst-Update ab.
pub const UPDATE_OFF: &str = "update-off";

/// Das Wort einer Anmeldeform in `login:<wort>`. Ein neuer Fall von
/// [`LoginFlow`] übersetzt hier nicht, bis er ein Wort hat.
#[must_use]
pub fn flow_word(flow: LoginFlow) -> &'static str {
    match flow {
        LoginFlow::ApiKeyOnly => "api-key-only",
        LoginFlow::PastedCode => "pasted-code",
        LoginFlow::DeviceCode => "device-code",
        LoginFlow::TerminalPrompt => "terminal-prompt",
    }
}

/// Was ein Agent erklärt: seine Fähigkeiten aus [`AgentCapabilities`] und
/// die Form seines Rezepts.
///
/// Jedes Feld von [`AgentCapabilities`] wird hier genannt: Ein neues Feld
/// übersetzt nicht, bis es abgedeckt oder mit Grund ausgenommen ist.
#[must_use]
pub fn declared(descriptor: &AgentDescriptor, caps: &AgentCapabilities) -> BTreeSet<String> {
    let AgentCapabilities {
        login_flow,
        isolated_install,
        own_inference,
        needs_model_server,
        // Excluded: how a client draws around the agent (`CLI_002`), not what
        // the agent gets; every session runs at the same terminal.
        fullscreen_tui: _,
        // Excluded: texts for people, no behaviour of a session.
        docs_url: _,
        install_hint: _,
        token_sign_in,
    } = *caps;
    // Excluded: the agent's own options (`agents.<id>.options`, GitHub #199)
    // change files the adapter writes for itself (pi: a web-access package
    // of the host, which no clean machine has); what each value writes is
    // checked by the adapter's own tests, the contract walks the access path.
    let _ = descriptor.options;
    let mut out = BTreeSet::new();
    let mut add = |cap: &str| {
        out.insert(cap.to_owned());
    };
    if isolated_install.is_ok() {
        add(ISOLATED_INSTALL);
    }
    if let Some(flow) = login_flow {
        add(&format!("login:{}", flow_word(flow)));
    }
    if token_sign_in.is_some() {
        add(TOKEN_SIGN_IN);
    }
    if caps.own_key() {
        add(OWN_KEY_CAP);
    }
    if needs_model_server {
        add(MODEL_SERVER);
    }
    if own_inference {
        add(OWN_INFERENCE);
    }
    if let Some(recipe) = descriptor.recipe() {
        let file_login = recipe.login_run.is_some_and(|login| login.token.is_none());
        if file_login && recipe.credential_format.is_some() && recipe.credential_file.is_some() {
            add(CREDENTIAL_FILE);
        }
        if recipe.config_env.is_some() {
            add(CONFIG_DIR);
        }
        if !recipe.update_off.is_empty() {
            add(UPDATE_OFF);
        }
    }
    out
}

/// What POSIX `cksum` prints for `data`, as the stand-ins report a value:
/// `<crc>-<length>`, `none` for nothing.
#[must_use]
pub fn cksum(data: &[u8]) -> String {
    if data.is_empty() {
        return "none".to_owned();
    }
    let step = |crc: u32, byte: u8| {
        let mut crc = crc ^ (u32::from(byte) << 24);
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x04C1_1DB7
            };
        }
        crc
    };
    let mut crc = data.iter().fold(0_u32, |crc, byte| step(crc, *byte));
    let mut length = data.len();
    while length > 0 {
        crc = step(crc, u8::try_from(length & 0xff).unwrap_or(0));
        length >>= 8;
    }
    format!("{}-{}", !crc, data.len())
}

/// Ein Stellvertreter, wie seine Datei ihn beschreibt.
#[derive(Debug, Clone)]
pub struct StandInAgent {
    /// Die Kennung aus `# contract: agent`.
    pub id: String,
    /// Der Text des Programms, wie die Installation ihn ablegt.
    pub text: String,
    /// Was der Gang mit ihm abdeckt.
    pub covers: BTreeSet<String>,
    /// Die übrigen Zeilen `# contract: <schlüssel> <wert>`, je Schlüssel in
    /// der Reihenfolge der Datei.
    pub facts: BTreeMap<String, Vec<String>>,
}

impl StandInAgent {
    /// Der eine Wert von `key`, oder `None`.
    #[must_use]
    pub fn fact(&self, key: &str) -> Option<&str> {
        self.facts
            .get(key)
            .and_then(|values| values.first())
            .map(String::as_str)
    }

    /// Ob der Gang `cap` abdeckt.
    #[must_use]
    pub fn covers(&self, cap: &str) -> bool {
        self.covers.contains(cap)
    }

    /// Die Zeilen, die der Mensch im Anmeldelauf eingibt.
    #[must_use]
    pub fn login_input(&self) -> Vec<String> {
        self.facts.get("login-input").cloned().unwrap_or_default()
    }
}

/// Wo die Stellvertreter liegen.
#[must_use]
pub fn stand_in_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/agent-contract/stand-ins")
}

/// Liest den Stellvertreter von `id` aus `dir`; `Err` mit dem Grund, wenn
/// es keinen gibt oder er sich nicht lesen lässt.
pub fn stand_in(dir: &Path, id: &str) -> Result<StandInAgent, String> {
    let path = dir.join(format!("{id}.sh"));
    let text = std::fs::read_to_string(&path)
        .map_err(|why| format!("{id}: no stand-in at {} ({why})", path.display()))?;
    parse(&text)
}

/// Liest die Zeilen `# contract:` von `text`.
pub fn parse(text: &str) -> Result<StandInAgent, String> {
    let mut facts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("# contract: ") else {
            continue;
        };
        let (key, value) = rest.split_once(' ').unwrap_or((rest, ""));
        facts
            .entry(key.to_owned())
            .or_default()
            .push(value.trim().to_owned());
    }
    let id = facts
        .remove("agent")
        .and_then(|values| values.into_iter().next())
        .ok_or_else(|| "a stand-in without `# contract: agent`".to_owned())?;
    let covers = facts
        .remove("covers")
        .unwrap_or_default()
        .iter()
        .flat_map(|line| line.split_whitespace().map(str::to_owned))
        .collect();
    Ok(StandInAgent {
        id,
        text: text.to_owned(),
        covers,
        facts,
    })
}

/// Was zwischen dem Agenten `descriptor` und seinem Stellvertreter
/// `stand_in` nicht stimmt: eine erklärte Fähigkeit, die der Gang nicht
/// abdeckt, eine abgedeckte, die der Agent nicht erklärt, und jede Form, die
/// vom Rezept abweicht.
#[must_use]
pub fn mismatches(
    descriptor: &AgentDescriptor,
    caps: &AgentCapabilities,
    stand_in: &StandInAgent,
) -> Vec<String> {
    let id = descriptor.id();
    let mut found = Vec::new();
    if stand_in.id != id {
        found.push(format!("{id}: the stand-in names itself {}", stand_in.id));
    }
    let declared = declared(descriptor, caps);
    for cap in declared.difference(&stand_in.covers) {
        found.push(format!(
            "{id}: declares {cap}, the stand-in does not cover it"
        ));
    }
    for cap in stand_in.covers.difference(&declared) {
        found.push(format!(
            "{id}: the stand-in covers {cap}, which the agent does not declare"
        ));
    }
    let Some(recipe) = descriptor.recipe() else {
        return found;
    };
    let mut same = |key: &str, want: Option<String>| {
        let have = stand_in.fact(key).map(str::to_owned);
        if have != want {
            found.push(format!(
                "{id}: `# contract: {key}` is {have:?}, the recipe says {want:?}"
            ));
        }
    };
    same(
        "vendor-source",
        recipe.vendor.map(|vendor| match vendor.source {
            VendorSource::Script { url, .. } => url.to_owned(),
            VendorSource::Npm { package, .. } => format!("npm:{package}"),
        }),
    );
    same(
        "vendor-program",
        recipe.vendor.map(|v| v.program.to_owned()),
    );
    same(
        "vendor-version-file",
        recipe.vendor.and_then(|vendor| match vendor.version {
            VendorVersion::File { path, .. } => Some(path.to_owned()),
            VendorVersion::Program { .. } => None,
        }),
    );
    same(
        "login-args",
        recipe.login_run.map(|login| login.args.join(" ")),
    );
    same("config-env", recipe.config_env.map(str::to_owned));
    same(
        "update-off",
        (!recipe.update_off.is_empty()).then(|| {
            recipe
                .update_off
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect::<Vec<_>>()
                .join(" ")
        }),
    );
    found
}

/// Alles, was zwischen `agents` und den Stellvertretern in `dir` nicht
/// stimmt; leer, wenn jeder Agent einen Stellvertreter hat, der genau seine
/// Fähigkeiten abdeckt.
#[must_use]
pub fn gaps<'a>(
    agents: impl IntoIterator<Item = (&'a AgentDescriptor, AgentCapabilities)>,
    dir: &Path,
) -> Vec<String> {
    let mut found = Vec::new();
    for (descriptor, caps) in agents {
        match stand_in(dir, descriptor.id()) {
            Ok(stand_in) => found.extend(mismatches(descriptor, &caps, &stand_in)),
            Err(why) => found.push(why),
        }
    }
    found
}
