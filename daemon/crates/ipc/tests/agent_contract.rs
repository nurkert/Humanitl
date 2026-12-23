//! Der Vertragstest jedes Agenten (GitHub #201).
//!
//! Für jeden Agenten im Register ([`AdapterRegistry::builtin`], nie eine
//! Liste von Hand) geht der Test mit einem Stellvertreter in der Form des
//! Agenten (`tests/agent-contract/stand-ins/<id>.sh`) den Weg, den ein
//! Mensch auf einer frischen Maschine geht, im echten Sandbox-Backend hinter
//! dem echten Proxy:
//!
//! 1. **Installation in Isolation.** Der Wartungslauf nimmt das
//!    Installationsskript des Anbieters, das der Stellvertreter-Server unter
//!    der Adresse des echten Rezepts ausliefert, und legt das Programm dort
//!    ab, wo das echte Rezept es erwartet. Ein Agent, den der Anbieter nur als
//!    npm-Paket ausliefert, bekommt an dessen Stelle ein Skript, das dieselben
//!    Dateien schreibt: npm selbst läuft hier nicht (der Lauf auf der frischen
//!    Maschine in CI fährt es).
//! 2. **Anmeldung in der erklärten Form**, wenn das Rezept einen Anmeldelauf
//!    hat: ein eingefügter Code mit Token (Claude Code), ein Gerätecode ohne
//!    Eingabe (Codex), Anbieter und Schlüssel im Terminal der Anmeldung
//!    (`OpenCode`). Danach hält der Hintergrunddienst das Token oder das Depot
//!    die Zugangsdatei.
//! 3. **Zwei Sitzungen** nacheinander ohne neue Anmeldung.
//! 4. **Was der Agent sonst erklärt**: eine Sitzung mit eigenem Schlüssel
//!    (`agents.<id>.api_key_ref`) und eine mit eigenen Anbietern
//!    (`agents.<id>.inference = "own"`), wo er sie erklärt.
//! 5. **Abmeldung** (`agents logout`), wo eine Anmeldung gespeichert ist: Die
//!    nächste Sitzung findet weder Token noch Zugangsdatei.
//!
//! **Was eine Sitzung meldet.** Der Stellvertreter liest an der Stelle des
//! echten Agenten und meldet je Zeile `contract: <was> <wert>`: von Schlüssel,
//! Token, Zugangsdatei und der Markierung im Ordner der Kopie die Ausgabe von
//! POSIX `cksum` (`<crc>-<länge>`, `none` ohne Wert), vom Briefing jede Zahl
//! ab drei Stellen, von den Schaltern gegen das Selbst-Update ihre Werte. Der
//! Test wählt Schlüssel, Code der Anmeldung, Markierung und
//! `hold.timeout_secs` (er steht im Briefing) je Lauf zufällig und rechnet
//! nach; die Abmeldung, die Sitzung mit eigenem Schlüssel und die mit eigenen
//! Anbietern verlangen `none`, wo nichts sein darf. Ein Stellvertreter, der
//! nur behauptet, fällt durch.
//!
//! Ein Agent im Register ohne Stellvertreter oder mit einer erklärten
//! Fähigkeit, die der Stellvertreter nicht abdeckt, macht den Test rot
//! (`every_registered_agent_has_a_stand_in_that_covers_what_it_declares`,
//! auch ohne Sandbox-Backend).
//!
//! Nicht bewiesen hier: die echten Programme und ihre echten Anmeldungen
//! (kein Download zur Testzeit); das misst der Durchgang mit dem Eigentümer
//! (HUM-553, Punkt 8 in `backlog/sprint-7.md`). Die geprüften
//! Installationswege mit Signatur, Prüfsummen und Digest haben eigene Tests
//! (`depot_maintenance.rs`, `daemon/crates/sandbox/src/agent/depot`).
//!
//! Mutationsbeweise: ein sechster Agent ohne Stellvertreter und eine
//! erklärte, nicht abgedeckte Fähigkeit stehen als eigene Tests unten; ein
//! Stellvertreter, der seine Werte nicht liest, sondern festschreibt, und ein
//! Adapter ohne den Starter des Tokens machen den Gang rot.
//!
//! Braucht das Sandbox-Backend des Systems, unprivilegierte
//! Nutzer-Namensräume, `curl` im `/usr` des Hosts und den gebauten Shim;
//! fehlt etwas, sagt der Gang es und endet grün, unter `CI` rot.
//!
//! [`AdapterRegistry::builtin`]: humanitl_sandbox::agent::AdapterRegistry::builtin

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "agent_contract/contract.rs"]
mod contract;
#[path = "common/proxy_stand_in.rs"]
mod proxy_stand_in;

use std::hash::{BuildHasher as _, Hasher as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use humanitl_config::secret::{ApiKey, KeyStore};
use humanitl_config::{Env, Paths};
use humanitl_core::SessionId;
use humanitl_ipc::sandbox::SandboxPorts;
use humanitl_ipc::session::SessionResolver;
use humanitl_ipc::{SandboxService, v1};
use humanitl_sandbox::agent::depot::{
    Depot, DepotRecipe, HostProgram, InstallHost, KnownAgent, LoginFlow, MaintenanceTask,
    VendorInstaller, VendorSource, VendorVersion,
};
use humanitl_sandbox::agent::{AdapterRegistry, AgentAdapter, AgentCapabilities};
use tokio_stream::StreamExt as _;

use contract::{StandInAgent, cksum};

/// Der Modellserver hinter `llm.endpoint`, ein Name des Tests.
const ENDPOINT: &str = "https://llm.contract.test/";

/// Wie lange der Proxy des Tests einen Flow hält.
const HOLD_SECS: u64 = 3;

/// Die Datei, die der Test in den Konfigurationsordner des Depots legt; ein
/// Stellvertreter meldet, was davon in seiner Kopie liegt.
const CONFIG_MARKER: &str = "contract-201";

/// Each registered agent and its capabilities, from the registry.
fn registered(registry: &AdapterRegistry) -> Vec<(&dyn AgentAdapter, AgentCapabilities)> {
    registry
        .ids()
        .into_iter()
        .map(|id| {
            let adapter = registry.get(id).expect("a registered id");
            (adapter, AgentCapabilities::of(adapter))
        })
        .collect()
}

/// Every agent of the registry has a stand-in, the stand-in covers exactly
/// what the agent declares, and its shape is the recipe's. Runs without a
/// sandbox backend.
#[test]
fn every_registered_agent_has_a_stand_in_that_covers_what_it_declares() {
    let registry = AdapterRegistry::builtin();
    let agents = registered(&registry);
    assert!(!agents.is_empty());
    let found = contract::gaps(
        agents
            .iter()
            .map(|(adapter, caps)| (adapter.descriptor(), *caps)),
        &contract::stand_in_dir(),
    );
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Mutation proof, kept as a test: a sixth agent in the registry without a
/// stand-in fails the contract, and only it.
#[test]
fn a_registered_agent_without_a_stand_in_fails_the_contract() {
    let registry = AdapterRegistry::builtin();
    let agents = registered(&registry);
    let (template, caps) = agents[0];
    let sixth = humanitl_sandbox::agent::AgentDescriptor {
        known: KnownAgent {
            id: "sixth-201",
            ..template.descriptor().known
        },
        ..*template.descriptor()
    };
    let found = contract::gaps(
        agents
            .iter()
            .map(|(adapter, caps)| (adapter.descriptor(), *caps))
            .chain([(&sixth, caps)]),
        &contract::stand_in_dir(),
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("sixth-201: no stand-in"), "{found:?}");
}

/// Mutation proof, kept as a test: a capability an agent declares and its
/// stand-in does not cover fails the contract, as does a shape that departs
/// from the recipe.
#[test]
fn a_declared_capability_the_stand_in_does_not_cover_fails_the_contract() {
    let registry = AdapterRegistry::builtin();
    let claude = registry.get("claude").expect("claude is registered");
    let stand_in = contract::stand_in(&contract::stand_in_dir(), "claude").unwrap();
    let mut caps = AgentCapabilities::of(claude);
    assert!(contract::mismatches(claude.descriptor(), &caps, &stand_in).is_empty());
    caps.own_inference = true;
    let found = contract::mismatches(claude.descriptor(), &caps, &stand_in);
    assert_eq!(
        found,
        ["claude: declares own-inference, the stand-in does not cover it"]
    );
    let moved = contract::parse(&stand_in.text.replace(
        "# contract: vendor-program .local/bin/claude",
        "# contract: vendor-program bin/claude",
    ))
    .unwrap();
    let found = contract::mismatches(claude.descriptor(), &AgentCapabilities::of(claude), &moved);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("vendor-program"), "{found:?}");
}

/// `cksum` of the sample POSIX documents for it.
#[test]
fn cksum_is_the_one_of_posix() {
    assert_eq!(cksum(b"abc"), "1219131554-3");
    assert_eq!(cksum(b""), "none");
}

/// Every registered agent walks its contract with its stand-in, in the real
/// sandbox backend behind the real proxy.
#[tokio::test(flavor = "multi_thread")]
async fn every_registered_agent_walks_its_contract_in_the_sandbox() {
    let registry = AdapterRegistry::builtin();
    let dir = contract::stand_in_dir();
    for (adapter, caps) in registered(&registry) {
        let stand_in = contract::stand_in(&dir, adapter.id()).unwrap_or_else(|why| panic!("{why}"));
        let Some(walk) = Walk::new(adapter, caps, stand_in) else {
            return;
        };
        walk.run().await;
    }
}

/// A random hex string of `bytes` bytes, different in every process and call.
fn random_hex(bytes: usize) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    while out.len() < bytes * 2 {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_usize(out.len());
        write!(out, "{:016x}", hasher.finish()).unwrap();
    }
    out.truncate(bytes * 2);
    out
}

/// The values of one walk, random each time: what the stand-in must report
/// having read.
struct Values {
    /// `hold.timeout_secs`, which the briefing names.
    hold: u64,
    /// The agent's own key.
    own: String,
    /// The key of the model server.
    model: String,
    /// What the person types in the sign-in (the code, the provider's key).
    marker: String,
    /// The content of [`CONFIG_MARKER`].
    config: String,
}

impl Values {
    fn new() -> Self {
        let hold = 1000 + u64::from_str_radix(&random_hex(2), 16).unwrap() % 8000;
        Self {
            hold,
            own: format!("sk-contract-own-{}", random_hex(12)),
            model: format!("sk-contract-model-{}", random_hex(12)),
            marker: format!("Contract_{}", random_hex(12)),
            config: random_hex(16),
        }
    }
}

/// One agent's walk: its own home, proxy, key store and service.
struct Walk {
    id: &'static str,
    caps: AgentCapabilities,
    recipe: DepotRecipe,
    stand_in: StandInAgent,
    values: Values,
    _dir: tempfile::TempDir,
    _runtime_dir: tempfile::TempDir,
    paths: Paths,
    work: PathBuf,
    net: proxy_stand_in::Net,
    service: SandboxService,
}

impl Walk {
    /// The walk of `adapter`, or `None` (red under `CI`) where this machine
    /// cannot carry it.
    fn new(
        adapter: &dyn AgentAdapter,
        caps: AgentCapabilities,
        stand_in: StandInAgent,
    ) -> Option<Self> {
        let id = adapter.id();
        let recipe = adapter
            .depot_recipe()
            .unwrap_or_else(|| panic!("{id}: no recipe, so no isolated installation"));
        // Short, because the proxy socket's path must fit `sun_path`.
        let dir = tempfile::Builder::new()
            .prefix("hum201")
            .tempdir_in("/tmp")
            .expect("a temporary directory");
        let runtime_base = if Path::new("/dev/shm").is_dir() {
            "/dev/shm"
        } else {
            "/tmp"
        };
        let runtime_dir = tempfile::Builder::new()
            .prefix("hum201r")
            .tempdir_in(runtime_base)
            .expect("a temporary runtime directory");
        let home = dir.path().join("home");
        let runtime = runtime_dir.path().join("r");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
        // No program of this machine's user on `PATH`: the adapter must find
        // only the depot's.
        let paths = Paths::new(
            Env::from_process()
                .with("PATH", "/usr/bin:/bin")
                .with("HOME", home.to_string_lossy())
                .with("XDG_RUNTIME_DIR", runtime.to_string_lossy())
                .with("XDG_CONFIG_HOME", home.join(".config").to_string_lossy())
                .with("XDG_DATA_HOME", home.join(".local/share").to_string_lossy()),
        );
        if !proxy_stand_in::usable(&paths) {
            return None;
        }
        let profiles = paths.profiles_dir().join("sandbox");
        std::fs::create_dir_all(&profiles).unwrap();
        let bundled =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../profiles/sandbox/default.toml");
        std::fs::copy(&bundled, profiles.join("default.toml")).unwrap();
        let work = home.join("project");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(paths.config_path().parent().unwrap()).unwrap();

        // Never the keyring of the machine running the tests: the `0600`
        // files under the data directory.
        let values = Values::new();
        let keys = KeyStore::for_paths(&paths).with_secret_tool(None);
        keys.store(&ApiKey::new(&values.model).unwrap())
            .expect("the model server's key is stored");
        keys.store_named(id, &ApiKey::new(&values.own).unwrap())
            .expect("the agent's own key is stored");

        let session = SessionId::new();
        let net = proxy_stand_in::Net::start(&paths, session, HOLD_SECS, |_, _, _| None);
        let known = Box::leak(Box::new([stand_in_known(
            &adapter.descriptor().known,
            &recipe,
        )]));
        write_config(&paths, id, &caps, values.hold, Phase::Base);
        let resolved = humanitl_config::resolve(
            &humanitl_config::ProfileSelection::default(),
            None,
            paths.env(),
            &[],
        )
        .unwrap_or_else(|found| panic!("{id}: config.toml resolves: {found:?}"));
        let service = SandboxService::new(
            // Reads `config.toml` afresh on every start, like the daemon.
            SessionResolver::new(paths.clone(), resolved),
            session,
            SandboxPorts::none()
                .with_rules(Arc::clone(&net.rules))
                .with_settings(Arc::clone(&net.settings))
                .with_keys(keys)
                .with_depot_agents(known),
        );
        Some(Self {
            id,
            caps,
            recipe,
            stand_in,
            values,
            _dir: dir,
            _runtime_dir: runtime_dir,
            paths,
            work,
            net,
            service,
        })
    }

    async fn run(&self) {
        self.install().await;
        if self.recipe.login_run.is_some() {
            self.sign_in().await;
        }
        for round in 1..=2 {
            self.session(&format!("session {round}"), &self.wants(Phase::Base))
                .await;
        }
        if self.stand_in.covers(contract::OWN_KEY_CAP) && !self.own_key_from_the_start() {
            self.configure(Phase::OwnKey);
            self.session("with its own key", &self.wants(Phase::OwnKey))
                .await;
        }
        if self.stand_in.covers(contract::OWN_INFERENCE) {
            self.configure(Phase::OwnInference);
            self.session("with its own providers", &self.wants(Phase::OwnInference))
                .await;
        }
        if self.stand_in.covers(contract::TOKEN_SIGN_IN)
            || self.stand_in.covers(contract::CREDENTIAL_FILE)
        {
            self.configure(Phase::Base);
            self.log_out();
            self.session("after the logout", &self.wants(Phase::LoggedOut))
                .await;
        }
    }

    fn own_key_from_the_start(&self) -> bool {
        own_key_from_the_start(&self.caps)
    }

    fn configure(&self, phase: Phase) {
        write_config(&self.paths, self.id, &self.caps, self.values.hold, phase);
    }

    /// What a session in `phase` must report, line by line; the briefing is
    /// checked apart ([`Walk::expect`]).
    fn wants(&self, phase: Phase) -> Vec<(&'static str, String)> {
        let covers = |cap| self.stand_in.covers(cap);
        let mut wants = Vec::new();
        if covers(contract::CONFIG_DIR) {
            wants.push(("config-dir", cksum(self.values.config.as_bytes())));
        }
        if covers(contract::UPDATE_OFF) {
            let pairs: Vec<String> = self
                .recipe
                .update_off
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            wants.push(("update-off", pairs.join(" ")));
        }
        if covers(contract::TOKEN_SIGN_IN) {
            let prefix = self.caps.token_sign_in.expect("a token sign-in").prefix;
            let token = format!("{prefix}{}", self.values.marker);
            let seen = match phase {
                // The own key wins over the token; after the logout there is
                // none.
                Phase::OwnKey | Phase::LoggedOut => "none".to_owned(),
                Phase::Base | Phase::OwnInference => cksum(token.as_bytes()),
            };
            wants.push(("token", seen));
        }
        if covers(contract::CREDENTIAL_FILE) {
            let seen = if phase == Phase::LoggedOut {
                "none".to_owned()
            } else {
                cksum(&self.stored_credential())
            };
            wants.push(("credential-file", seen));
        }
        if covers(contract::OWN_KEY_CAP) {
            let own = self.own_key_from_the_start() || phase == Phase::OwnKey;
            wants.push((
                "own-key",
                if own {
                    cksum(self.values.own.as_bytes())
                } else {
                    "none".to_owned()
                },
            ));
        }
        if covers(contract::MODEL_SERVER) {
            wants.push((
                "model-key",
                if phase == Phase::OwnInference {
                    "none".to_owned()
                } else {
                    cksum(self.values.model.as_bytes())
                },
            ));
        }
        wants
    }

    /// The credential file as the depot keeps it.
    fn stored_credential(&self) -> Vec<u8> {
        let file = self.recipe.credential_file.expect("a credential file");
        let name = humanitl_sandbox::agent::depot::recipe::credential_name(file);
        let stored = Depot::of(&self.paths, self.id).credentials_dir().join(name);
        std::fs::read(&stored)
            .unwrap_or_else(|why| panic!("{}: {} is stored: {why}", self.id, stored.display()))
    }

    /// Step 1: the install in its maintenance run, from the stand-in
    /// installer at the address of the real recipe; then the marker in the
    /// depot's configuration directory.
    async fn install(&self) {
        let id = self.id;
        let vendor = stand_in_vendor(&self.recipe);
        let url = match vendor.source {
            VendorSource::Script { url, .. } => url,
            VendorSource::Npm { .. } => unreachable!("replaced by a script"),
        };
        self.net.stand_in.serve(
            url,
            installer_script(&vendor, &self.stand_in.text).as_bytes(),
        );
        self.service
            .maintain(id, MaintenanceTask::Install, None)
            .await
            .unwrap_or_else(|found| panic!("{id}: the install starts: {found:?}"));
        let done = self.outcome().await;
        assert_eq!(done.state, "done", "{id}: {:?}", done.diagnostics);
        assert_eq!(done.version, contract::VERSION, "{id}");
        assert!(
            self.net
                .stand_in
                .requests()
                .contains(&url.trim_start_matches("https://").to_owned()),
            "{id}: {:?}",
            self.net.stand_in.requests()
        );
        let depot = Depot::of(&self.paths, id);
        let installed = depot
            .installed()
            .unwrap_or_else(|found| panic!("{id}: the depot is installed: {found:?}"));
        assert_eq!(installed.version, contract::VERSION, "{id}");
        if self.stand_in.covers(contract::CONFIG_DIR) {
            let marker = depot.config_dir().join(CONFIG_MARKER);
            std::fs::write(&marker, &self.values.config).unwrap();
            std::fs::set_permissions(&marker, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    }

    /// Step 2: the sign-in in its declared form.
    async fn sign_in(&self) {
        let id = self.id;
        let login = self.recipe.login_run.expect("a login run");
        let started = self
            .service
            .maintain(id, MaintenanceTask::Login, None)
            .await
            .unwrap_or_else(|found| panic!("{id}: the sign-in starts: {found:?}"));
        assert_eq!(started.state, "running", "{id}");
        let input = self.stand_in.login_input();
        if !input.is_empty() {
            let typed = input.iter().fold(String::new(), |mut typed, line| {
                typed.push_str(&line.replace("{marker}", &self.values.marker));
                typed.push('\n');
                typed
            });
            let mut written = false;
            for _ in 0..100 {
                if let Ok(terminal) = self.service.terminal(&started.sandbox_id)
                    && terminal.write(typed.as_bytes()).is_ok()
                {
                    written = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert!(written, "{id}: the terminal of the sign-in took no input");
        }
        let done = self.outcome().await;
        assert_eq!(done.state, "done", "{id}: {:?}", done.diagnostics);
        assert_eq!(done.task, "login", "{id}");
        // A flow with a browser shows an address of a declared sign-in host
        // to open.
        if matches!(
            self.caps.login_flow,
            Some(LoginFlow::PastedCode | LoginFlow::DeviceCode)
        ) {
            let hosts: Vec<&str> = login.hosts.iter().map(|host| host.host).collect();
            assert!(
                done.login_urls.iter().any(|url| url.openable
                    && hosts
                        .iter()
                        .any(|host| url.url.starts_with(&format!("https://{host}/")))),
                "{id}: {:?}",
                done.login_urls
            );
        }
        if self.stand_in.covers(contract::TOKEN_SIGN_IN) {
            assert!(
                humanitl_sandbox::agent::depot::sign_in::record(&self.paths, id).is_some(),
                "{id}: the token is stored"
            );
        }
        if self.stand_in.covers(contract::CREDENTIAL_FILE) {
            assert!(!self.stored_credential().is_empty(), "{id}");
        }
        self.wait_until_free(id).await;
    }

    /// Step 5: `humanitl agents logout <id>`, through the RPC's answer.
    fn log_out(&self) {
        humanitl_ipc::agents::answer(
            &self.paths,
            &humanitl_config::agents::SourceLock::none(),
            None,
            &self.service.credential_keys(),
            Some(v1::agents_request::Op::Logout(v1::agents_request::Agent {
                agent: self.id.to_owned(),
                ..v1::agents_request::Agent::default()
            })),
        )
        .unwrap_or_else(|found| panic!("{}: the sign-in is removed: {found:?}", self.id));
    }

    /// One session of the depot program; asserts the briefing and `wants`.
    async fn session(&self, what: &str, wants: &[(&str, String)]) {
        let id = self.id;
        // Like a client: a start whose inference leaves this machine and was
        // never confirmed answers `LLM_011` with the provider in its status;
        // the person confirms, and the next start carries that (HUM-516).
        let first = self.attempt(None).await;
        let (output, found) = match first.unconfirmed {
            Some(cloud) => {
                let again = self
                    .attempt(Some(v1::CloudNoticeFor {
                        agent: cloud.agent,
                        provider: cloud.provider,
                    }))
                    .await;
                (again.output, again.found)
            }
            None => (first.output, first.found),
        };
        let seen: Vec<&str> = output
            .lines()
            .filter_map(|line| line.trim_end().strip_prefix("contract: "))
            .collect();
        // One line: CI shows only the first line of a failure.
        let context = format!("{id}, {what}: seen={seen:?} found={found:?}");
        assert!(seen.contains(&"ready"), "{context}");
        let briefing = seen
            .iter()
            .find_map(|line| line.strip_prefix("briefing "))
            .unwrap_or_else(|| panic!("no briefing line; {context}"));
        assert!(
            briefing
                .split(' ')
                .any(|number| number == self.values.hold.to_string()),
            "the briefing does not name hold.timeout_secs = {}; {context}",
            self.values.hold
        );
        for (line, value) in wants {
            let want = format!("{line} {value}");
            assert!(seen.contains(&want.as_str()), "no line {want:?}; {context}");
        }
        for secret in [&self.values.own, &self.values.model, &self.values.marker] {
            assert!(
                !output.contains(secret.as_str()),
                "a secret in the output; {context}"
            );
        }
        eprintln!("contract {id}, {what}: {}", seen.join(", "));
    }

    /// One start with this confirmation of the cloud notice, read to its end.
    async fn attempt(&self, acknowledge: Option<v1::CloudNoticeFor>) -> Attempt {
        let id = self.id;
        let request = v1::SandboxRequest {
            op: Some(v1::sandbox_request::Op::Start(v1::sandbox_request::Start {
                profile: "default".to_owned(),
                work_dir: self.work.display().to_string(),
                work_mode: "rw".to_owned(),
                command: vec![self.recipe.program.to_owned()],
                sandbox_mode: "direct".to_owned(),
                acknowledge_cloud_inference: acknowledge,
                ..v1::sandbox_request::Start::default()
            })),
        };
        let mut stream = self.service.stream(request);
        let mut output = Vec::new();
        let mut found = Vec::new();
        let mut unconfirmed = None;
        let read = tokio::time::timeout(Duration::from_secs(120), async {
            while let Some(event) = stream.next().await {
                match event.event {
                    Some(v1::sandbox_event::Event::Output(chunk)) => output.extend(chunk.data),
                    Some(v1::sandbox_event::Event::Diagnostic(diagnostic)) => {
                        found.push(format!("{} {}", diagnostic.code, diagnostic.why));
                    }
                    Some(v1::sandbox_event::Event::Status(status))
                        if found.iter().any(|seen| seen.starts_with("LLM_011 "))
                            && status.cloud_inference.is_some() =>
                    {
                        unconfirmed = status.cloud_inference;
                    }
                    Some(v1::sandbox_event::Event::Exit(_)) => break,
                    _ => {}
                }
            }
        })
        .await;
        assert!(read.is_ok(), "{id}: the session did not end");
        self.wait_until_free(id).await;
        Attempt {
            output: String::from_utf8_lossy(&output).into_owned(),
            found,
            unconfirmed,
        }
    }

    /// Waits until the maintenance run of this agent has ended.
    async fn outcome(&self) -> v1::AgentMaintenance {
        for _ in 0..600 {
            if let Some(run) = self.service.maintenance_runs().get(self.id)
                && run.state != "running"
            {
                return run.clone();
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        panic!(
            "{}: the maintenance run did not end within two minutes",
            self.id
        );
    }

    /// Waits until the service can start again.
    async fn wait_until_free(&self, id: &str) {
        for _ in 0..300 {
            if self.service.can_start() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{id}: the sandbox did not end within 30 seconds");
    }
}

/// Whether the agent's only access is its own key (no sign-in, no model
/// server): then every session starts with it.
fn own_key_from_the_start(caps: &AgentCapabilities) -> bool {
    caps.login_flow == Some(LoginFlow::ApiKeyOnly) && !caps.needs_model_server
}

/// Writes `config.toml` of the walk of `id` for `phase`.
fn write_config(paths: &Paths, id: &str, caps: &AgentCapabilities, hold: u64, phase: Phase) {
    use std::fmt::Write as _;
    let mut text = format!("[agent]\nadapter = \"{id}\"\n\n[agents.{id}]\nsource = \"depot\"\n");
    if own_key_from_the_start(caps) || phase == Phase::OwnKey {
        writeln!(text, "api_key_ref = \"file:{id}\"").unwrap();
    }
    if phase == Phase::OwnInference {
        text.push_str("inference = \"own\"\n");
    }
    if caps.needs_model_server {
        writeln!(
            text,
            "\n[llm]\nendpoint = \"{ENDPOINT}\"\nmodels = [\"contract-model\"]\n\
             api_key_ref = \"file:llm\""
        )
        .unwrap();
    }
    writeln!(text, "\n[hold]\ntimeout_secs = {hold}").unwrap();
    std::fs::write(paths.config_path(), text).unwrap();
}

/// What one start brought.
struct Attempt {
    output: String,
    found: Vec<String>,
    /// The cloud inference the start refused as unconfirmed (`LLM_011`).
    unconfirmed: Option<v1::CloudInference>,
}

/// Which `config.toml` a session gets, and what it must find.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The agent from the depot with the access it declares first.
    Base,
    /// Its own key besides (`agents.<id>.api_key_ref`).
    OwnKey,
    /// Its own providers (`agents.<id>.inference = "own"`).
    OwnInference,
    /// After `agents logout`.
    LoggedOut,
}

/// The agent as the depot of this walk knows it: the real recipe, its
/// install through the vendor's installer at the real address. A verified
/// recipe is left out (its anchors have tests of their own), and an npm
/// package becomes a script on the registry's host that writes the same
/// files.
fn stand_in_known(real: &KnownAgent, recipe: &DepotRecipe) -> KnownAgent {
    KnownAgent {
        recipe: Some(DepotRecipe {
            install: None,
            install_refused: Some("the contract test takes the vendor's installer"),
            vendor: Some(stand_in_vendor(recipe)),
            ..*recipe
        }),
        ..*real
    }
}

/// The vendor's installer of `recipe`, with a script in place of an npm
/// package.
fn stand_in_vendor(recipe: &DepotRecipe) -> VendorInstaller {
    let vendor = recipe.vendor.unwrap_or_else(|| {
        panic!(
            "{}: no vendor's installer, so the contract test cannot install it",
            recipe.program
        )
    });
    match vendor.source {
        VendorSource::Script { .. } => vendor,
        VendorSource::Npm { .. } => VendorInstaller {
            source: VendorSource::Script {
                url: npm_stand_in_url(recipe.program),
                shell: "sh",
                args: &[],
                version_args: None,
            },
            host_programs: NPM_STAND_IN_PROGRAMS,
            hosts: NPM_STAND_IN_HOSTS,
            ..vendor
        },
    }
}

/// The host programs of the script in place of an npm package.
const NPM_STAND_IN_PROGRAMS: &[HostProgram] =
    &[HostProgram::always("curl"), HostProgram::always("sh")];

/// The host of the script in place of an npm package: the registry's.
const NPM_STAND_IN_HOSTS: &[InstallHost] = &[InstallHost {
    host: "registry.npmjs.org",
    evidence: "the stand-in registry of the contract test",
}];

/// Where the script in place of an npm package lies.
fn npm_stand_in_url(program: &str) -> &'static str {
    Box::leak(
        format!("https://registry.npmjs.org/-/contract-201/{program}/install.sh").into_boxed_str(),
    )
}

/// The installer the stand-in server hands out: it writes the stand-in
/// program where the installer of the recipe puts the program, and the
/// version file where the recipe reads it.
fn installer_script(vendor: &VendorInstaller, program: &str) -> String {
    assert!(
        !program.contains("\nCONTRACT_STAND_IN_201\n"),
        "the stand-in contains the end marker of its here-document"
    );
    let mut script = format!(
        "set -eu\nprogram=\"$HOME/{path}\"\nmkdir -p \"$(dirname \"$program\")\"\n\
         cat > \"$program\" <<'CONTRACT_STAND_IN_201'\n{program}CONTRACT_STAND_IN_201\n\
         chmod 0755 \"$program\"\n",
        path = vendor.program,
    );
    if let VendorVersion::File { path, .. } = vendor.version {
        use std::fmt::Write as _;
        writeln!(
            script,
            "mkdir -p \"$(dirname \"$HOME/{path}\")\"\n\
             printf '{{\"version\":\"{version}\"}}\\n' > \"$HOME/{path}\"",
            version = contract::VERSION
        )
        .unwrap();
    }
    script
}
