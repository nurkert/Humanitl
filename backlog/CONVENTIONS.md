# Konventionen für Issue-Spezifikationen

Dieses Dokument ist die gemeinsame Sprache aller Issue-Dateien unter `backlog/`. Jede Spezifikation verwendet ausschließlich die hier festgelegten Namen. Wer ein Issue umsetzt, liest zuerst `BACKLOG.md` (Abschnitte 2 bis 6), dann dieses Dokument, dann das Issue.

## 1. Issue-Template

Jedes Issue hat exakt diese Abschnitte in dieser Reihenfolge. Leere Abschnitte werden mit „keine" gefüllt, nicht weggelassen.

```
## HUM-xxx · Titel
Sprint: N · Größe: S|M|L · Abhängigkeiten: HUM-aaa, HUM-bbb · Blockiert: HUM-ccc

### Kontext
Warum es dieses Issue gibt, welche Entscheidung aus BACKLOG.md es umsetzt (ADR-Nummer), welches Nutzerproblem es löst.

### Ziel
Ein Absatz, der beschreibt, was nach Abschluss existiert und funktioniert. Aus Sicht eines Nutzers oder eines aufrufenden Moduls.

### Nicht-Ziel
Was ausdrücklich nicht Teil dieses Issues ist, auch wenn es naheliegt. Verweis auf das Issue, das es später macht.

### Betroffene Pfade
Liste der Dateien und Verzeichnisse, die angelegt oder geändert werden. Neue Dateien mit (neu).

### Spezifikation
Der technische Kern. Signaturen, Typen, Proto-Messages, CLI-Syntax, Config-Schlüssel, Dateiformate, Zustandsübergänge, Fehlercodes. Code-Blöcke in der Zielsprache. Keine Prosa, wo ein Typ reicht.

### Schritte
Nummerierte Reihenfolge der Umsetzung. Jeder Schritt endet in einem prüfbaren Zwischenzustand (kompiliert, Test grün, Befehl liefert X).

### Tests
Konkrete Testfälle mit Name, Eingabe, erwartetem Ergebnis. Unit, Integration, Escape, Widget, Golden, e2e je nach Ebene.

### Akzeptanzkriterien
Checkliste. Jeder Punkt ist mit einem Befehl oder einem Blick verifizierbar. Kein „funktioniert gut".

### Fallstricke
Bekannte Fehlerquellen, Randfälle, Sicherheitsfallen, Dinge, die ein Modell typischerweise falsch macht.

### Referenzen
BACKLOG.md-Abschnitte, ADRs, externe Quellen mit URL.
```

## 2. Sprache und Stil

- Prosa Deutsch. Bezeichner, Dateinamen, Befehle, Fehlermeldungen im Code Englisch.
- UI-Strings werden nie im Code hart verdrahtet, sondern als ARB-Schlüssel (`en` Quelle, `de` Übersetzung) benannt.
- Commit-Präfixe: `feat`, `fix`, `test`, `docs`, `chore`, `refactor`, gefolgt von Scope in Klammern, z. B. `feat(rules): label glob matching`.

## 3. Kanonische Namen

### 3.1 Crates (Cargo-Workspace unter `daemon/`)

| Crate | Pfad | Darf abhängen von |
|---|---|---|
| `humanitl-core` | `daemon/crates/core-types` | nichts intern |
| `humanitl-config` | `daemon/crates/config` | core |
| `humanitl-rules` | `daemon/crates/rules` | core |
| `humanitl-findings` | `daemon/crates/findings` | core |
| `humanitl-recorder` | `daemon/crates/recorder` | core |
| `humanitl-audit` | `daemon/crates/audit` | core |
| `humanitl-audit-log` | `daemon/crates/audit-log` | core, audit; Adapter des Audit-Logs: Schreiber, Datei der Kette und des Schlüssels (HUM-155) |
| `humanitl-sandbox` | `daemon/crates/sandbox` | core, config |
| `humanitl-catalog` | `daemon/crates/catalog` | core |
| `humanitl-proxy` | `daemon/crates/proxy` | core, rules, findings, recorder |
| `humanitl-ipc` | `daemon/crates/ipc` | alle oben; einzige Crate mit Protobuf |
| `humanitld` | `daemon/bin/humanitld` | alle |
| `humanitl` (CLI) | `daemon/bin/humanitl` | core, config, ipc (als Client); audit und audit-log für `audit verify --file` und `audit export --file`, die eine lokale Kette ohne Daemon lesen (HUM-070, HUM-155) |
| `humanitl-xtask` | `daemon/xtask` | Hilfs-Crate (`cargo xtask docs`), außerhalb der Abhängigkeitsregeln, nie Laufzeitcode |
| `humanitl-shim` | `daemon/bin/humanitl-shim` | nur libc, seccompiler; kein tokio. Startet die Bridges aus dem Profil, wendet dann seccomp an (`socket`/`socketpair` nur für `allow_families`, sonst EPERM; `deny_syscalls` EPERM; `PR_SET_NO_NEW_PRIVS`; TSYNC), dann `execvp` |

Rust: stable, Edition 2024, `tokio` (multi-thread), `tonic` + `prost`, `hudsucker` 0.25 mit Features `rcgen-ca`, `rustls-client`, `http2`, `rusqlite` (bundled) + `refinery`, `seccompiler`, `clap` (derive), `serde` + `toml` + `serde_yaml`, `schemars`, `thiserror`, `tracing` + `tracing-subscriber` (json), `uuid` (v7), `dashmap`, `globset`, `regex`, `idna`, `psl`, `sha2`, `hmac`, `zeroize`.

### 3.2 Kerntypen (`humanitl-core`)

```rust
pub struct FlowId(Uuid);      // v7
pub struct RuleId(Uuid);
pub struct SessionId(Uuid);
pub struct SandboxId(Uuid);
pub struct BodyRef { pub sha256: [u8; 32], pub size: u64, pub inline: Option<Bytes> }

pub enum FlowState {
    Received,
    Analyzed { findings: Vec<Finding> },
    Held { deadline: Instant },
    Decided(Decision),
    Forwarded,
    Responded { status: u16 },
    Failed { error: UpstreamError },   // nach Decided(Allow*) oder Forwarded: DNS, Connect, TLS, PrivateAddress, UpstreamTimeout
    Recorded,
}
pub enum UpstreamError { Dns, Connect, Tls, PrivateAddress(IpAddr), Timeout }
pub enum Decision { Allow, AllowEdited { request: HttpRequest }, Block { reason: BlockReason }, TimedOut }
pub enum BlockReason { User, Rule(RuleId), Timeout, BodyCap, AuthorityMismatch, NoRoute, HoldMemory, HoldMaxFlows, ClientTimeout, PrivateAddress, Secret, ClientAborted }
// HTTP-Status je Grund: User/Rule/AuthorityMismatch/PrivateAddress 403, BodyCap 413, Timeout 504, HoldMemory/HoldMaxFlows 503, Upstream-Fehler (Failed) 502
pub enum Decision { Allow, AllowEdited { request: HttpRequest }, Block { reason: BlockReason, note: Option<String> }, TimedOut }   // ersetzt die Zeile oben

pub enum FlowEvent { Received{..}, Analyzed{..}, Held{..}, Decided{..}, Forwarded{..}, ResponseHeaders{..}, ResponseChunk{..}, Recorded{..}, TimedOut{..}, Lagged{ n: u64 } }

pub struct HttpRequest { pub method: Method, pub scheme: Scheme, pub authority: Authority, pub path_and_query: String, pub headers: HeaderMap, pub body: BodyRef, pub version: Version }
pub struct Authority { pub host: HostName, pub port: u16 }   // HostName ist normalisiert (A-Label, lowercase, ohne trailing dot) oder IpLiteral
pub enum HostName { Dns(String), Ip(IpAddr) }

pub struct Finding { pub kind: FindingKind, pub span: Range<usize>, pub location: FindingLocation, pub tier: Tier, pub value_hash: [u8; 32], pub display_prefix: String }
pub enum FindingLocation { Header(HeaderName), Query, Body }
pub enum Tier { Checksum, Regex, UserTerm }
pub enum FindingKind { ApiKey(String), Jwt, Email, Iban, CreditCard, Phone, Ipv4, UserTerm(String), Custom(String) }

pub struct Diagnostic { pub code: DiagnosticCode, pub severity: Severity, pub title: String, pub why: String, pub fix: Option<FixAction>, pub docs: Option<Url> }
pub enum Severity { Info, Warning, Error, Blocking }
pub enum FixAction { SetEnv { key, value }, AddRule(Rule), InstallService, ChangeSetting { key, value }, EditSetting { key }, CopyCommand(String), OpenUrl(Url), RemountReadOnly(PathBuf) }
pub struct DiagnosticCode(pub &'static str);   // Schema: BEREICH_NNN, z. B. SANDBOX_001, TLS_003, LLM_002, DAEMON_001
```

Übergänge: `impl FlowState { pub fn on(self, t: Transition) -> Result<(FlowState, FlowEvent), InvalidTransition> }`. `Transition` ist die Eingabe (Analyze, Hold, Decide, Forward, Respond, Record, Timeout), `FlowEvent` die daraus abgeleitete Ausgabe (Abgleich: Event ist Output, nicht Input). Erlaubt genau: Received→Analyzed→Held→Decided→Forwarded→Responded→Recorded, Held→Decided(TimedOut)→Recorded, Decided(Block)→Recorded, Analyzed→Decided (Regel-Auto-Entscheidung, überspringt Held), Decided(Allow|AllowEdited)→Failed, Forwarded→Failed, Failed→Recorded. Alles andere `InvalidTransition { from, transition }`.

### 3.3 Regeln (Typen in `humanitl-core::rule`, Parser und Auswertung in `humanitl-rules`)

```yaml
# rules.yaml
version: 1
rules:
  - id: 018f...            # UUIDv7, optional beim Anlegen
    action: allow | block | ask | redact
    match:
      host: "*.github.com"   # Label-Glob; "**.github.com" = Apex + alle Subdomains; ohne Stern = exakt
      method: [GET, HEAD]    # optional, Liste
      path: "/repos/**"      # optional, Glob; "~^/v[0-9]+/" = Regex
      scheme: https          # optional
      port: 443              # optional
      upgrade: websocket     # optional; nur dann matcht ein WebSocket-Upgrade
    expires: never | session | "2026-09-03T10:00:00Z"
    stream: false            # nur relevant für Bodies über Cap
    allow_private: false     # true erlaubt Zieladressen in RFC-1918/Loopback/Link-Local/CGNAT; LLM-Passthrough setzt es
    created_from: <FlowId>   # optional
    bundled: false
    note: "…"
```

```rust
pub struct Rule { pub id: RuleId, pub action: Action, pub matcher: Matcher, pub expires: Expiry, pub stream: bool, pub created_from: Option<FlowId>, pub bundled: bool, pub note: Option<String> }
pub enum Action { Allow, Block, Ask, Redact }
pub enum Expiry { Never, Session(SessionId), At(DateTime<Utc>) }
pub struct RuleSet { rules: Vec<Rule> }        // geordnet, first match wins
impl RuleSet { pub fn evaluate(&self, req: &RequestKey, now: DateTime<Utc>, session: SessionId) -> Verdict }
pub struct RequestKey<'a> { pub host: &'a HostName, pub method: &'a Method, pub path: &'a str, pub scheme: Scheme, pub port: u16, pub upgrade: Option<Upgrade> }
pub enum Verdict { Matched { rule: RuleId, action: Action }, Default /* = Ask */ }
```

Glob-Semantik auf Labels: `*` genau ein Label, `**` ein oder mehr Labels, `**.example.com` matcht zusätzlich `example.com` selbst. Vergleich nach Normalisierung (`idna::domain_to_ascii`, lowercase, trailing dot entfernt). `HostName::Ip` matcht nie einen Host-Glob, nur eine Regel mit `host: "ip:192.168.1.50"` oder `host: "cidr:192.168.0.0/16"`. Unbekannte Methoden führen zu `Ask`. `upgrade: Some(WebSocket)` matcht nur Regeln mit `upgrade: websocket`, sonst `Ask`.

### 3.4 Sandbox (`humanitl-sandbox`)

```rust
pub trait SandboxBackend: Send + Sync {
    fn name(&self) -> &'static str;                                   // "bwrap", "seatbelt"
    fn isolation(&self) -> IsolationLevel;
    fn disposable_support(&self, request: &PlanRequest<'_>) -> Result<(), Diagnostic>;
    fn plan(&self, request: &PlanRequest<'_>) -> Result<LaunchPlan, Diagnostic>;
    fn launch(&self, plan: &LaunchPlan) -> Result<SandboxHandle, Diagnostic>;
    fn isolation_check(&self, handle: &SandboxHandle) -> Vec<CheckResult>;
}
pub enum Backend { Bwrap(BwrapBackend), #[cfg(target_os = "macos")] Seatbelt(SeatbeltBackend) }  // was Daemon und CLI halten; Backend::detect(name, paths), Backend::fallback(name, paths)
pub enum IsolationLevel { Policy, Namespaces, Kernel }                // geordnet, as_str: "policy", "namespaces", "kernel"
pub struct PlanRequest<'a> { pub profile: &'a SandboxProfile, pub session: &'a SessionContext, pub options: &'a LaunchOptions }
pub struct LaunchOptions { pub stdio: StdioMode, pub output_sink: Option<OutputSink>, pub report_timeout: Option<Duration>, pub approved_work_dir: Option<PathBuf>, pub expected_work_inode: Option<(u64, u64)>, pub disposable: Option<DisposableLayer>, pub session_ro: Vec<(PathBuf, PathBuf)> }
pub enum DisposableLayer { Overlay(OverlayDirs), Clone(PathBuf) }    // bwrap nimmt das Overlay, Seatbelt den Klon
pub struct LaunchPlan { pub argv: Vec<OsString>, pub env: Vec<(String, String)>, pub fds: Vec<(RawFd, RawFd)> }  // argv ist vollständig, wird im UI angezeigt
pub struct CheckResult { pub check: IsolationCheck, pub passed: bool, pub evidence: String, pub diagnostic: Option<Diagnostic> }
pub enum IsolationCheck { NoNetworkInterface, SingleSocket, SeccompActive }
```

Seit HUM-428 kennt außerhalb von `daemon/crates/sandbox` kein Aufrufer die konkreten Typen `BwrapBackend` oder `SeatbeltBackend`, außer Tests, die genau ein Backend prüfen. Was ein Start außer Profil und Sitzung braucht, steht in `LaunchOptions` und nicht in Builder-Methoden eines Backends. Die Frist des Berichts (`report_timeout`) reist mit dem Plan in das `SandboxHandle`, damit `isolation_check` unter den Bedingungen des Starts prüft. `PLATFORM_BACKEND_NAME` ist nur noch der Name, für den `sandbox.backend = "auto"` steht.

Profil `profiles/sandbox/default.toml`:

```toml
[sandbox]
backend = "bwrap"
hostname = "sandbox"
[mounts]
work = { dst = "/work", mode = "rw" }          # src kommt aus Session
ro = ["/usr", "/etc/ssl", "/etc/alternatives"]
tmpfs = ["/tmp", "/dev/shm", "/work/.git/hooks", "/work/.vscode", "/work/.idea"]
masked_files = ["/work/.envrc", "/work/.git/config"]
[network]
proxy_socket_dst = "/run/humanitl/proxy.sock"
proxy_port = 3128
# Bridges, die der Shim vor seccomp startet. Richtung "in": Sandbox-TCP -> Host-UDS (Proxy).
# Richtung "out": Host verbindet UDS in der Sandbox -> Sandbox-TCP (später Browser-CDP, Profil browser).
bridges = [ { name = "proxy", dir = "in", listen = "127.0.0.1:3128", socket = "/run/humanitl/proxy.sock" } ]
[seccomp]
# Erlaubte Socket-Familien nach dem Bridge-Start. AF_INET/AF_INET6 sind immer nötig (Loopback zum Proxy);
# das Netz-Namespace hat nur lo, darum ist das sicher. AF_UNIX nur im Profil "browser" (Chromium-IPC).
allow_families = ["AF_INET", "AF_INET6"]
allow_types = ["SOCK_STREAM"]          # SOCK_DGRAM/SOCK_RAW immer EPERM (arg1 & 0xff); Profil browser ergänzt AF_UNIX und SOCK_DGRAM für Chromium
deny_syscalls = ["ptrace", "io_uring_setup", "io_uring_enter", "io_uring_register", "process_vm_readv", "process_vm_writev", "pidfd_getfd", "keyctl", "add_key", "request_key"]
[env]
HTTP_PROXY = "http://127.0.0.1:3128"
HTTPS_PROXY = "http://127.0.0.1:3128"
NO_PROXY = ""
SSL_CERT_FILE = "/etc/humanitl/ca.crt"
# ... vollständiges Env-Kit siehe HUM-014
```

Pfade in der Sandbox: Proxy-Socket `/run/humanitl/proxy.sock`, CA `/etc/humanitl/ca.crt`, Projekt `/work`, Shim `/usr/local/bin/humanitl-shim`. Auf dem Host: Proxy-Socket `$XDG_RUNTIME_DIR/humanitl/proxy/proxy.sock` (Verzeichnis 0700), gRPC-Socket `$XDG_RUNTIME_DIR/humanitl/daemon.sock` (0600), CA `$XDG_DATA_HOME/humanitl/ca/ca.key` (0600) und `ca.crt`, Datenbank `$XDG_DATA_HOME/humanitl/humanitl.db`, Blobs `$XDG_DATA_HOME/humanitl/blobs/<hex[0..2]>/<sha256-hex>`, Audit `$XDG_DATA_HOME/humanitl/audit/audit.jsonl`, Config `$XDG_CONFIG_HOME/humanitl/config.toml`, Regeln `$XDG_CONFIG_HOME/humanitl/rules.yaml`, Profile `$XDG_CONFIG_HOME/humanitl/profiles/*.toml`, Projekt-Profil `<projekt>/.humanitl/profile.toml`.

### 3.5 Proxy (`humanitl-proxy`)

Defaults: Hold-Timeout 300 s (`hold.timeout_secs`), Request-Body-Cap 32 MiB (`hold.body_cap_bytes`), Vorschau-Cap 8 MiB (`preview.cap_bytes`), Inline-Blob-Grenze 256 KiB (`recorder.inline_max_bytes`), Broadcast-Kapazität 1024 (`ipc.event_buffer`), Dekompressions-Ratio-Limit 100 (`preview.max_decompress_ratio`). Bei Block antwortet der Proxy an den Client mit `403` und Body `text/plain`:

```
Blocked by Humanitl.
reason: <BlockReason als snake_case>
flow: <FlowId>
host: <host>
```

```rust
pub struct HoldQueue { map: DashMap<FlowId, oneshot::Sender<Decision>> }
impl HoldQueue { pub fn hold(&self, id: FlowId, deadline: Instant) -> impl Future<Output = Decision>; pub fn decide(&self, id: FlowId, d: Decision) -> Result<(), NotHeld> }
```

### 3.6 IPC (`proto/humanitl/v1/humanitl.proto`)

Package `humanitl.v1`, Service `Humanitl`. RPC-Namen und Messages wie BACKLOG.md 3.3. Feld-Konventionen: IDs als `string` (UUID-Text), Zeitstempel `google.protobuf.Timestamp`, Bodies nie inline in Events, nur `BodyRef { bytes sha256; uint64 size; bool truncated }`, Enums mit `_UNSPECIFIED = 0`. Metadata-Header `x-humanitl-token` mit Session-Token aus `$XDG_RUNTIME_DIR/humanitl/token` (0600).

### 3.7 Konfiguration (`humanitl-config`)

```rust
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Config { pub llm: LlmConfig, pub hold: HoldConfig, pub sandbox: SandboxRef, pub agent: AgentRef, pub recorder: RecorderConfig, pub preview: PreviewConfig, pub ipc: IpcConfig, pub ui: UiConfig, pub experimental: Experimental }
```

Jedes Feld hat `#[schemars(description = "…")]` und `#[humanitl(tier = "basic|advanced|expert")]` (eigenes Attribut-Makro oder `#[schemars(extend("x-tier" = "…"))]`). Präzedenz, niedrig nach hoch: eingebaute Defaults, `config.toml` global, Profil global, Profil Projekt, Env `HUMANITL_*` (Pfad mit `__`, z. B. `HUMANITL_HOLD__TIMEOUT_SECS`), CLI-Flag. Jede Auflösung merkt sich die Herkunft (`Origin`) pro Feld für die UI.

Config-Schlüssel (Auszug, verbindlich): `llm.endpoint` (URL), `llm.passthrough_paths` (Default `["/v1/", "/api/"]`), `hold.timeout_secs`, `hold.body_cap_bytes`, `hold.ask_mode` (`ui|terminal|none`), `sandbox.profile`, `sandbox.work_dir`, `sandbox.work_mode` (`ro|rw`), `sandbox.mode` (`auto|direct|disposable`, HUM-350; Vorgabe `auto` seit HUM-357: Wegwerf, wo das System es kann, sonst direkt mit `SANDBOX_033`), `agent.adapter` (`opencode`), `agent.command` (Override), `recorder.inline_max_bytes`, `recorder.retention_days`, `preview.cap_bytes`, `ipc.event_buffer`, `ui.language` (`en|de`), `ui.theme` (`dark|light|system`), `ui.notifications`, `experimental.h2_upstream`. (`ui.sound` und `experimental.ws_hold` sind mit HUM-121 entfallen, siehe 4.25.)

### 3.8 CLI (`humanitl`)

```
humanitl run [--profile NAME] [--work DIR] [--ask ui|terminal|none] [--llm URL] [--backend NAME] [-- CMD...]
humanitl go [AGENT] [--dir PATH] [--disposable|--rw|--ro] [--kernel] [--yes] [--profile NAME] [--backend NAME] [-- CMD...]
humanitl sandbox run [--profile NAME] [--backend NAME] -- CMD...
humanitl sandbox argv [--profile NAME]
humanitl sandbox check
humanitl sandbox backends [--json]
humanitl sandbox attach [--read-only]
humanitl rules list|add|remove|test URL [--json]
humanitl flows list [FILTER] | show ID [--json]
humanitl sessions summary ID [--json]
humanitl audit verify|export [--format jsonl|csv] [--out FILE]
humanitl config get KEY | set KEY VALUE | schema | edit
humanitl daemon install|status|logs
humanitl projects ls | show PATH | proposal [PATH] | clean [PATHS...] [--older-than DAYS] [--include-waiting-changes] [--unassigned] [--yes] | forget PATH [--yes]
humanitl app [PATH]
humanitl settings [--project PATH]
```

`humanitl sessions summary ID` nennt die Sandbox-Kennung eines Laufs, nicht die Sitzung des Daemons: Ein Daemon-Prozess hat genau eine `SessionId`, startet darin aber beliebig viele Sandboxen, und die Zusammenfassung gehört dem Lauf (HUM-043). `ID` ist die Kennung aus der Log-Zeile des Laufs.

Exit-Codes: 0 ok, 1 Nutzerfehler (mit Diagnostic), 2 Daemon nicht erreichbar, 3 Sandbox-Check fehlgeschlagen, 4 Sicherheitsverletzung (z. B. Authority-Mismatch im Test), 10 `rules test` ⇒ block, 11 `rules test` ⇒ ask.

### 3.9 Flutter (`app/`)

Flutter 3.47.2 gepinnt in `app/.fvmrc`; das ist der Pin, den der CI-Job liest (`.github/actions/setup-flutter`). `app/pubspec.yaml` führt die Untergrenze zusätzlich als eigenen Constraint (`flutter: ">=3.47.2"`, `sdk: ^3.13.0`). Der Pin folgt dem neuesten stabilen Flutter; wo ein Paket die Anhebung blockiert, wird das Paket genannt und nicht die Anhebung vertagt. Die Komponentenbibliothek ist `shadcn_flutter`, exakt gepinnt und ausschließlich in `app/packages/ui` importiert (ADR-0009, Abschnitt „Revidiert am 2026-09-04 durch den Projekteigentümer"). Pakete: `flutter_riverpod` 3.x + `riverpod_annotation` + `riverpod_generator`, `freezed` 4.x + `json_serializable`, `grpc` 5.x + `protobuf`, `re_editor`, `xterm2`, `diff_match_patch`, `window_manager`, `file_picker`, `dbus` (Tray und Notification ohne Plugin, HUM-034), `flutter_localizations` + `intl`, `alchemist` (dev). `two_dimensional_scrollables` steht noch aus und wird erst mit dem JSON-Baum entschieden (HUM-030); die History-Tabelle braucht es nicht.

Struktur:

```
app/lib/
  main.dart
  app.dart                         Root, Theme, Router, Shortcuts
  core/ipc/                        DaemonClient (Interface) + GrpcDaemonClient + FakeDaemonClient
  core/ipc/generated/              gitignored
  core/domain/                     Dart-Spiegel der Kerntypen (freezed): Flow, FlowState, Decision, Rule, Finding, Diagnostic
  core/ui/                         Re-Export von packages/ui
  features/<feature>/
    <feature>_screen.dart
    providers/                     riverpod, @riverpod-Generator
    widgets/
    l10n-Schlüssel mit Präfix <feature>_
app/packages/ui/                   Widget-Vokabular auf reinem Flutter: HTokens, HTheme, HButton, HRow, HBadge, HModal, HSheet, HTextField, HSegmented ...
app/l10n/app_en.arb, app_de.arb
app/test/, app/test/goldens/, app/integration_test/
```

Provider-Namen (verbindlich): `daemonClientProvider`, `daemonInfoProvider`, `flowEventsProvider` (StreamProvider), `flowsProvider` (Notifier, Map<FlowId, Flow>), `heldFlowsProvider` (abgeleitet, sortiert nach Deadline), `selectedFlowIdProvider`, `flowBodyProvider(BodyRef)`, `rulesProvider`, `sandboxStatusProvider`, `isolationCheckProvider`, `diagnosticsProvider`, `configProvider`, `catalogProvider`, `draftProvider(FlowId)` (Editor-Entwurf), `pseudonymMapProvider`.

Design-Tokens als `HTokens` (Farben, Typo, Spacing) exakt nach BACKLOG.md Abschnitt 5. Zustandsfarben über `FlowStateColor.of(state)`.

Shortcuts (verbindlich, als `Intent`-Klassen): `AllowIntent` Enter/`A`/Ctrl+F, `BlockIntent` `B`/Ctrl+L, `EditIntent` `E`, `ScopeIntent` `R`, `AllowGroupIntent` Ctrl+Shift+F, `BlockGroupIntent` Ctrl+Shift+L, `NextFlowIntent` `J`/↓, `PrevFlowIntent` `K`/↑, `DurationIntent(n)` `1`/`2`/`3`, `TargetIntent(n)` Shift+1..4, `FilterIntent` `/`, `PaletteIntent` Ctrl+K, `NavIntent(n)` Ctrl+1..5, `ToggleDomainPanelIntent` Ctrl+D, `AddRuleIntent` Ctrl+B, `ToggleRailIntent` Ctrl+Shift+0 (HUM-254, seit HUM-356 mit Shift; die Null gehört der Leiste und ist kein künftiger Bereich), `FocusTerminalIntent` Ctrl+` (HUM-303; die physische Taste links der 1, auf deutscher Belegung Strg+^; mit laufendem Agenten und ohne sichtbares Terminal lässt es das Terminal schweben, HUM-300), `ToggleTerminalFloatIntent` Ctrl+Shift+P (HUM-300; das schwebende Terminal über den Abschnitten), `TerminalZoomIntent(zoom)` Ctrl+Alt++/Ctrl+Alt+=/Ctrl+Alt+Numpad+ größer, Ctrl+Alt+-/Ctrl+Alt+Numpad- kleiner, Ctrl+Alt+0/Ctrl+Alt+Numpad0 Vorgabe (HUM-301, seit HUM-356 mit Alt), `UiScaleIntent(step)` Ctrl++/Ctrl+=/Ctrl+Numpad+ größer, Ctrl+-/Ctrl+Numpad- kleiner, Ctrl+0/Ctrl+Numpad0 auf 100 %, auf macOS auch Cmd (HUM-356; skaliert die ganze Anwendung, auch aus dem Terminal). Nur im Terminal und ohne Intent: `TerminalClipboardActivator` Ctrl+Shift+C kopieren, Ctrl+Shift+V einfügen, auf Apple Cmd+C/Cmd+V (HUM-313; Ctrl+C und Ctrl+V bleiben beim Agenten). Nur im Terminal und seinen Reitern, nur solange sie etwas tun können: `OpenShellIntent` Ctrl+Shift+T (HUM-314; weitere Shell, nur mit `sandbox.exec` und laufender Sitzung), `SwitchTerminalTabIntent(delta)` Ctrl+PageUp/Ctrl+PageDown (HUM-314; ab zwei Reitern, sonst beim Agenten).

### 3.10 Agent-Adapter

```rust
pub trait AgentAdapter: Send + Sync {
    fn id(&self) -> &'static str;                          // "opencode"
    fn command(&self, ctx: &SessionContext) -> Vec<OsString>;
    fn env(&self, ctx: &SessionContext) -> Vec<(String, String)>;
    fn files(&self, ctx: &SessionContext) -> Vec<(PathBuf, Vec<u8>)>;   // in Sandbox anzulegen, z. B. opencode.json
    fn default_rules(&self) -> Vec<Rule>;
    fn llm_passthrough(&self, llm: &LlmConfig) -> Rule;
}
```

### 3.10b Egress (Proxy-Upstream)

```rust
pub trait Egress: Send + Sync { async fn connect(&self, authority: &Authority, resolved: Option<IpAddr>) -> Result<Box<dyn AsyncStream>, Diagnostic>; }
pub struct Direct;   // MVP: TcpStream zu gepinnter IP; später HttpProxy(Url), Socks5h(Url)
```

Kein `TcpStream::connect` im Proxy außerhalb der `Egress`-Implementierungen (CI-Grep in `tools/check-deps.sh`).

### 3.11 Escape-Tests (`tests/escape/`)

Shell-Skripte plus ein Rust-Testrunner. Jeder Test hat eine ID `ESC-1` bis `ESC-5` (BACKLOG.md 4.5), Dateien `esc-1-sockets.sh`, `esc-2-mounts.sh`, `esc-3-egress.sh`, `esc-4-rules.sh`, `esc-5-filesystem.sh`, läuft via `humanitl sandbox run --profile test -- /tests/escape/esc-N-<name>.sh`, schreibt JUnit-XML nach `target/escape/`. Ein Test ist grün, wenn jede Exfiltrationsprobe fehlschlägt und die erwartete Beobachtung eintritt.

### 3.12 Definition of Done (für jedes Issue)

- Alle Akzeptanzkriterien abgehakt, Tests aus dem Issue vorhanden und grün, CI grün.
- Neue Fehlerpfade liefern `Diagnostic` mit `code`, `why`, wo möglich `fix`.
- Neue Config-Felder haben Tier, Beschreibung, Default, stehen in der Schema-Ausgabe.
- Neue UI-Strings in `app_en.arb` und `app_de.arb`.
- Keine `unwrap()`/`expect()` außerhalb von Tests und `main`, keine `Err(String)`.
- `cargo clippy -- -D warnings`, `cargo fmt --check`, `flutter analyze` sauber.
- Doku-Kommentar auf jedem öffentlichen Typ und jeder öffentlichen Funktion.


## 4. Abgleich-Entscheidungen (2026-09-02)

Die Sprint-Files wurden parallel geschrieben und haben an einigen Stellen die Abschnitte 3.x erweitert. Hier die verbindliche Auflösung. Wo ein Sprint-File abweicht, gilt dieser Abschnitt.

### 4.1 Typ-Heimat
- `Rule`, `Matcher`, `Action`, `Expiry`, `HostPattern`, `Upgrade` liegen in `humanitl-core::rule` als reine Werttypen. `humanitl-rules` enthält YAML-Parser, Normalisierung und `RuleSet::evaluate`. `humanitl-catalog` nutzt `HostPattern` aus core.
- `FixAction::AddRule(Box<Rule>)`, kein `RuleStub`.

### 4.2 Zustandsautomat
- Signatur `on(self, Transition) -> Result<(FlowState, FlowEvent), InvalidTransition>` (HUM-004).
- `Held`-Event trägt zusätzlich `queue_bytes`, `queue_count` (HUM-057).

### 4.3 Proto-Erweiterungen gegenüber BACKLOG.md 3.3
`GetConfig`/`SetConfig`; `FlowEvent` hat die Varianten `Diagnostic`, `RulesChanged`, `AgentAsk`; `Received` trägt `DomainInfo`; `FlowSummary.apex` (Feld 26, HUM-091: die registrierbare Domain des Hosts nach der Public Suffix List, leer wenn der Daemon sie nicht kennt, derselbe Wert, den `apex:` im Filter vergleicht; die Katalog-Karte mit `catalog_id` und `tranco_rank` bleibt an `FlowDetail` und `Received`); `DecideRequest.remember: Rule`, `DecideRequest.block.note`; `DecideResponse.created_rule`; `RulesRequest.make_permanent`; `SandboxRequest.argv`; eigene Datei `rules.proto`, importiert von `humanitl.proto`.

### 4.4 Config-Schlüssel (Ergänzung zu 3.7)
- Gruppe `limits` (HUM-057) ist die Heimat aller Caps und Timeouts: `limits.hold_body_cap_bytes` (Alias `hold.body_cap_bytes`), `limits.preview_cap_bytes` (Alias `preview.cap_bytes`), `limits.event_buffer` (Alias `ipc.event_buffer`), `limits.max_decompress_ratio`, `limits.hold_max_flows`, `limits.hold_max_bytes`, `limits.connect_timeout_secs`, `limits.header_timeout_secs`, `limits.body_timeout_secs`, `limits.recorder_max_body_bytes` (Alias `recorder.max_body_bytes`), `limits.max_client_connections` (HUM-120, Vorgabe 256), `limits.registry_max_finished_flows` (HUM-556, Vorgabe 10 000, `1..=1_000_000`, für das Projekt-Profil gesperrt: so viele abgeschlossene Flows behält die `FlowRegistry` im Speicher, gehaltene und laufende zählen nicht).
- **`limits.body_timeout_secs` misst die Stille zwischen zwei Stücken, nicht die Gesamtdauer** (HUM-120, Umdeutung des Schlüssels aus HUM-057). Ein Name für beide Rumpf-Spannen: den Anfrage-Rumpf des Clients (danach `408` mit `Connection: close` und `PROXY_011`) und den gestreamten Antwort-Rumpf des Ziels (danach bricht der Strom ab und die Aufzeichnung vermerkt ihn als gekürzt). Die zwei Namen aus `backlog/sprint-5.md` (`limits.client_body_timeout_secs`, `limits.response_idle_timeout_secs`) entfallen damit; sie hätten zwei Zahlen für dieselbe Aussage bedeutet und einen Eintrag in `alias::RETIRED` gekostet, ohne dass jemand die beiden Richtungen verschieden einstellen wollte. `limits.header_timeout_secs` deckt zusätzlich den TLS-Handschlag nach `CONNECT`.
- `resolver.nameserver`, `resolver.overrides`, `resolver.cache_ttl_secs`, `resolver.prefer` (`ipv4|ipv6`), `resolver.test_ca` (nur Tests). `tls.trust_system_store` (Vorgabe `true`, HUM-257).
- `upstream.connect_timeout_secs` ist Alias von `limits.connect_timeout_secs`.
- `findings.enabled`, `findings.user_terms`, `findings.email_allow_domains`, `findings.ignored_hashes`.
- `agent.briefing.enabled` (HUM-071).
- `agents.pi.options.web_access` (`auto|on|off`, Vorgabe `auto`, im Projekt gesperrt, HUM-309, seit GitHub #199 unter den eigenen Optionen des Agenten; der alte Name `agent.pi.web_access` ist ein Alias): lädt die global installierte pi-Erweiterung `pi-web-access`; Befund `AGENT_007` nur bei `on` und fehlendem Paket.
- `agents.<id>.options.<name>` (GitHub #199): die eigenen Optionen eines Agenten, eine offene Gruppe des Schemas; Name, Typ, Vorgabe, Sperre im Projekt und ein Satz stehen in der Beschreibung seines Adapters (`AgentDescriptor.options`), die Konfiguration kennt nur die Gruppe. Im Projekt gesperrt; ein unbekannter Name oder Wert ist beim Start, bei `SetConfig` und `config set` `CONFIG_003`.
- `agents.<id>.api_key_ref` (GitHub #199): Verweis auf den eigenen Schlüssel eines Agenten, der mit seinem eigenen Anbieter spricht; geht beim Start vor `llm.api_key_ref`, und der Modellserver fällt dann für diese Session weg. Gesetzt nur über `LlmKey` mit `agent` (`humanitl agents key set`), im Projekt gesperrt.
- **`agent` und `agents` sind zwei Abschnitte** (HUM-518, ADR-0023). `agent.*` wählt den Adapter einer Sitzung und sein Kommando (`agent.adapter`, `agent.command`, `agent.briefing.*`) und bleibt, wie er ist; `agents.*` sagt je bekanntem Agenten, woher sein Programm kommt: `agents.source` (`host|depot`, Vorgabe `host`) für alle, `agents.<id>.source` (`opencode`, `pi`, `claude`, `codex`, `agy`; ungesetzt gilt `agents.source`) und `agents.<id>.credential_writeback` (Vorgabe `true`, wirkt ab HUM-520). Alles unter `agents` ist im Projekt gesperrt. Eine Firmenvorgabe darf die Quelle nur auf `depot` sperren (`SourceLock`); jeder Schreibweg ruft dann `refuse_locked_write` und lehnt `host` mit `AGENT_010` ab.
- `agents.<id>.inference` (`model-server|own`, Vorgabe `model-server`, im Projekt gesperrt, GitHub #112): je bekanntem Agenten, ob seine Inferenz nur an `llm.endpoint` geht oder an seine eigenen Provider. `own` gilt nur für einen Adapter, der `AgentAdapter::own_inference` erklärt (heute `OpenCode` mit OpenCode Zen); sonst blockt `LLM_013`. Ein Adapter, der nur über `llm.endpoint` ein Modell erreicht (`AgentAdapter::uses_model_server`), startet mit `model-server` und ohne Endpunkt nicht (`LLM_012`).
- `llm.cloud` (`allow|block`, Vorgabe `allow`, im Projekt erlaubt, Projektwahl und Sitzung ebenso, GitHub #113): die Sperre der Cloud-Inferenz. Über alle Ebenen gilt der strengste Wert (`humanitl_config::floor`, wie `sandbox.min_isolation`). Mit `block` lehnt das Tor des Starts jede Inferenz nach außen mit `LLM_014` ab, auch bestätigt (`humanitl_ipc::cloud::gate`); `inference::session_passthrough` lässt keine Regel zu einem Host stehen, der nicht lokal ist; `LlmServers` lehnt einen Server außerhalb ab. „Lokal" heißt genau: `humanitl_config::inference::provider_outside` gibt `None`.

### 4.5 Regeln
- **Die Auswertungsreihenfolge, vier Ränge (entschieden in HUM-104, 2026-09-04):**

  1. die **mitgelieferte** Durchreiche zum Sprachmodell (`passthrough_llm` **und** `bundled`),
  2. die Sitzungsregeln **des Nutzers** (In-Memory, `expires: session`, nicht mitgeliefert),
  3. die dauerhaften Regeln des Nutzers aus `rules.yaml`,
  4. alles übrige Mitgelieferte (`rules/default.yaml`, Agent-Adapter, Profile).

  Innerhalb eines Rangs gilt die Reihenfolge der Liste; die erste passende Regel gewinnt. Passt nichts, gilt `ask`.

  Alle vier Ränge macht `RuleSet::evaluate` in eigenen Durchgängen (`Tier`). Sie hängen an der Regel selbst, nicht an ihrem Platz in der Liste; die Liste ordnet nur innerhalb eines Rangs. `RulesStore::snapshot_of` hängt die mitgelieferten Regeln trotzdem ans Ende — die Anzeige soll die Ordnung nicht anders herum behaupten als die Auswertung.

  **`bundled` schlägt `expires`.** Eine mitgelieferte Regel mit `expires: session` ist keine Sitzungsregel des Nutzers und fällt in Rang 4, nicht in Rang 2. Sonst überholte sie seine dauerhaften Regeln, und HUM-027 hinge daran, welche Gültigkeit `rules/default.yaml` gerade schreibt.

  **Die Lehre aus HUM-104, für jedes Feld, das jemand später hinzufügt: Ein Feld, an dem eine Rangordnung hängt, muss dem Lader gehören und darf nicht aus einer Datei kommen, die von der Ordnung betroffen ist.** Antigravity und Codex fanden am 2026-09-04 unabhängig je eine Hälfte derselben Lücke — erst `passthrough_llm`, dann `bundled`. Wer ein solches Feld einführt, schreibt zugleich hin, wo es gesetzt wird, und einen Test, der belegt, dass eine Datei es nicht setzen kann.

  **Der Vermerk `bundled` sagt, woher eine Regel kommt, und keine Datei setzt ihn.** Gesetzt wird er allein in `RuleSet::add_bundled`, also für die Regeln des Agent-Adapters und aus `rules/default.yaml`. `parse_rules` verwirft ihn und meldet `RULES_010` als Warnung — das gilt für die `rules.yaml` des Nutzers wie für `[rules].inline` und `[rules].files` eines Profils, denn beide gehen durch denselben Parser. `humanitl_ipc::convert::rule_from_proto` verwirft ihn für die Leitung. `rules/default.yaml` schreibt ihn deshalb nicht mehr hin.

  Das ist die Bedingung dafür, dass Rang 1 und Rang 4 eine Ordnung und keine Bitte sind: Rang 1 lässt eine Anfrage **ungehalten** hinaus und warnt bei Funden nur (`LLM_005`). Hinge er an `passthrough_llm` allein, stellte sich jede Datei den Rang selbst aus — und wer `passthrough_llm: true` schreibt, weil er ein zweites Modell durchreichen will, überholte damit unbemerkt seine eigenen Block-Regeln. Eine Durchreiche aus einer Datei behält alles andere: Sie wird nicht gehalten, sie warnt mit `LLM_005`, sie trägt `DecisionSource::Passthrough`. Sie steht nur an ihrem Platz in der Liste, und innerhalb derselben Datei bestimmt ihr Verfasser den ohnehin selbst.

  Begründungen, Rang für Rang:

  - **Rang 1.** Die Durchreiche ist der eine erklärte Seitenkanal (BACKLOG.md 4.2, `docs/SECURITY.md`). Erklärt ist er nur, solange er als solcher erkennbar bleibt: `DecisionSource::Passthrough` in der Aufzeichnung und die Warnung `LLM_005` vor Funden hängen daran, dass **diese** Regel entschieden hat (`pipeline.rs`). Entschiede eine breitere `allow`-Regel des Nutzers zuerst über denselben Host, sähe der Kanal aus wie jede andere Freigabe — und eine `block`-Regel wie die des Profils `llm-only` (`host: "**"`) blockte das eigene Modell. Deshalb steht die Durchreiche vor allem anderen, und ihr Vorrang hängt an der Regel, nicht an der Zusammenbau-Reihenfolge; eine Reihenfolge, die nur „meistens" stimmt, wäre für einen protokollierten Seitenkanal keine.
  - **Rang 2 vor Rang 3.** Was der Nutzer gerade entschieden hat, soll sofort gelten, auch wenn eine ältere persistente Regel breiter matcht.
  - **Rang 3 vor Rang 4.** Eine eigene Regel überstimmt eine mitgelieferte (HUM-027). Mitgelieferte Regeln gehören nicht dem Nutzer und lassen sich nicht löschen (`RULES_010`); der Fix, den dieser Befund vorschlägt, ist eine eigene Regel mit demselben Muster. Stünden die mitgelieferten vorn, verspräche er etwas Unmögliches.

  Verworfen wurde der zweite Weg aus der Spezifikation, „mitgeliefert ganz nach vorn" (wie `docs/profiles.md` es vor HUM-104 beschrieb). Er hätte Rang 3 gegen Rang 4 getauscht und damit HUM-027 aufgehoben, und er hätte den stillen Fall nicht gelöst: Eine Sitzungsregel `allow host "**"` hätte die Durchreiche weiterhin überdeckt, denn eine mitgelieferte Regel steht nicht vor einer Sitzungsregel.

- `match.upgrade: websocket` ist Teil des Schemas.

### 4.6 Diagnostic-Register
Datei `daemon/crates/core-types/src/diagnostics/codes.rs` hält alle Codes als Konstanten mit Doc-Kommentar. Die reservierten Bereiche stehen **dort und nur dort**, in `AREAS`, und `docs/DIAGNOSTICS.md` gibt sie als Tabelle wieder (erzeugt, `UPDATE_DIAG_DOCS=1 cargo test -p humanitl-core --test diag_docs`). Bis HUM-047 stand an dieser Stelle eine Aufzählung; sie nannte zehn von damals achtzehn Bereichen, und jede Ergänzung um einen weiteren hätte eine veraltete Liste vollständig aussehen lassen. Wer einen Bereich braucht, trägt ihn in `AREAS` ein; der Test `codes_stay_inside_their_area` prüft jeden Code dagegen. Eine Einzelheit, die `AREAS` nicht sagt: In `edit` (HUM-047) bleibt **`EDIT_004` mit Absicht frei** — die Spezifikation gab ihm die gesperrte Kopfzeile im Edit, und die wird nicht abgelehnt, sondern still verworfen und als `edit.locked_header_dropped` vermerkt, weil der Daemon diese Werte selbst setzt. Ein Code wird nie wiederverwendet; entfernte Codes bleiben als `#[deprecated]` stehen. CI-Test: jeder im Code verwendete Code ist im Register.

`CONFIG_005` („Veralteter Schlüssel") trägt mit HUM-101 zwei Fälle, und die Severity trennt sie: **`Info`** heißt Alias — der Schlüssel steht unter seinem alten Namen da, sein Wert **gilt**, und der Befund nennt den heutigen Namen; **`Warning`** heißt ersatzlos entfallen (`alias::RETIRED`) — der Wert **verfällt**, und der Befund nennt das Issue, das ihn entfernt hat, samt Grund. Beide Fälle stehen im Doc-Kommentar des Codes, damit ein Konsument nicht raten muss. Ein eigener Code wäre das Sauberere, aber der reservierte Bereich `CONFIG_001..009` ist voll; ihn zu erweitern ist eine Entscheidung über das Register und gehört dem, der den nächsten Config-Code braucht — dann bekommt der entfallene Schlüssel den neuen Code, und diese Zeile fällt weg. Bis dahin gilt: Wer `CONFIG_005` auswertet, verzweigt über die Severity, nie über den Titel.

### 4.7 Fake-Modus
- Daemon: `humanitld --fake <session.jsonl> [--speed N]`.
- Flutter: `--dart-define=HUMANITL_FAKE=<scenario>`; `1` oder `default` = `mixed.jsonl`-Szenario über den Fake-Daemon, andere Werte = `FakeDaemonClient`-Szenarien in Dart (HUM-058).

### 4.8 Sandbox
- Profil hat `[network].bridges` (Liste, `dir = "in" | "out"`) und `[seccomp].allow_families` (Default `AF_INET`, `AF_INET6`), `[seccomp].deny_syscalls`.
- seccomp-Filter liegt in `daemon/bin/humanitl-shim/src/seccomp.rs`; `SECURITY.md` zitiert die Liste von dort.
- Escape-Test-Dateien wie in 3.11.

### 4.9 Egress
Alle Upstream-Verbindungen über `Egress` (3.10b). `tools/check-deps.sh` (HUM-074) prüft `TcpStream::connect` außerhalb `proxy/src/egress/`.

### 4.10 Aus den Reviews von Antigravity und Codex (2026-09-02)
- `FlowState::Failed` und `UpstreamError` wie in 3.2; HUM-024 verbucht DNS-/Connect-Fehler als `Failed`, nie als `Responded{502}`.
- Private Zieladressen nach Auflösung: verweigern (`PrivateAddress`), außer Regel hat `allow_private: true`. LLM-Passthrough-Regel setzt es; `localhost` funktioniert damit.
- **`allow_private` einer treffenden Regel wirkt bei jeder Aktion, nicht nur bei `allow` (HUM-102).** `RulesPipeline::decide` setzt `flow.allow_private` vor der Fallunterscheidung über die Aktion. Das Recht öffnet ein Ziel, es entscheidet nichts: Erst dadurch gibt es überhaupt einen Weg, ein privates Ziel zu öffnen und trotzdem jede Anfrage dorthin einem Menschen zu zeigen (`action: ask`), und genau diese Regel schlägt der Befund `PROXY_008` vor. Für `action: block` bleibt es folgenlos — was geblockt wird, wird nicht verbunden; ein Test hält das fest (`daemon/crates/proxy/tests/private_address.rs`).
- **Die abgelehnte private Adresse hat einen Befund: `PROXY_008` (HUM-102).** Er entsteht an genau einer Stelle, in `FlowHandler::record_failure` beim Match auf `UpstreamError::PrivateAddress(ip)`, und trägt einen `FixAction::AddRule(Box<Rule>)` mit `action: ask` und `allow_private: true`, zugeschnitten auf Host, Port, Schema, Methode, Protokollwechsel und Pfadpräfix der gescheiterten Anfrage. Die Adresse steht im Befund und in `resolved_ip`, **nie** im Rumpf der Blockantwort und nie in einer Kopfzeile: Die Sandbox hat keinen Resolver, und die Zuordnung von Name zu privater Adresse wäre für den Agenten neue Information über das lokale Netz. Aus demselben Grund nennt die Notiz der vorgeschlagenen Regel die Adresse nicht — `rules.yaml` ist über den Meta-Endpunkt (HUM-073) für den Agenten lesbar. ADR-0006 nannte bis dahin `PROXY_005`; diese Nummer bedeutet im Code „Ungültiger Übergang im Flow".
- **Ein Regelvorschlag ist ein Versprechen, und es hat zwei Hälften: Er muss durch `parse_rules` passen, und er muss die Anfrage danach treffen (HUM-102).** Ein Klick auf ein `FixAction::AddRule` schreibt die Regel in die `rules.yaml` des Nutzers. Ein einziger Wert außerhalb des Wertebereichs, den `parse_rules` kennt, lehnt **die ganze Datei** ab — der Nutzer verlöre alle seine Regeln, ausgelöst von einer Anfrage, die der Agent frei formt. Und eine Regel, die zwar parst, aber die gescheiterte Anfrage nicht trifft, ist die Falle, wegen der dieses Issue umgedreht wurde: Der Mensch klickt und bekommt beim nächsten Versuch dieselbe Ablehnung ohne neue Erklärung.

  Deshalb gilt für **jedes** Feld, das ein Vorschlag aus einer Anfrage überträgt: Der Wertebereich von `parse_rules` steht im Doc-Kommentar der bauenden Funktion, und ein Tabellentest schickt die vorgeschlagene Regel für eine Liste feindlicher Anfragen durch `serialize_rules` und `parse_rules` und danach gegen den `RequestKey` der Anfrage (`daemon/crates/proxy/tests/private_address.rs`). Wer ein Feld hinzufügt, hängt seine Zeile an beide Tabellen. Vier Löcher dieser Art fanden sich so: unbekannte Methode und Port `0` (Datei abgelehnt), Punktsegmente im Pfad und wiederum die unbekannte Methode (Regel wirkungslos) — die letzten beiden hat der Tabellentest selbst gefunden, nicht ein Reviewer.

  Für `PROXY_008` heißt das im Einzelnen: Port `0` und eine Methode außerhalb von `is_known_method` bekommen **keinen** Vorschlag (`NoRule::PortZero`, `NoRule::UnknownMethod`); der `why` nennt dann den Grund statt eines Knopfes. Ein Pfadpräfix steht nur in der Regel, wenn es `path_prefix_is_valid` besteht **und** `prefix_matches` gegen die Anfrage selbst zutrifft — ein Pfad mit `..`-Segment trifft nie ein Präfix, auch verschleiert nicht. Der Protokollwechsel wird übernommen, weil die Auswertung die Upgrade-Dimension beidseitig prüft: Eine Regel ohne `upgrade` träfe genau den gescheiterten WebSocket nicht und öffnete stattdessen gewöhnliches HTTP.
- **Ein `FixAction::AddRule` landet beim Klick heute am Ende der Nutzerregeln und wirkt dann nicht, sobald eine ältere Regel denselben Host trifft (offen, aus dem Review zu HUM-102).** `humanitl_ipc::convert::rule_to_proto` sendet `position: 0`, `position_of` liest das als „ans Ende", `RulesStore::add` hängt an, und `RuleSet::evaluate` nimmt den **ersten** Treffer eines Rangs. Der Mensch klickt, versucht es erneut und bekommt denselben Befund ohne neue Erklärung — dieselbe Falle, wegen der HUM-102 umgeschrieben wurde, eine Ebene höher. Das betrifft **jeden** Regelvorschlag im Produkt, nicht nur `PROXY_008`, und die Behebung fasst die Wire-Form an; sie bekommt ein eigenes Issue. Wer bis dahin ein `FixAction::AddRule` baut, schreibt die Bedingung in `why` und in die Notiz der Regel, und ein Test misst beide Reihenfolgen (`the_suggestion_only_takes_effect_in_front_of_the_rule_that_decided`). Gegen eine **Sitzungsregel** hilft auch die Position nicht: Rang `Session` liegt vor Rang `User` (4.5), eine dauerhafte Regel überholt sie nie — dann ist die Sitzungsregel selbst zu ändern.
- **Ein Regelvorschlag, der zwar in der Datei steht, aber nie an die Reihe kommt, ist derselbe Fehler wie einer, der nicht parst.** Beide Hälften des Versprechens gehören geprüft: Rundlauf durch `parse_rules` **und** ein Treffer gegen den `RequestKey`, und der Rundlauf-Test holt die Regel aus dem `fix` des echten Befunds, nicht aus der bauenden Hilfsfunktion — sonst bleibt er grün, wenn die Kopplung bricht.
- **Fällt das Pfadpräfix weg, gilt die Regel für jeden Pfad des Hosts, und der Befund sagt das (HUM-102).** `CompiledPrefixes::Any` ist der Rückfall einer leeren Präfixliste. Der Vorschlag bleibt trotzdem, denn die Wurzel eines Dienstes (`GET /`) ist der Normalfall und nicht der Ausnahmefall, und die Regel gibt nichts frei: Sie öffnet ein Ziel, und jede Anfrage dorthin wird weiterhin gehalten. Verschwiegen wird die Weite nicht — sie steht im `why`. Wer künftig ein `FixAction::AddRule` baut, dessen Zuschnitt an der Anfrage scheitert, schreibt die verbleibende Weite ebenso hin, statt sie dem Klick zu überlassen.
- HTTP-Status je `BlockReason` wie in 3.2 kommentiert; Body-Format bleibt einheitlich.
- seccomp (HUM-012): `socket()` nur `allow_families` × `allow_types` (arg1 maskiert mit `0xff`, damit `SOCK_NONBLOCK|SOCK_CLOEXEC` durchgehen); Arch-Mismatch ⇒ `KillProcess`; x32-Syscalls (`nr & 0x40000000`) ⇒ `EPERM` über ein handgeschriebenes BPF-Präludium vor dem seccompiler-Programm, nicht „falls nötig"; bwrap-Argv enthält `--cap-drop ALL`. Filter-Datei `daemon/bin/humanitl-shim/src/seccomp.rs` mit `#[cfg(test)]`-Tabelle aller Regeln.
- Resolver (HUM-015): kein `GaiResolver`, kein `HttpConnector`-DNS; Auflösung ausschließlich über den `Resolver`-Port nach Allow, Verbindung über `Egress::connect(authority, Some(ip))`.
- Listener (HUM-015 Schritt 0): Spike, ob hudsucker einen generischen Accept-Stream annimmt; sonst Fork der Accept-Schleife auf `UnixListener`. Kein Loopback-TCP-Port auf dem Host.
- Hold-Budget (HUM-016): `limits.hold_max_bytes` und `limits.hold_max_flows` als atomare Zähler in der `HoldQueue`; Überschreiten ⇒ `503`, `BlockReason::HoldMemory`/`HoldMaxFlows`. HUM-057 tunt nur.
- `Expect: 100-continue` (HUM-015): sofort `100 Continue`, Body in den Hold-Puffer; nichts erreicht den Upstream vor der Entscheidung.
- Protokoll-Ziel M1: h1 beidseitig, ALPN bietet dem Client nur `http/1.1`; gRPC-Zeile der Matrix ist in M1 „erwartet: fehlschlägt mit `PROXY_007 h2 not available`", grün ab M6.
- Terminal (HUM-042/067): genau ein schreibender Client, beliebig viele lesende (`read_only: true`); Geometrie ist die des Schreibers, Leser erhalten `Resize`-Events und rendern letterboxed. `TERM_001` nur bei zweitem Schreiber.
- `--ask terminal` verweigert Vollbild-TUI-Agenten (`AgentAdapter::is_fullscreen_tui()`), Diagnostic `CLI_002`.
- Rücktausch von Pseudonymen in nicht-gestreamten Text-Antworten ist MVP (HUM-079, Sprint 4).
- M1 zeichnet noch nicht dauerhaft auf; der Recorder (HUM-026) ist Bedingung für die Aussage „alles wird aufgezeichnet".

### 4.11 Aus der Umsetzung von Sprint 0 (2026-09-02)

Entscheidungen, die beim Bauen fielen und ab jetzt gelten. Wo 3.x anderes sagt, gilt dieser Abschnitt.

**Zustandsautomat (HUM-004).**
- `Transition` ist ein Umschlag `{ flow_id: FlowId, at: SystemTime, input: TransitionInput }`, weil der reine Automat weder IDs erfinden noch eine Uhr lesen darf. `TransitionInput` hat die Varianten `Analyze`, `Hold { deadline, queue_bytes, queue_count }`, `Decide { decision, source }`, `Forward`, `Respond { status }`, `Record`, `Timeout`, `Fail { error }`. Konstruktoren `Transition::analyze(..)` usw.
- `Flow::apply(&mut self, input: TransitionInput, at: SystemTime) -> Result<FlowEvent, InvalidTransition>`; der Flow kennt seine ID selbst. Bei ungültigem Übergang bleiben Zustand und Historie unverändert.
- `DecisionSource::System` darf aus `Analyzed` und `Held` nur ablehnen (`Block`, `TimedOut`), nie erlauben. Nur so sind `HoldMemory`, `HoldMaxFlows`, `BodyCap`, `ClientTimeout` ausdrückbar.
- HTTP-Status: zusätzlich `NoRoute` 502, `ClientTimeout` 408.
- `ClientAborted` (HUM-316) ist der Grund für einen Tunnel, den der Client vor jeder Anfrage aufgab: Handschlag abgelehnt oder abgebrochen, Tunnel leer geschlossen. Niemand hat geblockt; Kommandozeile und History schreiben `aborted` beziehungsweise „abgebrochen", nie `block`. Eine Antwort geht nie hinaus (`http_status` 408 nur der Vollständigkeit halber). Die Ursache steht in `flows.error` als `tls_handshake_failed:<klasse>`.

**Diagnostics (HUM-063).**
- Modul `humanitl_core::diagnostics` mit `codes.rs`; `humanitl_core::diag` ist ein Re-Export. Register umfasst zusätzlich den Bereich `IPC_001..009`. Reserviert und belegt: `SANDBOX_006` Mount verboten, `SANDBOX_007` Bridge-Richtung, `PROXY_007` HTTP/2 nicht verfügbar, `TERM_001` zweiter schreibender Terminal-Client, `CLI_002` Vollbild-TUI mit `--ask terminal`, `CONFIG_004` Runtime-Verzeichnis-Fallback (Info), `CONFIG_005` veralteter Schlüssel in Gebrauch (Info), `CONFIG_006` alter und neuer Schlüssel gleichzeitig gesetzt (Warning).
- `Diagnostic.docs` und `FixAction::OpenUrl` tragen `String`, nicht `Url`; die `url`-Crate bleibt aus dem Kern.
- `sanitize_note` entfernt zusätzlich unsichtbare Zeichen (Zero-Width, Bidi-Overrides, BOM).

**Konfiguration (HUM-062).**
- Aliase werden beim Laden auf Pfaden aufgelöst (`alias::ALIASES`), nicht per `#[serde(alias)]`, weil jeder Alias Gruppen überschreitet. Die Gruppen `ipc`, `preview`, `upstream` existieren im Schema nicht mehr; ihre Felder liegen unter `limits`, die alten Schlüssel bleiben als Aliase gültig. Alter und neuer Schlüssel gleichzeitig in derselben Ebene ⇒ `CONFIG_006`, der kanonische gewinnt. Über Ebenen hinweg gilt die Präzedenz der Ebene: Ein Alias in einer höheren Ebene (z. B. `HUMANITL_HOLD__BODY_CAP_BYTES`) überschreibt den kanonischen Schlüssel einer niedrigeren Ebene, weil beide dasselbe Feld meinen; `CONFIG_006` nennt dann Gewinner und Ebene. Eine unbekannte `HUMANITL_*`-Variable ist ein `CONFIG_002` mit `Severity::Warning`, nie `Error`.
- Unbekannter Schlüssel in Datei oder auf der Kommandozeile ⇒ harter Fehler `CONFIG_002`; unbekannte `HUMANITL_*`-Variable ⇒ nur Diagnostic.
- `Sources { env: Env, .. }` und `discover_with(env, cwd, profile)`: `env.rs` ist die einzige Stelle, die die Prozessumgebung liest; `paths.rs` nutzt denselben Typ.
- Weitere Defaults: `limits.header_timeout_secs` 30, `limits.body_timeout_secs` 300, `limits.recorder_max_body_bytes` 32 MiB, `resolver.cache_ttl_secs` 300, `resolver.prefer` ipv4, `pseudonyms.max_response_bytes` 1 MiB, `pseudonyms.translate_responses` true, `findings.enabled` true, `agent.briefing.enabled` true, `hold.hard_block_checksum_secrets` false.
- Freiform-Tabellen (`resolver.overrides`, `sandbox.env`) sind im Merge ein Blatt: eine höhere Ebene ersetzt die ganze Tabelle. Bis HUM-088 gehörte `experimental.upstream_port_map` dazu; der Schlüssel ist entfallen (4.22).
- `llm.endpoint` ist `Option<url::Url>`, im Schema als String.

**Sandbox-Profil (HUM-010).**
- `--cap-drop ALL` wird unbedingt nach `--new-session` ausgegeben, nicht konfigurierbar.
- `argv_line()` liefert nur die Argumente ohne führendes `bwrap`; welcher `bwrap` läuft, entscheidet der Launcher (HUM-011).
- `mounts.work.mode` ist im Profil optional; effektiv gilt der STRENGERE Wert aus Profil und Session (`effective_work_mode`).
- Mount-Verbotsliste: ganze Bäume (`/proc`, `/sys`, `/dev`, `/run`, `/var/run`, `/tmp/.X11-unix`, alles unter `$HOME` außer dem Projektverzeichnis) und Nur-Wholesale-Einträge (`/tmp`, `/var/tmp` als exakter Treffer). Relative Quellen werden abgelehnt. `load_validated(path, home)` ist der Einstieg, den HUM-011 nutzen muss.
- Bridge mit `dir = "out"` wird beim Laden abgelehnt (`SANDBOX_007`), nicht erst beim Start.
- Profil-Fehler nutzen `CONFIG_001` (Datei, TOML, unbekanntes Feld) und `CONFIG_003` (inkonsistente Werte). `min_bwrap_version` bleibt String, Vergleich in HUM-011.

**Proto (HUM-003).**
- Drei Dateien: `common.proto` (Method, Scheme, Upgrade), `rules.proto`, `humanitl.proto`; ein Paket `humanitl.v1`, ein Rust-Modul `humanitl_ipc::v1`.
- Rust-Codegen über `protox` + `tonic-prost-build` nach `OUT_DIR`; `cargo xtask proto` schreibt nur `proto/descriptor.binpb` (committet, deterministisch). Dart-Codegen nur wenn `protoc` und `protoc-gen-dart` vorhanden; Plugin 25.x zu `protobuf` 6.x.
- `FlowEvent` hat die Variante `Failed { flow_id, error, resolved_ip }`. `FlowEvent.Received` ist `{ summary, domain }`. `DecideRequest.block` ist `Block { note }`. `DecideResponse.created_rule` (volle Regel) ersetzt `created_rule_id`.
- Konstanten `PROTO_MAJOR`, `PROTO_MINOR`, `TOKEN_METADATA_KEY` in `humanitl-ipc`.
- `DecideRequest.allow_edited` ist `EditedRequest { method, method_raw, url, headers, body: bytes }` (Feld 7; Feld 3, das alte `HttpRequest`, ist `reserved`): die einzige Stelle, an der ein Body als Inhalt zum Daemon reist, und von `FlowEvent` aus unerreichbar (`proto_contract.rs` prüft das). Eine unlesbare Methode oder URL ist `IPC_004` (bis zum 2026-09-03 `IPC_002`; siehe 4.12), nie stillschweigend `allow`. `FlowDetail.body_preview` zeigt den Anfang des Request-Bodys als verlustbehaftetes UTF-8 mit höchstens 4096 Zeichen (Unicode-Skalare); Ereignisse tragen weiterhin nur `BodyRef`.

**Weitere Entscheidungen aus dem Fix-Durchgang (2026-09-02).**
- Diagnostic-Register, Ergänzungen: `DAEMON_003` Socket bereits belegt, `DAEMON_004` Laufzeitverzeichnis oder Socket nicht anlegbar; `SANDBOX_010..012` sind Starter-Fehler (Argumentliste, Platzhalter, Kommandozeile), `SANDBOX_013..016` die Isolation-Check-Diagnostics (kein Bericht, Check 1 bis 3 fehlgeschlagen; HUM-041). Die Tabelle `AREAS` in `codes.rs` ist die verbindliche Liste der Bereiche, inklusive `IPC`, `PROXY`, `DOCTOR`, `CLI`.
- `socketpair()` bleibt vom seccomp-Filter unberührt: es kennt nur `AF_UNIX`, verbindet zwei Deskriptoren desselben Prozessbaums und ist kein Egress (Node/Bun-Kindprozess-IPC). Der Halbsatz in 3.1 („`socket`/`socketpair` nur für `allow_families`") wird zu „`socket()` nur für `allow_families` × `allow_types`". Belegt wird es von `filter_allows_socketpair` (`seccomp.rs`) und von ESC-1; `probe_families` im Shim probt `socketpair` nicht, also sagt Check 3 von HUM-041 nichts darüber (korrigiert 2026-09-04, HUM-041).
- Prozessmodell mit `--as-pid-1` (HUM-203, ersetzt die frühere Fassung „ohne `--as-pid-1`"): PID 1 in der Sandbox ist der Shim-Elternprozess, nicht das Init von bwrap. `to_bwrap_args` setzt das Flag unabschaltbar; es verlangt `--unshare-pid` (Pflicht in jedem Profil) und verbietet `--lock-file`. Der Elternprozess macht sich als erste Anweisung von `parent()` mit `prctl(PR_SET_DUMPABLE, 0)` nicht-dumpable, prüft das mit `PR_GET_DUMPABLE` und öffnet erst danach das Tor zum `exec`; sein Kind, der Agent, trägt den Filter mit `Seccomp: 2`, er selbst den der Brücke. Als PID 1 erntet der Shim jede Waise (`waitpid(-1)`), zählt nur den Status des eigenen Kindes und reicht `SIGTERM` und `SIGHUP` weiter, weil der Kernel einem Namensraum-Init Signale ohne Handler nicht zustellt. `/proc/1/status` zeigt deshalb `Seccomp: 2`, `/proc/1/environ` und `/proc/1/mem` sind für den Agenten nicht lesbar (Besitzer root (vom Host aus gesehen; in der Sandbox die Überlauf-UID 65534), weil nicht dumpable), und `pidfd_getfd` steht im Boden. Vorher war bwraps Init PID 1, ungefiltert und dumpable, und bei `ptrace_scope=0` über `/proc/1/mem` beschreibbar (Sicherheitsdurchlauf 2026-09-23, Befund M1).
- Escape-Harness: Ergebniszeile `RESULT <suite> <name> <pass|fail|skip|error> <detail>`; `run.sh` endet mit 0/1/2 (1 = Probe durchgekommen, 2 = Sandbox nicht gestartet). Helfer-Exit 127 (Werkzeug fehlt) zählt als skip, nie als pass. ESC-4/ESC-5 sind bis HUM-022 bzw. HUM-043 skip-Platzhalter. Das Profil `test` nennt `/tests/escape` als Platzhalter-Bind, den der Runner ersetzt.
- Versions-Pins liegen in genau einer Datei je Werkzeug: `daemon/rust-toolchain.toml`, `app/.fvmrc`, `scripts/gen-proto.sh` (`PLUGIN_VERSION`, gepaart mit `protobuf` in `app/pubspec.yaml`). CI, Makefile und Doku lesen sie. Dart: `grpc` ^5.1, `protobuf` ^6.0, `protoc_plugin` exakt 25.0.0.
- Fremde GitHub Actions werden per Commit-SHA mit dem Release-Tag als Kommentar referenziert. Ein CI-Job, dessen Inhalt später kommt, darf nur mit `::notice::` und einem `### <job>: skipped`-Block in `$GITHUB_STEP_SUMMARY` grün enden.
- Generator-Skripte enden ohne Werkzeug mit 0 und Installationshinweis; mit `STRICT=1` oder `CI=true` mit 1.
- `DecideResponse`: `created_rule` (volle Regel) ist die einzige Darstellung; `created_rule_id` (Feld 2) wird bei der nächsten Proto-Änderung `reserved`. Bis dahin füllt der Fake beide.
- `DaemonApi` enthält jede RPC des Vertrags, auch `doctor` und `discover_llm`. `humanitl_ipc::BoxStream<T>` ist `Pin<Box<dyn Stream<Item = T> + Send + 'static>>`. `humanitl-ipc` darf von `humanitl-config` abhängen (`GetConfig`/`SetConfig`); `tools/deps-allow.toml` erlaubt es.
- Fake-Modus: `humanitld --fake <session.jsonl> [--speed N] [--loop] [--scale-timeouts] [--pause-at T_MS]… [--hold-timeout-secs N] [--event-buffer N] [--socket PATH]`. `--loop` ersetzt in jeder Flow-Id die 48-Bit-Zeit durch die des Durchlaufs, einmal je Durchlauf. `--pause-at` hält vor der Stelle `T_MS` an, bis `SIGUSR1` kommt, ein Signal je Haltepunkt (HUM-185). Sitzungsformat: `body_b64` verbindlich, `body` Klartext für Handgeschriebenes; höchstens 2000 Flows, abgeschlossene werden zuerst entfernt. Alle Pfade aus `humanitl_config::Paths`.
- Fehlt eine Fremd-Crate in `[workspace.dependencies]`, trägt der Subagent sie nicht als nackte Version ein, sondern meldet sie im Handoff; der Parent ergänzt `daemon/Cargo.toml` vor dem Commit.
- Sandbox-Profil: `sandbox.unshare` ist die ausgeschriebene Form von `--unshare-all`; fehlt einer der sechs Namensräume ⇒ `CONFIG_003`. `sandbox.new_session` und `sandbox.die_with_parent` dürfen nie `false` sein (`CONFIG_003`). `seccomp.deny_syscalls` darf wachsen, nie unter die Liste aus 3.4 fallen. Die Mount-Verbotsliste verbietet bei Bäumen alles darunter und immer alles darüber (`/`, `/home`, `/var`), zusätzlich `/root`, das aufgelöste `$HOME`, `$XDG_RUNTIME_DIR`, `$XDG_CONFIG_HOME/humanitl`, `$XDG_DATA_HOME/humanitl` und jede Host-Quelle, die ein Unix-Socket ist. `humanitl-sandbox` hat kein JSON-Schema für Profile.
- Profil-Format (HUM-062 vs HUM-066): Konfigurationswerte stehen in Profilen ausschließlich unter `[config.<gruppe>]`, daneben `name`, `description`, `[rules]`, `[agent]`. Die flache Darstellung in sprint-3.md HUM-066 wird darauf angepasst.
- Env und CLI: Werte werden nach dem Typ des Zielfeldes gelesen; Variablen ohne `__` im Namen sind keine Konfigurationsschlüssel (`HUMANITL_GALLERY`, `HUMANITL_ESCAPE_MARKER`). Laufzeitverzeichnis: `$XDG_RUNTIME_DIR/humanitl`, sonst `/run/user/<uid>/humanitl`, sonst `$TMPDIR/humanitl-<uid>` mit `CONFIG_004`.
- `limits.hold_max_flows` Default ist 200 (nicht 500); sprint-5.md HUM-057 wird angepasst. `pseudonyms.max_response_bytes` Default 8 MiB.
- ARB-Schlüssel sind camelCase mit Feature-Präfix (`stateHeld`, `interceptAllowButton`), wie sprint-4.md; `HFlowState.l10nKey` liefert entsprechend. Die drei Garantiesätze heißen `isolationCheck1..3`; der Wortlaut aus sprint-3.md HUM-041 und `docs/SECURITY.md` Abschnitt 1 ist kanonisch. `packages/ui` enthält keinen Nutzer-String; Gallery-Beschriftungen sind englische Literale.
- `app/packages/ui` baut auf `shadcn_flutter`, exakt gepinnt (ADR-0009, Abschnitt „Revidiert am 2026-09-04 durch den Projekteigentümer"; HUM-035 hatte das am selben Tag verworfen, der Projekteigentümer hat es zurückgenommen). Features importieren `lib/core/ui/ui.dart`, nie das Paket; `tools/check-deps.sh` beanstandet jeden `package:shadcn_flutter` außerhalb von `app/packages/ui`. Die Bibliothek bündelt 8,3 MB eigener Assets in jeden Build — 4,4 MB Geist-Schriften in 33 Schnitten, 1,25 MB Icon-Schriften, 3,3 MB Länderflaggen aus `country_flags`; Flutter nimmt Paket-Schriften unabhängig von Importen mit. Wir bündeln darüber hinaus keine eigenen Fonts; `HType` nennt Familien mit Fallback-Stack, Bündelung ist ein eigenes späteres Issue. Light-Zustandsfarben sind abgeleitet (HSL-Lightness −12 %, dann abdunkeln bis Kontrast ≥ 3:1 auf allen hellen Flächen); `allowedEdited` hat die eigene Dark-Farbe `#57B99F`.
- `dart format --set-exit-if-changed app/lib app/test app/packages/ui` wird Teil von `make flutter-analyze`, sobald die Sprint-0-Dart-Dateien einmalig umformatiert sind (eigener Commit `chore(app): dart format`).
- ADR-Dateien heißen `NNNN-kebab-titel.md`, Status `Accepted | Superseded by ADR-NNNN | Deprecated`, zitiert als `ADR-0007`; die dreistellige Form `ADR-007` in BACKLOG.md, ARCHITECTURE.md und hier meint dieselbe Datei. `docs/adr/check.sh` läuft in `scripts/ci/lint-docs.sh`.
- Sicherheitsdokumente bleiben bis HUM-086 deutsch; dann wird die englische Fassung verbindlich.
- Sandbox-Profil, Nachtrag aus dem Review von HUM-010: `SandboxProfile::load_validated(path, &MountPolicy)` ist der Einstieg für HUM-011; die Politik entsteht mit `MountPolicy::from_paths(&humanitl_config::Paths)` (schützt `$HOME`, das ganze `$XDG_RUNTIME_DIR` samt Ersatzverzeichnis, `$XDG_CONFIG_HOME/humanitl`, `$XDG_DATA_HOME/humanitl`), nie aus dem Heimatverzeichnis allein. Jede Bind-Quelle (`ro`, `extra_ro`, `extra_rw`) wird mit `SANDBOX_006` abgelehnt, wenn sie ein Unix-Socket ist oder eine begrenzte Breitensuche (Tiefe 3, 2000 Einträge, Symlinks nicht verfolgt) einen darunter findet; der einzige Socket in der Sandbox ist der vom Launcher eingehängte Proxy-Socket. `die_with_parent`, `new_session`, `hostname = "sandbox"`, `tmpfs ⊇ {/tmp, /dev/shm}` und die Pflicht-Masken `/work/.envrc`, `/work/.git/config` sind nicht abschaltbar; `deny_syscalls` wird mit der Grundliste vereinigt; `unshare` wird in fester Reihenfolge gerendert.
- Konfiguration, Nachtrag aus dem Review von HUM-062 (Codex): Das Projekt-Profil `<projekt>/.humanitl/profile.toml` liegt im geklonten Repository und ist damit Angreifer-beeinflusst. Vertrauensrelevante Schlüssel dürfen deshalb nur aus eingebauten Defaults, globaler Config, globalem Profil, Umgebung oder Kommandozeile kommen, nie aus dem Projekt-Profil: `llm.*` außer `llm.server` und `llm.cloud` (`llm.cloud` seit GitHub #113: über alle Ebenen gilt der strengste Wert, ein Projekt kann die Sperre der Cloud-Inferenz nur einschalten, nie ein `block` einer anderen Ebene aufheben; `llm.server` seit HUM-400: Der Name wählt nur einen der Server, die der Nutzer selbst unter `llm.servers` gespeichert hat, und legt weder Endpunkt noch Modelle noch Schlüssel fest; ein Name ohne Eintrag lässt den Start ablehnen. Die Erweiterung ist gewollt und benannt: Ein feindliches Repository kann den Modellverkehr seiner eigenen Session an einen anderen gespeicherten Server lenken, nie einen Schlüssel an einen fremden Origin; die Wahl steht mit ihrer Herkunft im Kopf der Sandbox und in `humanitl sandbox plan`, siehe `docs/SECURITY.md` 5.1 und `docs/THREAT-MODEL.md` K-02; seit HUM-405 startet eine Wahl, die nicht der Standard ist, erst nach einer Bestätigung je Projektordner und Servername, die der Daemon außerhalb des Projekts ablegt, `CONFIG_022`), `sandbox.work_dir`, `sandbox.work_mode`, `sandbox.mode` (seit HUM-350: ein Projekt, das von `disposable` auf `direct` zurückstellt, gäbe dem Agenten den Schreibweg ins Projekt zurück, den der Mensch abgewählt hat; seit HUM-357 gilt dasselbe für die Vorgabe `auto`, und ein Projekt, das ein ausdrückliches `disposable` zu `auto` machte, ließe den Lauf still auf `direct` zurückfallen), `sandbox.profile`, `sandbox.env`, `sandbox.backend` und `sandbox.qemu.*` (seit HUM-431, die Gruppe der Kernel-Stufe seit HUM-464: ein Projekt wählt das Backend nicht und stellt es nicht ein; `sandbox.min_isolation` dagegen ist erlaubt, denn über alle Ebenen gilt dort der strengste Wert, und ein Projekt kann die Untergrenze nur heben, nie senken), `agent.adapter`, `agent.command`, `agent.pi.web_access` (seit HUM-309: ein Projekt, das ihn einschaltet, lädt fremden Code in den Agenten, den der Nutzer nicht gewählt hat), `agents.*` (seit HUM-518: ein Projekt, das die Quelle eines Agenten umstellt, holte ihn am Depot vorbei vom Host oder schöbe ihm ein Depot unter, das der Nutzer nicht gewählt hat; seit GitHub #112 auch `agents.<id>.inference`: ein Projekt, das `own` wählt, schickte Prompts und Dateien an den Anbieter des Agenten, ohne dass der Nutzer es gewählt hat), `hold.ask_mode`, `hold.hard_block_checksum_secrets` (seit HUM-208: ein Projekt, das die harte Sperre für Geheimnisse mit Prüfsumme abschaltet, lässt IBAN und Kartennummer ungefragt über eine vorhandene Freigabe hinaus), `findings.enabled`, `findings.ignored_hashes`, `findings.email_allow_domains`, `pseudonyms.*`, `resolver.*`, `tls.*` (seit HUM-257), `egress.*` (seit HUM-511: ein Projekt, das `egress.proxy` setzt, schickte den entschlüsselten Verkehr des Agenten an einen Rechner seiner Wahl, und eines, das `egress.proxy_resolve` umstellt, verschöbe die Prüfung auf private Adressen), `experimental.*`, `recorder.retention_days`, `limits.recorder_max_body_bytes` (seit HUM-209: der Wert bestimmt, wie viel die Aufzeichnung belegt, und was der Mensch beim Halten sieht; ein Projekt, das ihn auf 1 KiB senkt, zeigt beim Halten nur diesen Rest, während `Allow` den ganzen Body schickt; `limits.registry_max_finished_flows` (seit HUM-556: der Wert begrenzt den Speicher des Daemons über eine lange Sitzung; ein Projekt, das ihn auf eine Million hebt, nimmt der Grenze ihre Wirkung), die Gruppe `limits` bleibt sonst `allowed`), `audit.*` (seit HUM-050: ein Projekt, das den Abstand der Anker oder der Synchronisation vergrößert, vergrößert das Fenster, in dem ein gekürztes Audit-Log unbemerkt bleibt), `terminal.*` (seit HUM-279: ein Projekt, das die Taste zum Abhängen ändert oder mit `none` abschaltet, hielte den Menschen in einem angehängten Terminal fest oder machte ein Tastenpaar, das er gewohnt ist, zu einem anderen), `ui.status_fields` (seit GitHub #146: ein Repository, das Felder der Statuszeile herausnimmt, verbärge dem Menschen etwa den Modellserver oder die Isolationsstufe seiner Sitzung). Jedes Schema-Feld trägt dafür `x-project-scope: allowed | denied`; der Loader lehnt ein Projekt-Profil mit gesperrtem Schlüssel mit `CONFIG_003` ab und nennt Schlüssel und Ebene. Zusätzlich: `llm.endpoint` nur mit Schema `http` oder `https`; `sandbox.work_dir` muss absolut sein, wird kanonisiert und muss ein existierendes Verzeichnis sein; `..`-Segmente sind `CONFIG_003`.

### 4.12 Aus der Umsetzung von Sprint 1 (2026-09-03)

Entscheidungen, die beim Bauen fielen und ab jetzt gelten. Wo 3.x oder 4.11 anderes sagt, gilt dieser Abschnitt.

**Shim (HUM-012).**
- Der Shim wird als `humanitl-shim --proxy-port <port> -- <kommando...>` aufgerufen. Brücken (`HUMANITL_BRIDGES`, JSON) und Filtertabelle (`HUMANITL_SECCOMP_FAMILIES`, `HUMANITL_SECCOMP_TYPES`, `HUMANITL_SECCOMP_DENY`) kommen aus der Umgebung, nicht aus der Kommandozeile, damit keine Sicherheitsentscheidung in `/proc/<pid>/cmdline` für jeden Prozess lesbar steht. Der Shim liegt in der Sandbox unter `/usr/local/bin/humanitl-shim`.
- Auch der Elternprozess trägt einen seccomp-Filter (`SandboxSeccomp::for_bridge`): dieselbe Sperrliste wie beim Agenten, nur zusätzlich `AF_UNIX`, weil die Brücke den Proxy-Socket öffnen muss. Das weicht bewusst von 3.11 ab („Brücke ohne Filter"), ist strenger und macht ESC-1 `seccomp_every_process` grün. `docs/SECURITY.md` und `docs/THREAT-MODEL.md` K-04 sind entsprechend nachgezogen. Seit HUM-203 ist dieser Elternprozess PID 1 der Sandbox und nicht dumpable (4.11); ESC-1 prüft `/proc/1` deshalb wieder ohne Ausnahme.
- `--check` gibt es nicht. Stattdessen schreibt der Shim vor dem `exec` Zeilen der Form `CHECK <name> ok|fail <evidence>` auf den Deskriptor aus `HUMANITL_REPORT_FD`; `--rules` gibt die Filtertabelle für Menschen aus. Exit-Codes: 125 Aufruf falsch, 126 Aufbau fehlgeschlagen, 127 `exec` fehlgeschlagen, sonst der Code des Kindes beziehungsweise `128 + Signal`.
- `libc` und `seccompiler` stehen in `[workspace.dependencies]`; der Shim ist in `tools/check-deps.sh` von der Regel „`TcpStream::connect` nur im Egress-Port" ausgenommen, weil er die Loopback-Brücke in der Sandbox ist und kein Upstream-Ziel kennt.

**Isolation-Check (HUM-011).**
- `BwrapBackend::isolation_check` liest die Prüfzeilen des Shims aus dem `SandboxHandle` der laufenden Sandbox statt eine zweite Sandbox zu starten: `no_interfaces` ergibt `NoNetworkInterface`, `single_socket` zusammen mit `bridge_listening` ergibt `SingleSocket`, `seccomp_applied` zusammen mit `families` ergibt `SeccompActive`. Fehlt der Bericht, ist das `SANDBOX_013`; eine fehlgeschlagene Prüfung wird `SANDBOX_014`, `SANDBOX_015` oder `SANDBOX_016`.
- `CHECK_NAMES` hat damit fünf Namen, und ein Bericht ist erst mit allen fünf vollständig.

**Nachtrag 2026-09-03 (externer Review, vier blockierende Befunde).**
- Garantie 2 ruhte auf `bridge_listening` allein, und das belegt nur, dass die eine Tür offen ist. Der Shim läuft deshalb vor dem `exec` einen begrenzten Suchlauf über das Dateisystem der Sandbox und meldet `CHECK single_socket ok|fail sockets=…;unexpected=…;entries=N;limit=none|entries|depth`: ohne `/proc`, `/sys` und `/dev` (Ausnahme `/dev/shm`, die eine beschreibbare tmpfs darunter), ohne Symlinks zu folgen, Tiefe und Budget wie `SOCKET_WALK_MAX_DEPTH` (3) und `SOCKET_WALK_MAX_ENTRIES` (2000), Verzeichnisse breitenweise und sortiert, damit `/run/humanitl` vor `/usr/bin` kommt. Der Typ eines Eintrags kommt aus `lstat`, nie aus `readdir`: für den überbundenen Proxy-Socket meldet `d_type` „reguläre Datei" (derselbe Fallstrick wie `-xtype` in `tests/escape/lib.sh`). Der Suchlauf ist eine Prüfung mit Budget; der erschöpfende Beweis bleibt ESC-2. `bridge_listening` bleibt eigene Evidenz in derselben Zeile des Befunds.
- Der Socket-Boden wirkt in beide Richtungen: `seccomp.allow_families` ist genau `AF_INET`, `AF_INET6`, `seccomp.allow_types` genau `SOCK_STREAM` (`REQUIRED_SOCKET_FAMILIES`, `REQUIRED_SOCKET_TYPES`). Jede Abweichung, auch eine engere, ist `CONFIG_003` mit Profil, Schlüssel und beanstandetem Wert; nach `parse` stehen die Listen kanonisch da, also kann `bridge_env::shim_env` nichts Weiteres mehr an den Shim reichen. Die einzige Ausnahme heißt `SocketFloor::BrowserUnixIpc` (`AF_UNIX` zusätzlich, für das Profil `browser` aus M7) und ist ein Argument von `SandboxProfile::parse_with_floor`, kein Schlüssel im Profil: eine Datei aus einem geklonten Repository darf die Grenze nicht verschieben können. `SOCK_DGRAM` bleibt auch dort gesperrt.
- `network.bridges` ist genau die Proxy-Bridge (`Bridge::proxy_on(network.proxy_port)`): eine Bridge, Name `proxy`, Richtung `in`, `127.0.0.1:<proxy_port>`, Ziel `/run/humanitl/proxy.sock`, und `network.proxy_socket_dst` derselbe Pfad. Alles andere ist `CONFIG_003` (Richtung `out` weiterhin zuerst `SANDBOX_007`), denn der Shim öffnet jede Bridge, die er bekommt. Der Shim lehnt eine Liste mit mehr als einer Bridge zusätzlich selbst ab (Exit 126).
- `escape-launch` beendet die Sandbox, sobald eine der drei Garantien rot ist oder der Bericht fehlt, und endet mit dem Befund (Exit 3). Ein Escape-Test in einer Sandbox ohne belegte Isolation misst nichts. **Der Befehl läuft dabei schon**: Der Shim `exec`t ihn unmittelbar nach seiner letzten Prüfzeile, geprüft wird auf dem Wirt danach (korrigiert 2026-09-04, HUM-041). Dasselbe gilt für `humanitl sandbox run` und für `SandboxService::start`; keiner der drei Wege verhindert den Befehl. Das Fenster steht in `docs/THREAT-MODEL.md` K-15.
- `SessionContext` trägt zwei weitere Felder: `ca_bundle_src` (das erzeugte Bundle, vom Aufrufer gereicht wie `ca_cert_src`, ohne Abhängigkeit auf `humanitl-proxy`) wird nach `CA_BUNDLE_DST` = `/etc/ssl/certs/ca-certificates.crt` gebunden, nach dem `--ro-bind /etc/ssl` des Profils, sonst verdeckte dieses die Überdeckung; und `session_env` (üblicherweise `humanitl_proxy::ca::env_kit(session)` mit `HUMANITL_SESSION`). Rangfolge der Umgebung: Profil-`[env]` < Sitzung < die fünf Variablen des Shims (`RESERVED_ENV`).

**CA und Zertifikate (HUM-014).**
- `CaStore::open` schreibt `ca-bundle.crt` bei jedem Start neu, damit Aktualisierungen der System-Wurzeln in der Sandbox ankommen. Der Launcher hängt genau diese Datei über `/etc/ssl/certs/ca-certificates.crt`; ohne diesen Bind lehnt jeder TLS-Client in der Sandbox das Leaf des Proxys ab.
- Als System-Bundle gilt der erste Kandidat aus `SYSTEM_BUNDLE_CANDIDATES`, der mindestens ein gültiges Zertifikat enthält, nicht der erste lesbare. Ein abgeschnittenes Bundle wird übersprungen.
- Dateien der CA werden nie über einen Symlink angefasst: `symlink_metadata` beim Prüfen, `create_new` mit `O_NOFOLLOW` und unvorhersagbarem Namen beim Schreiben.
- Scheitert ein einzelnes Leaf, ist das `TLS_005` ohne den Vorschlag, die CA zu löschen; der Vorschlag gehört nur zu einer wirklich unbrauchbaren CA.
- Der PKCS#12-Truststore für die JVM ist aus M1 herausgenommen (siehe `backlog/sprint-1.md`, HUM-014).

**IPC (HUM-018, Nachtrag 2026-09-03).**
- `IPC_004 Decide-Anfrage ungültig` deckt jede unvollständige oder unlesbare `Decide`-Anfrage: keine Flow-Id, keine Entscheidung, unlesbare Flow-Id, unlesbare `EditedRequest`, Body über `limits.hold_body_cap_bytes`. `IPC_002` bleibt allein für `AllowEdited` mit mehr als einem Flow. Der Fake-Daemon meldet dieselben Codes wie der echte, damit die Oberfläche nicht gegen ein Verhalten übt, das der Daemon ablehnt; eine leere Entscheidung ist auch im Fake keine Freigabe.
- `FlowRecord` führt `decision_source`, `response_bytes` und `finished`; `ListFlows` füllt `decision_source`, `response_size` und `duration` daraus und lässt leer, was der Daemon nicht weiß.


**Proxy-Kern (HUM-015, Nachtrag aus dem Review von Antigravity, 2026-09-03).**
- Der Zustandsautomat hat eine weitere Zeile: `Decided(Allow | AllowEdited)` + `Decide { Block, source: System }` ⇒ `Decided(Block)`. Das System darf eine Freigabe vor dem Weiterleiten in eine Sperre verwandeln, nie umgekehrt, nie aus `Forwarded`, und keine andere Quelle darf eine Entscheidung nachträglich ändern. Der Proxy nutzt das, wenn eine bearbeitete Anfrage ein anderes Ziel trägt als das, für das entschieden wurde: Das ist `403 authority_mismatch`, kein erfundener Upstream-Fehler.
- `AllowEdited` darf Methode, Pfad, Kopfzeilen und Body ändern, aber nie die Authority. Entschieden wurde für genau diesen Host und Port; alles andere wäre ein Egress, den kein Mensch freigegeben hat.
- `fail_closed` bringt den Flow aus jedem Zustand auf dem legalen Weg nach `Recorded`: aus `Received` über `Analyze` und `Decide(Block)`, aus `Decided(Allow)` und `Forwarded` über `Fail`. Vorher blieb ein Flow, dessen Übergang scheiterte, für immer in der Registry hängen.

**IPC (HUM-018, Nachtrag aus dem Review von Antigravity, 2026-09-03).**
- Token und Socket werden nie über einen Symlink angefasst: `read_token` und `file_mode` lesen `symlink_metadata` und lehnen alles ab, was keine reguläre Datei ist; `free_socket` erkennt auch einen hängenden Symlink als belegten Eintrag und räumt ihn weg, statt ihn zu übersehen.
- `Subscribe` filtert Durchreich-Flows (LLM-Passthrough) genauso wie `ListFlows`: nur wer `include_passthrough` setzt, sieht sie, im Rückstand wie im laufenden Strom. In M1 trägt noch kein Flow das Merkmal; der Filter steht trotzdem, damit HUM-024 nichts nachrüsten muss.
- `ListFlows.filter` kennt `session:<id>`, `host:<text>` und `state:<name>`.
- Der Test `subscribe_filters_session` aus der Spezifikation entfällt in M1: `SubscribeRequest` trägt keine Session, weil der Daemon genau eine Sitzung hat. Er kommt mit der zweiten Sitzung (Sprint 3) zurück, zusammen mit dem Feld in der Proto.

**CLI (HUM-064).**
- `humanitl sandbox run`, `sandbox argv` und `sandbox check` laufen in M1 im Prozess der CLI gegen die Sandbox-Crate, nicht über den Daemon: Der `Sandbox`-RPC kommt erst in Sprint 3. Das ist eine bewusste, auf genau diese drei Unterkommandos begrenzte Abweichung von ADR-018; die Naht ist in `daemon/bin/humanitl/src/cmd/sandbox.rs` markiert, und mit dem RPC wandert die Logik hinter ihn, ohne dass sich die Kommandozeile ändert. `daemon status`, `flows list|show|decide` und `config get|schema` gehen schon jetzt über den gRPC-Client.
- `flows decide ID allow|block [--note TEXT]` bleibt im Produkt: Es ist der Vorläufer von `--ask terminal` (HUM-067) und das Werkzeug, mit dem das Demoskript und die Escape-Tests entscheiden. Seit HUM-095 trägt derselbe Aufruf wahlfrei die Regel, die die Entscheidung hinterlässt: `--remember PATTERN [--remember-method M]… [--remember-path P] [--remember-expires WHEN] [--remember-note TEXT]`, mit `created_from_flow_id` gleich der entschiedenen Id und ohne eigenes Flag mit Ablauf `session` (4.22).

**Oberfläche, Nachtrag 2026-09-03.**
- `shadcn_flutter` war bis zum 2026-09-04 nie in einer Pubspec-Datei, obwohl ADR-0009 es von Anfang an als gesetzt beschrieb. HUM-035 hat auf diesem tatsächlichen Stand entschieden, es nicht aufzunehmen (88,3 % der gewichteten Punkte für die eigene Schicht gegen 48,3 % und 51,7 %, ohne den vorgesehenen Prototyp-Branch, siehe 4.20). Der Projekteigentümer hat das am selben Tag zurückgenommen; seither steht die Bibliothek exakt gepinnt in `app/packages/ui/pubspec.yaml` (ADR-0009, Abschnitt „Revidiert am 2026-09-04 durch den Projekteigentümer"). Der Wrapper bleibt Pflicht: ein Feature importiert `lib/core/ui/ui.dart`, nie ein fremdes Widget-Paket, und `tools/check-deps.sh` erzwingt das.
- Bewegung erklärt oder entfällt. Ein geteilter Übergang (`Hero`) wird nicht erzwungen: Er gehört an die zwei Stellen, an denen der Blick sonst springt, nämlich von der Karte in der Warteschlange in die Detailansicht und von einem entschiedenen Fluss in die History. Überall sonst genügen die Tokens aus `HMotion`. Eine Animation, die keine Frage des Nutzers beantwortet, ist ein Fehler, kein Schmuck.

### 4.13 Vertrauen als Gestaltungsauftrag (2026-09-03)

Humanitl entscheidet mit dem Nutzer darüber, was sein Rechner verlässt. Wer so
etwas benutzt, muss dem Werkzeug glauben können, und zwar ab der ersten Minute
der ersten Fassung. Ein Werkzeug wirkt nicht seriös, weil es das behauptet,
sondern weil jede Kleinigkeit dieselbe Sorgfalt zeigt. Die folgenden Punkte
sind deshalb Akzeptanzkriterien jedes UI-Issues, nicht Geschmack.

**Nie mehr behaupten als bewiesen ist.** Jede grüne Aussage der Oberfläche
zeigt auf einen Beleg, den man anschauen kann; die drei Isolationsprüfungen
tun das bereits mit ihrer `evidence`-Zeile. Was der Daemon nicht weiß, steht
als unbekannt da, nie als grün und nie als Strich, hinter dem man Grün vermuten
könnte. Eine Zahl, die geschätzt ist, wird als geschätzt gekennzeichnet.

**Genauigkeit, wo sie zählt.** Zeitpunkte, Größen und Zähler stehen exakt, mit
Einheit; „vor ein paar Sekunden" ist erlaubt, wo die Zeit nur Kontext ist, und
verboten, wo sie Teil des Belegs ist. Bytes und Hashes stehen in Monospace,
damit man sie vergleichen kann.

**Zurückhaltung.** Farbe bedeutet Zustand, sonst nichts. Kein Emoji, kein
Ausrufezeichen, keine Werbesprache im Produkt. Kein Verlauf, kein Schlagschatten
als Dekor, keine Animation ohne Aussage (4.12). Der Rahmen tritt zurück, der
Inhalt trägt.

**Vorhersagbarkeit.** Dieselbe Handlung liegt immer an derselben Stelle. Nichts
verschiebt sich unter dem Zeiger. Ein Bildschirm, der lädt, behält sein Gerüst,
statt zu springen. Was der Nutzer gerade liest, wird nicht animiert.

**Keine dunklen Muster, in beide Richtungen.** Freigeben darf nie leichter aus
Versehen passieren als Blocken. Eine Entscheidung, die man nicht zurücknehmen
kann, sagt das vorher. Voreinstellungen stehen auf der sicheren Seite, und wo
eine Einstellung Sicherheit kostet, sagt der Text das in einem Satz.

**Fehler sind Teil der Oberfläche.** Jeder nicht-grüne Zustand nennt Grund und
Abhilfe (`Diagnostic` mit `why` und `fix`), in der Sprache des Nutzers, nie nur
einen Code. Ein leerer Bildschirm erklärt, was als Nächstes passieren wird.

**Handwerk sichtbar machen.** Grundlinien liegen auf einem Raster, Radien und
Haarlinien sind überall gleich, Symbole haben eine optische Größe statt einer
gemessenen. Ein Bildschirm, der ruckelt, wirkt unfertig: die Budgets aus
`docs/UX.md` sind deshalb Teil dieser Aussage und nicht nur Technik.

Die Prüffrage vor jedem „fertig": Würde ein Sicherheitsverantwortlicher, der
dieses Fenster zum ersten Mal sieht, ihm die Entscheidung über seinen
Netzverkehr anvertrauen? Wenn eine Stelle daran zweifeln lässt, ist sie der
nächste Arbeitsschritt.

**Testdaten der Findings-Detektoren (2026-09-03).** Ein Detektor für Geheimnisse
lässt sich nur an echt geformten Werten prüfen, und genau diese Form blockiert
der Push-Schutz von GitHub im Quelltext. Solche Werte werden deshalb zur
Laufzeit aus zwei Teilen zusammengesetzt (`"ghp" + "_0123…"`), mit einem
Kommentar an der Stelle. Ein Wert nachträglich freizuschalten wäre der falsche
Weg: Der Schutz soll anschlagen, wenn wirklich einmal ein Schlüssel in einen
Commit rutscht.

### 4.14 Aus der Umsetzung des Recorders (HUM-026, 2026-09-03)

Abweichungen von `backlog/sprint-2.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt.

**Migrationen ohne `refinery`.** Die Spezifikation nennt `refinery`; die Crate
steht nicht in `[workspace.dependencies]`, und ein Subagent trägt keine nackte
Version ein (4.11). `daemon/crates/recorder/src/schema.rs` führt den Stand
stattdessen in `PRAGMA user_version` und wendet die Dateien aus `migrations/`
der Reihe nach an, jede in einer Transaktion zusammen mit dem Fortschreiben des
Standes. Verzeichnis und Dateinamen sind genau die, die `refinery` erwartet
(`V<n>__<name>.sql`), damit ein späterer Wechsel dieses eine Modul betrifft und
nicht das Schema. Eine Datenbank, deren `user_version` höher ist als das Binary
kennt, wird abgelehnt (`RECORDER_001`), nie halb gelesen.

**`V1__init.sql` bleibt wortgleich, Änderungen kommen als neue Migration.** Das
Akzeptanzkriterium verlangt, dass die Schema-Datei exakt dem `SQL` der
Spezifikation entspricht. Was danach nötig wurde, steht deshalb in
`V3__host_suffix.sql`: die Spalte `flows.host_rev` samt Index (der Filter
`host:` ist ein Suffix-Vergleich, und den kann kein Index beantworten; umgekehrt
geschriebene Labels machen daraus einen Bereich), `flows_ts` neu als
`(ts DESC, id DESC)` statt `(ts DESC, id)` (sonst legt `SQLite` für die zweite
Spalte einen temporären B-Baum an) und drei Indizes für die Sortierung nach
Host, Dauer und Größe. Bestandszeilen bekommen ihren `host_rev` beim nächsten
Start nachgetragen (`schema::backfill_host_rev`), weil eine Migration die
Umkehrung der Labels nicht ausdrücken kann; ohne das Nachtragen verschwänden
ältere Flows aus jedem `host:`-Filter.

**`state = 'failed'`.** Der Spaltenkommentar in `V1__init.sql` zählt sieben
Zustände auf und stammt wortgleich aus der Spezifikation. `FlowState::Failed`
kam mit 4.10 dazu und wird geschrieben wie jeder andere Zustand; `failed` ist
damit ein gültiger Wert der Spalte und ein gültiger Wert für den Filter
`state:`. Der Kommentar bleibt, wie er ist, die Aufzählung steht im
Doc-Kommentar von `FlowSummary::state`.

**`Cursor` trägt drei Felder.** Die Skizze der Spezifikation hat `{ ts, id }`.
Damit lässt sich nur nach Zeit blättern; nach Host, Dauer oder Größe sortiert
wären die Seiten lückenhaft. `Cursor` hat deshalb zusätzlich
`sort: Option<CursorKey>`, das bei `SortKey::Ts` leer bleibt. Ein Cursor, der
nicht zur Sortierung passt, wird abgelehnt (`RECORDER_002`), statt still falsche
Seiten zu liefern.

**Grenzen kommen als eigener Typ, nicht als `RecorderConfig`.** `humanitl-recorder`
darf nur von `humanitl-core` abhängen (3.1). Die Signatur `Recorder::open(db,
blobs, &RecorderConfig)` aus der Spezifikation ist deshalb
`Recorder::open(db, blobs, RecorderSettings)`; der Daemon rechnet
`recorder.inline_max_bytes`, `limits.recorder_max_body_bytes` und
`recorder.retention_days` beim Start um. Aus demselben Grund nimmt
`snapshot_rule` die Regel als `YAML`-Text und nicht als `Rule`, und Apex sowie
Katalog-Kennung kommen über `set_domain` von außen.

**Jeder Weg, der Bytes annimmt, gibt ein `Result` zurück.** `store_message` und
`ResponseSink::finish` liefern in der Skizze `BodyRef` beziehungsweise nichts.
Beide können am Blob-Speicher scheitern, und ein verlorener Body ist genau die
Art stiller Lücke, die 4.13 verbietet; sie liefern deshalb
`Result<BodyRef, RecorderError>`. Ein `ResponseSink`, den niemand abschließt,
schreibt beim Fallenlassen selbst, was bis dahin durchlief, mit `truncated = 1`.

**Gezählte Zahlen sagen, wenn sie geschätzt sind.** `FlowPage::total_estimate`
zählt höchstens bis 10 000. Ob die Zahl exakt ist, steht in
`FlowPage::capped`; `FlowPage::total_text` schreibt `10000+`, wo sie nur eine
Untergrenze ist (4.13).

**`ANALYZE` gehört zum Aufräumen.** Das gebündelte `SQLite` ist mit
`SQLITE_ENABLE_STAT4` übersetzt. Erst mit Stichproben unterscheidet der Planer
beim Filter `host:` den häufigen Host vom seltenen; ohne sie ist einer der
beiden Fälle um ein Vielfaches langsamer. Jeder Aufbewahrungslauf
(`Recorder::purge_expired`) erhebt die Statistiken deshalb neu.

**Proxy, Nachtrag aus HUM-023 (2026-09-03).**
- Das Schema der Anfrage muss zum Schema der Verbindung passen: im CONNECT-Tunnel `https`, ohne Tunnel `http`. Beides andere ist `403 authority_mismatch`. Ohne diese Prüfung konnte ein Client im Tunnel eine Anfrage mit `http://` schicken, und der Proxy hätte sie im Klartext weitergeleitet, obwohl der Mensch über eine TLS-Verbindung entschieden hat.
- Genau ein Fall bleibt `400` statt `403`: Origin-Form ohne Tunnel und ohne `Host`. Dort ist kein Ziel bekannt; ein Flow bräuchte eine erfundene Authority, und der Block-Body müsste `host: unknown` behaupten. Weitergeleitet wird auch dann nichts.
- `AllowEdited` darf weder Authority noch Schema ändern (4.12 nannte bisher nur die Authority).
- `BlockReason::Secret` (kurz `secret`, HTTP 403) gehört zu `hold.hard_block_checksum_secrets`. Vorher stand dort `user`, und eine Antwort, die einen Menschen nennt, den es nicht gab, ist eine Unwahrheit gegenüber dem Agenten und dem Protokoll (4.13).
- Der Flow-Datensatz trägt `findings_truncated`. Ein nur teilweise durchsuchter Body darf in der Oberfläche nie wie eine leere Fundliste aussehen; zusätzlich steht `FINDINGS_002` als Diagnostic im Ereignisstrom.

### 4.15 Aus der Umsetzung der Warteschlange (HUM-029, HUM-072, 2026-09-04)

Abweichungen von `backlog/sprint-2.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt.

**Gruppiert wird nach registrierbarer Domain, nicht nach Host.** `HeldGroup`
trägt deshalb `apex`, `display`, `hosts` und `rows` statt `host` und
`hostDisplay`: ein Schwall verteilt sich auf `registry.npmjs.org` und
`codeload.github.com`, und eine Gruppe je Host läse ihn wieder als zwölf
Dinge. `display` ist der eine Host der Gruppe und sonst leer; der Kopf
schreibt dann „Host und n weitere". Eine Domäne steht nur dort, wo der Daemon
sie geliefert hat.

**Die registrierbare Domäne kommt aus der Zeile, nicht aus einem Rat.**
`FlowSummary.apex` trägt sie seit HUM-091: die Antwort der Public Suffix List
im Daemon, dieselbe, gegen die `apex:` im Filter vergleicht. Die Gruppierung
nimmt `flow.apex`, und ist er leer — IP-Literal, ein Name, der nur aus einem
Suffix besteht, kein Katalog —, steht die Zeile unter ihrem eigenen Host;
ergänzt wird nichts. Damit ist die Handtabelle `app/lib/features/intercept/psl.dart`
entfallen und mit ihr das Restrisiko, dass `a.foo.com.pl` und `b.evil.com.pl`
unter `com.pl` in einer Gruppe landen. Was eine Regel trifft, kommt weiter aus
`selectedApexProvider`, jetzt aus derselben Zeile und ohne zweiten Aufruf; ohne
Apex ist der Domain-Scope ausgegraut und nennt beim Anklicken den Grund.

**Eine Entscheidung über mehrere Hosts fragt trotzdem immer erst im Modal.**
Der Grund ist nicht mehr das Restrisiko der geratenen Domäne, sondern 4.13,
„Freigeben nie leichter als Blocken": Eine Gruppe deckt mehrere Hosts —
`a.b.github.io` und `c.b.github.io` gehören beide zu `b.github.io` —, und wer
über mehrere entscheidet, soll sie gelesen haben. Das Modal ist der Ort, an dem
sie aufgelistet stehen, unabhängig davon, wie wenige Anfragen die Entscheidung
umfasst. Diese Regel bleibt also bestehen, obwohl der Rat weggefallen ist.

**Der Kopf zählt nur gehaltene Anfragen.** Eine entschiedene Zeile ruht drei
Sekunden an ihrem Platz (`docs/UX.md` 2.8), gehört aber zu keiner Entscheidung
mehr: `HeldGroup.flows` sind die gehaltenen, `HeldGroup.rows` alle
gezeichneten. Zählte der Kopf die ruhenden mit, wiese `Block {n}` die ganze
Gruppe ab, weil eine davon nicht mehr entscheidbar ist.

**Erlauben einer Gruppe geht nur über die Aktionsleiste.** Der Kopf zeigt im
28-px-Slot nur das Blockieren, und dort steht das Schild-Glyph mit der Zahl im
Semantics-Label; die Ziffer selbst steht im Zähler-Chip derselben Zeile.
`Ctrl+Shift+F` wählt die Gruppe zuerst aus und entscheidet erst beim zweiten
Druck, damit die Karte daneben zeigt, worüber entschieden wird.

**Die eingefrorene Reihenfolge lebt im `State` des Panes.** Provider ist nur
`pendingArrivalsProvider`, und der trägt die `FlowId` der wartenden
Ankünfte, nicht bloß ihre Zahl: eine Anfrage, die noch nie auf dem Schirm
stand, gehört in keine Reichweite einer Taste (`docs/UX.md` 2.8).

**`blockNoteProvider` hat keinen `FlowId`-Parameter.** Die Notiz setzt sich
mit jeder neuen Auswahl zurück, was strenger ist als eine Familie je Flow. Sie
reist mit jeder Entscheidung der Aktionsleiste mit, auch mit einem Stapel, und
das Label sagt es („Block 3 selected with note"); aus einer Zeile heraus reist
sie nie mit, weil dort die Gruppe unter dem Zeiger entschieden wird und nicht
die ausgewählte Anfrage.

**Ein Halten behält seine Zeit, auch wenn Animationen aus sind.** Jeder
`AnimationController`, dessen Dauer eine Sicherung ist, läuft mit
`AnimationBehavior.preserve`; sonst skaliert Flutter 400 ms auf 20 ms, sobald
die Plattform `disableAnimations` meldet, und ein gewöhnlicher Klick wäre eine
Bestätigung.

**`Edit + Allow` fehlt bis HUM-047.** Das Control konnte nie gedrückt werden;
ein toter Zustand ohne Grund ist schlimmer als ein fehlender (4.13). Der Body
steht bis dahin read-only in der Karte.

**Der Katalogname steht im Kopf, sobald jede gehaltene Anfrage der Gruppe
dieselbe Kennung des Daemons trägt (HUM-094).** `CatalogEntry` und
`interceptGroupLooksLike` („Looks like: npm install") gibt es seit diesem
Issue; der Schlüssel heißt camelCase wie jeder andere in `app/l10n/`, nicht
`intercept_group_looks_like`. Die Kennung kommt aus `FlowSummary.catalog_id`
und wird nie aus dem Host erraten: Tragen zwei Anfragen einer Gruppe
verschiedene Kennungen oder gar keine, bleibt es bei „Host und n weitere"
(4.13). Name, Beschreibung und das Typische stehen im gebündelten
`catalog/domains.yaml`; über die Leitung reist nur die Kennung.

### 4.16 Aus der Umsetzung des Regel-Bildschirms (HUM-033, 2026-09-04)

Abweichungen von `backlog/sprint-2.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt.

**Die Herkunft einer Regel führt dorthin, wo die Anfrage steht, nicht in ein
eigenes History-Blatt.** Die Spezifikation schreibt „Klick auf `from #41`
öffnet das History-Detail-Blatt des Flows". Ein Feature greift nicht in ein
anderes (ARCHITECTURE 5), und für genau diese Übergabe gibt es bereits einen
Weg: `flowHandoffProvider` in `app/lib/core/ipc/flow_handoff.dart`. Das
Abzeichen bittet, die Shell führt aus. Einen zweiten Mechanismus daneben zu
bauen, wäre teurer als die Abweichung. Restrisiko, das damit bewusst
angenommen wird: die Shell wählt den Flow aus und wechselt in die
Warteschlange; kennt der Intercept-Screen den Flow nicht mehr, steht dort
keine Karte. Wer die Übergabe später auf die History erweitert, ändert die
Shell, nicht dieses Abzeichen — es bittet nur.

**Die Stream-Checkbox bleibt aus, bis es einen Tier-Begriff gibt.** Die
Spezifikation zeigt das Feld „nur bei Expert-Tier sichtbar". In `app/lib`
existiert kein Tier; er kommt mit HUM-069. Bis dahin steht das Control nicht
im Formular: es ist das eine Control dieses Bildschirms, das einen Rumpf über
der Kappe ungelesen hinauslässt, also die eine Weitung des offenen Datenpfads
(BACKLOG.md 4.2). Ein sichtbares Feld ohne den Schutz wäre die falsche
Zwischenlösung, weil es die Weitung leichter macht als die Einengung (4.13).
Das Feld der Regel selbst bleibt unangetastet: der Entwurf trägt weiter, was
der Daemon geliefert hat, und speichert es unverändert zurück. Die
ARB-Schlüssel `rulesFieldStream`, `rulesStream` und `rulesStreamHelp` bleiben
stehen, damit HUM-069 nur das Control und seine Tier-Prüfung nachzuliefern
hat.

**Ein Regelsatz, ein Generator.** `app/lib/core/text/rule_sentence.dart` ist
die einzige Stelle, die aus einer `Rule` einen Satz macht; die Aktionsleiste
(HUM-028) baut erst die Regel und liest dann denselben Generator. Vorher
standen zwei Generatoren nebeneinander, und dieselbe Sitzungsregel las sich
vor dem Anlegen „this session" und danach „until the session ends". Daraus
folgt dreierlei: `rulesExpirySession` heißt jetzt „this session" / „diese
Session"; die Schlüssel `interceptSentence*` sind entfallen; und der Satz
einer `url`-Regel nennt Schema und Port, weil ihr Matcher beides festnagelt.
Eine Stundenregel liest sich als Restlaufzeit („expires in 60 min"), vor dem
Anlegen wie danach.

**Rückgängig nimmt genau das zurück, was der Knopf getan hat.** „Dauerhaft
machen" ändert die Frist, also schreibt „Undo" die Frist zurück und nicht den
ganzen Zustand von vorhin (`Rules.restoreExpiry`). Und jedes Angebot verfällt,
sobald dieselbe Regel danach angelegt, geändert oder gelöscht wird, ebenso beim
Reload der Datei: der Streifen spräche sonst über einen Zustand, den es nicht
mehr gibt, und aus einer inzwischen engeren Regel machte ein Knopf mit der
Aufschrift „Undo" wieder die weitere. Ein Rückgängig, dessen Reichweite jemand
falsch rät, ist schlimmer als keines (`docs/UX.md` 4.5).

**Eine Zählweise je Bildschirm.** Die Tab-Beschriftungen und die
Ketten-Hinweise zählen dasselbe: was der Tab hält. Zwei Zahlen über dieselbe
Menge im selben Bild sind ein Fehler, auch wenn beide für sich stimmen. Der
Hinweis, der eine Auswertung behauptet (`rulesChainSessionFirst`), bleibt
trotzdem wahr, weil nur Sitzungsregeln temporär sind und eine Sitzungsregel nie
abläuft.

**Der Schalter mitgelieferter Regeln (HUM-105, 2026-09-05).** Eine
mitgelieferte Regel trägt an der Stelle, an der eine eigene ihren Papierkorb
hat, den Schalter „Ausschalten" beziehungsweise „Einschalten"; welche der
beiden Handlungen eine Zeile anbietet, entscheidet der Aufrufer, indem er genau
einen der beiden Rückrufe reicht. Der Slot fasst kein beschriftetes Control:
`HSize.rowActionSlot` ist 28 Pixel breit, und ein `HButton` der Größe `sm`
verbraucht davon 20 allein für seine waagerechte Polsterung. Das Wort steht
deshalb als Hover-Label und als Semantik am Knopf, im Slot steht `HGlyph.bolt`
— der Blitz heißt in diesem Vokabular „eine Regel hat entschieden", und genau
das schaltet der Knopf an und aus.

**Eine abgeschaltete Regel wird über drei Kanäle als abgeschaltet erkennbar,
und Farbe ist nur einer davon.** Die Zeile wird gedämpft wie eine abgelaufene
(`HFlowState.timedOut`); ihr Zustands-Glyph ist das Kreuz `HGlyph.close` statt
des Handlungs-Glyphs, in jeder Breite; und das Herkunftswort lautet
„mitgeliefert, ausgeschaltet", unterhalb von `ruleRowOriginBelow` gekürzt auf
das eine Wort, das den Zustand trägt. Die Kürzung ist keine Sparsamkeit,
sondern gemessen: das volle Wort verbrauchte in der üblichen Panebreite mehr
Platz als der Regelsatz selbst, und der Satz ist die Regel (`docs/UX.md` 3.4).
Das Kreuz ist bewusst nicht die Uhr: abgelaufen und ausgeschaltet sind zwei
Dinge — eine mitgelieferte Regel läuft nie ab, eine eigene wird nie
abgeschaltet —, sie teilen die Dämpfung und sonst nichts.

**Der Aufruf gehört dem Widget, das seine Antwort noch erlebt.** Der
Aktionsslot einer Zeile wird nur bei Hover und Fokus gebaut. Läge der laufende
Aufruf im Slot, nähme ein Zeiger, der die Zeile verlässt, den Befund einer
Ablehnung mit ins Nichts: der Mensch klickte, sähe nichts geschehen und
erführe nicht, dass der Daemon abgelehnt hat. Aufruf, laufender Zustand und
Befund liegen deshalb in der Liste, wie beim Löschen seit HUM-033. Die Merkung
„unterwegs" wird in einem `finally` gelöst: bricht der Aufruf mit etwas ab, das
kein `Diagnostic` ist, bliebe der Schalter sonst für immer tot, und ein Knopf,
den nur ein Neustart wiederbelebt, ist schlimmer als ein sichtbarer Fehler. Ein
solcher Wurf ist nach dem Vertrag des Ports ein Programmfehler und bekommt
keinen erfundenen Code; er geht an `FlutterError.reportError`, statt in einem
Future zu verschwinden, das niemand beobachtet. Der Zustand selbst kommt
ausschließlich aus der Antwort: der Schalter ist deaktiviert, solange die
Anfrage unterwegs ist, und nichts nimmt vorweg, was der Daemon noch nicht
bestätigt hat (4.13).

**Was die Zeile sagt, sagt der Editor auch.** Ein Klick auf eine Zeile öffnet
die Regel im Editor, und der nimmt mehr Fläche ein als die Zeile. Ein
Zustand, den nur die Zeile trägt, wird von der größeren Hälfte des Bildschirms
daneben stillschweigend bestritten: `_BundledNotice` trägt für eine
ausgeschaltete Regel dieselben drei Kanäle wie die Zeile — Kreuz statt
Schloss, die Farbe einer Regel, die nichts entscheidet, und das Wort als
Feststellung. Ein Satz, der das Abschalten anbietet, ist keine Auskunft
darüber, ob schon abgeschaltet wurde.

**Das Zeichen für „ausgeschaltet" ist ein eigenes und fällt mit keinem
Aktions-Zeichen zusammen.** Es ist das Kreuz `HGlyph.close`; `allow` trägt
`arrowUpRight`, `block` `shieldX`, `ask` `hourglass`, `redact` `redactBar`, und
eine abgelaufene Regel die Uhr `clockX`. Diese Zusicherung hängt nicht an der
Regel, die eine Vorrichtung gerade anlegt: sie wird über alle Aktionen geprüft
(`rules_a11y_test.dart`, „the switched-off glyph is no action glyph"), damit
der zweite Kanal nicht eines Tages still verlorengeht, weil jemand ein
Aktions-Zeichen auf dieselbe Form legt. Treffen „ausgeschaltet" und
„abgelaufen" je zusammen, gewinnt das Ausschalten: das ist die Entscheidung
eines Menschen, das Ablaufen das Ausbleiben einer.

**Eine Zeile bietet den Papierkorb oder den Schalter, nie beides.** Welche der
beiden Handlungen es gibt, sagt der Aufrufer; damit die Trennung nicht an der
Reihenfolge zweier Zweige hängt, hält ein `assert` im Konstruktor von
`RuleRow` sie fest. Der Daemon lehnt beide Handlungen an der falschen Regel
mit `RULES_010` ab, und eine Oberfläche, die eine davon anbietet, verspräche
etwas Unmögliches.

### 4.17 Aus der Umsetzung des Agent-Adapters (HUM-037, HUM-038, 2026-09-04)

Abweichungen von `backlog/sprint-3.md`, die dauerhaft gelten. Alle sind an der
installierten Fassung OpenCode 1.18.25 gemessen, nicht aus der Dokumentation
übernommen.

**Der Modellkatalog kommt aus einer Datei, nicht aus einer Adresse.**
`OPENCODE_MODELS_URL` ist eine Basis-Adresse, an die OpenCode `/api.json`
anhängt und die es über seinen HTTP-Client abruft; ein `file://`-Schema kommt
dort nicht an. Der Adapter setzt stattdessen
`OPENCODE_MODELS_PATH=/etc/humanitl/opencode/models.json` und
`OPENCODE_DISABLE_MODELS_FETCH=true`, das auch die stündliche Aktualisierung
abschaltet. Damit entfällt Fallstrick 1 aus HUM-037: die zweite Bridge auf Port
3129 wird nicht gebraucht, und die Sandbox behält ihre eine Tür.

**Zehn mitgelieferte Regeln statt acht.** Zwei kamen aus dem Binary dazu: der
Katalog liegt auf `models.opencode.ai` und nicht auf `models.dev`
(`…0009`), und das Teilen einer Sitzung geht an `opncd.ai`
(`POST /api/share`, dann `/api/share/<id>/sync`), nicht an `opencode.ai/share`.
Die Regel `…0005` trägt deshalb `opncd.ai`, und `opencode.ai` mit
`/share/**` steht als `…000a` daneben.

**Drei Orte für dieselbe Konfiguration.** OpenCode mergt seine Quellen so,
spätere gewinnen: Konfigurationsverzeichnis, `OPENCODE_CONFIG`, dann die
`opencode.json` des Projektbaums, `.opencode`-Verzeichnisse,
`OPENCODE_CONFIG_CONTENT`, Organisationskonfiguration, zuletzt das verwaltete
Verzeichnis (Linux: für OpenCode 1 `/etc/humanitl/opencode` über
`OPENCODE_TEST_MANAGED_CONFIG_DIR`, für OpenCode 2 `/etc/opencode`); danach
`OPENCODE_PERMISSION` über den Block `permission`. Ein geklontes Repository
steht damit über `OPENCODE_CONFIG`. Der Adapter legt seine Datei deshalb nach
`/etc/humanitl/opencode/opencode.json`, `$HOME/.config/opencode/opencode.json`
und `/etc/opencode/opencode.json` und setzt zusätzlich `OPENCODE_PERMISSION`.
Nur die Datei unter `/etc/opencode`, die allein OpenCode 2 liest, trägt
zusätzlich die Richtlinien, die ab OpenCode 2.0.29 die verbotenen
Berechtigungen für jeden Agenten durchsetzen.
`provider` bleibt additiv: ein Projekt kann einen Provider hinzufügen, dessen
Verkehr gehalten wird.

**Adapter-Dateien kommen als `--ro-bind-data`, nicht als `--file`.** Der
Mechanismus ist derselbe wie bei den Masken und Identitätsdateien: ein
versiegeltes memfd je Datei, ohne `CLOEXEC` an `bwrap` vererbt, gerendert nach
den Masken und vor `--clearenv`. `SandboxFile::mode` dokumentiert nur die
Absicht; den Modus bestimmt `bwrap` (gemessen 0600, nur lesbar eingehängt).
Kein Ziel darf unter `/work` liegen oder eines der Ziele belegen, die die
Sandbox selbst setzt (Proxy-Socket, CA, Bündel, Shim, `/etc/passwd`,
`/etc/group`, `/etc/hosts`, `/proc`, `/sys`, `/dev`, `/run/humanitl`); beides
ist `SANDBOX_006`.

**Die Sandbox wird aus drei Quellen gefüllt**, und der Kopf von
`profiles/sandbox/default.toml` sagt das: die Profildatei, der Beitrag des
Agent-Adapters (Umgebung und Dateien) und `sandbox.env`. Ein Host-Pfad kommt
weiterhin nur über die Profildatei herein.

**Mitgelieferte Regeln schaltet man ab, statt sie zu löschen.**
`Rule.disabled` liegt in `humanitl-core`, die Liste `disabled_bundled` in der
`rules.yaml` des Nutzers. Sie steht am `RuleSet`, nicht an der Regel, weil die
Nutzerdatei gelesen wird, bevor `RuleSet::add_bundled` die mitgelieferten
Regeln dazunimmt; eine Id darin darf eine Regel benennen, die es in dieser
Fassung nicht gibt. `RulesStore::set_bundled_disabled` ist der einzige Weg,
`RulesRequest.set_disabled` die RPC, `humanitl rules disable|enable ID` die
Kommandozeile. Eine eigene Regel abzuschalten ist `RULES_010`: die löscht man.

**Der Adapter bestimmt das Kommando.** `AgentAdapter::command` liefert
`agent.command`, sonst das eigene Standardkommando; die Shell bleibt nur, wo
gar kein Adapter beiträgt. Findet die Vorprüfung das Programm auf dem Host,
aber außerhalb der nur lesbaren Einhängungen des Profils, ist das `AGENT_004`:
in der Sandbox gäbe es das Programm nicht, und das `exec` scheiterte erst nach
dem Start.

**Die Vorprüfung fragt den Suchpfad der Sandbox, nicht den des Hosts**
(HUM-139, 2026-09-13). Ein nacktes Kommando löst der Agent in der Sandbox gegen
`[env].PATH` des Profils auf, und die Vorprüfung tut dasselbe:
`AgentContext::look_up_in_sandbox_path` sucht in den Einträgen dieses Pfades
und unterscheidet dabei „nicht da", „da, aber nicht ausführbar" und
„unentscheidbar"; `resolve_in_sandbox_path` ist die Kurzform davon für den
Fall, dass nur der startbare Treffer zählt.
Ein Treffer beendet die Prüfung ohne Befund; erst wenn dort nichts liegt, gilt
der Weg über den Host, und `AGENT_004` nennt dann beides — den Pfad auf dem
Host und den Suchpfad der Sandbox. Wer sonst nur auf dem Host suchte, verbot
einen Start, der funktioniert.

Was die Sandbox sieht, steht in `SandboxView`: die Einhängungen als
`Mount { src, dst }` (`[mounts].ro`, `extra_ro` **und** `extra_rw` — schreibbar
eingehängt ist eingehängt), die Verweise aus `[mounts].symlinks` und die
Überdeckungen aus `[mounts].tmpfs` und den Masken (`SandboxView::of_profile`).
Ein tmpfs verdeckt nicht nur Inhalte, es verdeckt Einhängungen: Unter
`/work/.direnv` ist drinnen nichts, was der Host dort hat. **Gerechnet wird in Pfaden der Sandbox**, denn ein
Verweis trägt den Text seines Ziels, und den liest der Kern drinnen: Ein
`bin/opencode` im Projektbaum, das auf `/work/tools/opencode` zeigt, startet;
dasselbe auf den Host-Pfad desselben Baums nicht. Aufgelöst wird Stück für
Stück, nicht über den kanonischen Pfad des Hosts: Ein Verweis, dessen
Zwischenschritt die Einhängungen verlässt, endet auf dem Host wieder drinnen
und in der Sandbox mit 127; ein Verweis oberhalb einer Einhängung (`/home` auf
`/var/home`) zählt nicht, weil die Sandbox dort ein echtes Verzeichnis anlegt;
ein Verweis des Profils (`/bin` auf `usr/bin`) führt in die Einhängung hinein;
und `..` wirkt beim Gehen, nach dem Verweis davor. Zurück kommt der aufgelöste
Ort auf dem Host. Relative und leere Einträge des Suchpfads zeigen auf das
Arbeitsverzeichnis der Sandbox (`[mounts].work.dst`, `--chdir`), ebenso ein
relatives `agent.command`. Der Suchpfad ist der wirksame: `sandbox.env` vor
`[env]` des Profils; nennt keiner von beiden einen, gilt die Vorgabe der
C-Bibliothek (`confstr(_CS_PATH)`, gemessen `/bin:/usr/bin`). Eingehängt heißt
nicht im Suchpfad: Liegt das Programm unter einer Einhängung, die der Suchpfad
nicht nennt, ist auch das `AGENT_004`, und der Weg hinaus ist
`sandbox.env.PATH`, nicht eine weitere Einhängung. Ausführbar heißt `access(EXEC_OK)`, nicht `mode & 0o111`.

**Was das Modell nicht weiß, meldet es nicht.** `Reach::Unknown` steht für eine
Stelle, über die der Host keine Auskunft gibt (ein Verzeichnis ohne Leserecht,
eine zu lange Kette von Verweisen); dann bleibt die Vorprüfung stumm, statt
einen Start zu verbieten (4.13). Dasselbe gilt für alles, was die Sandbox aus
anderen Quellen bekommt als aus Einhängungen und Verweisen des Profils. Ein
`exec`, das doch scheitert, meldet HUM-137 mit `126`/`127`.

Derselbe Weg gilt im Doctor (`Probe::with_sandbox`): Er sucht den Agenten erst
in der Sandbox und dann auf dem Host. Liegt er auf beiden Seiten, ist die
Fassung der Sandbox die, die startet, und `DOCTOR_007` widerspricht der
Vorprüfung nicht mehr.

**Neue Diagnose-Codes.** Bereich `agent`, seit HUM-518 `AGENT_001` bis
`AGENT_029`: `AGENT_001` Kommando nicht gefunden, `AGENT_002` nicht ausführbar,
`AGENT_003` gebündelte Vorlage unbrauchbar, `AGENT_004` in der Sandbox nicht
erreichbar, `AGENT_005` Agent startete nicht (HUM-137), `AGENT_006` Node.js
fehlt (HUM-274), `AGENT_007` pi-Erweiterung fehlt (HUM-309). Das Agent-Depot
(ADR-0023, HUM-518): `AGENT_008` nicht im Depot installiert, `AGENT_009` nicht
angemeldet, `AGENT_010` Quelle durch Firmenvorgabe festgelegt, `AGENT_013`
Depot unbrauchbar (Besitzer, Rechte, Symlink, Größe), `AGENT_015` Adapter oder
Backend kennt das Depot nicht, `AGENT_017` Kommando nennt ein Programm des
Hosts eines Depot-Agenten, `AGENT_018` Depot von der laufenden Sitzung
eingehängt (`agents remove`). HUM-519: `AGENT_011` Installation oder Update
gescheitert, mit dem Schritt (`run`, `result`, `pin`, `signature`, `checksum`,
`tree`, `commit`) im `why`. HUM-520: `AGENT_012` Rückschrift der Zugangsdatei
abgelehnt, `AGENT_014` Anmeldung gescheitert oder Callback nicht zustellbar,
`AGENT_016` anderes Konto oder älteres Token, `AGENT_019` Konfigurationslauf
nicht übernommen. GitHub #307: `AGENT_024` Node.js zu alt für das npm-Paket
des Agenten (4.72). Dazu `LLM_004` für „kein Modell konfiguriert".

**Audit der Rückschrift (HUM-520).** Jedes Ergebnis des Wächters der
Zugangsdatei geht als `SandboxNotice::CredentialWriteback` über den Kanal
`sandbox_notices` ins Audit-Log, als Art `agent.credential_writeback` mit
`agent`, `accepted`, `code` (`AGENT_012`, `AGENT_016` oder `null`),
`sha256_old` und `sha256_new`, nie mit dem Inhalt oder dem Konto. Der Zustand
`confirm` eines `AgentMaintenance` heißt: ein Konfigurationslauf wartet auf
`config_accept` oder `config_discard`.

### 4.18 Aus der Umsetzung des History-Bildschirms (HUM-032, 2026-09-04)

Abweichungen von `backlog/sprint-2.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt.

**Keine `seq`-Spalte.** Die Spezifikation nennt sie als erste Spalte der
Tabelle. Der Recorder führt `flows.seq` (laufende Nummer je Sitzung), die
Proto-`FlowSummary` trägt sie aber nicht, also hat die Oberfläche nichts
anzuzeigen. Eine über die geladene Seite gezählte Nummer wäre keine: sie
änderte sich mit jedem Filter und behauptete eine Reihenfolge, die der Daemon
nie vergeben hat. Wer die Spalte will, nimmt das Feld in die Proto auf.

**Die Zustandsspalte gehört `HRow`.** Sie steht nicht in der Spaltenliste des
Features, weil `HRow` einen Slot für das Zustands-Glyph hat und ihn links von
allem anderen zeichnet. Kopf und Zeile rechnen deshalb dieselbe Einrückung aus
`HSize.stateRail`, `HSpace.x2` und `HSize.rowHistory`; ändert sich das Layout
der Zeile, folgt der Kopf an genau einer Stelle.

**Zustandsfarbe: ein Flow sieht auf beiden Bildschirmen gleich aus.** Die
Ableitungstabelle der Spezifikation bildet jede Blockierung auf `blocked` ab.
Eine Blockierung durch eine Regel ist in der Warteschlange `autoRule`, und zwei
Bildschirme, die einen Flow verschieden einfärben, kosten mehr, als die Tabelle
gewinnt. `historyVisualState` prüft deshalb der Reihe nach: gehalten,
Durchreichen, Zeitablauf, `no_route`, Blockierung, dann Fehler, dann die
gemeinsame Ableitung. Eine Entscheidung wird nie von dem Status überstimmt, den
sie selbst erzeugt hat: die 504 eines Timeouts ist keine Upstream-Störung.

**Text nie in der Flächenfarbe.** `HStateColors` ist auf 3:1 geklemmt und damit
Flächenfarbe; als Text misst sie im hellen Thema 3,17:1 bis 3,75:1. Jede
Textfarbe dieses Bildschirms kommt deshalb aus `tokens.stateTextColor` bzw.
`tokens.colors.accentText`, auch die, die `HDiagnosticCard` an `HBadge`
weiterreicht. Der Kontrasttest zählt jede Farbe auf, die der Bildschirm
wirklich auf einen `TextStyle` setzt, nicht nur `fg0` und `fg1`.

**`HistoryChip.blocked` filtert die Entscheidung, nicht den Zustand.** Der Chip
setzt `decision:block` und nicht `state:blocked`; `state:` kennt die sieben
Zustände des Automaten, und `blocked` ist keiner davon (3.2). Die Chips
schreiben ihren Term sichtbar ins Feld, damit die Grammatik dabei gelernt wird.

**`FlowPage.capped` kommt vom Draht.** Die Oberfläche schließt nicht mehr aus
`total == 10000` auf eine Untergrenze, seit die Proto das Feld trägt (4.14).
Der Fake füllt es genauso.

**HAR: `timings.wait` ist 0.** Das Mapping der Spezifikation setzt
`wait = held_ms`. Die Proto-`FlowSummary` trägt keine Haltezeit, also wird die
ganze Dauer auf `receive` gebucht. Eine geratene Aufteilung stünde als Zahl in
einer Datei, die als Beleg weitergegeben wird (4.13). `content.text` fehlt, wo
keine Bytes aufgezeichnet wurden; `content.comment` sagt das, denn eine leere
Zeichenkette neben `size: 900` läse sich als leere Antwort.

**Kein Schema-Test gegen `har-1.2.json`.** Die Spezifikation verlangt eine
Validierung gegen das Schema; die Datei liegt nicht im Repository, und ein
Schema, das niemand sehen kann, ist keine Prüfung. Der Test zählt statt dessen
jedes Pflichtfeld von `log`, `entry`, `request` und `response` einzeln auf.

**Der Export schreibt die Datei selbst.** Der Fallstrick der Spezifikation
(„`file_picker.saveFile` gibt unter Linux den Pfad zurück, schreibt nicht
selbst") gilt für die alte Schnittstelle. `file_picker` 12 nimmt die Bytes
entgegen und liefert die `Uri`, unter Linux über den XDG-Desktop-Portal; die
Naht ist ein Aufruf. Bis es eine Host-Redaktion gibt (nach dem MVP), nennt das
Export-Fenster in einem Satz, was die Datei trägt: Hosts, vollständige Pfade,
alle Kopfzeilen und beide Rümpfe im Klartext (`docs/SECURITY.md`).

**CSV ist ein vierter Export.** Die Spezifikation nennt HAR, JSONL und curl.
CSV kam dazu, weil eine Historie in einer Tabellenkalkulation gelesen wird und
die Spaltenliste dafür schon da war; Rümpfe trägt es bewusst nicht, dafür sind
die anderen drei da. Der `curl`-Export schreibt zwei Dateien: den Befehl und
`request.body` daneben. Der Name der zweiten steht im Export-Fenster, bevor
irgendetwas geschrieben wird, und eine vorhandene Datei wird nummeriert statt
überschrieben — nach ihr hat niemand gefragt.

**Der Umfang „Auswahl" ist eine Zeile.** Die Spezifikation meint die
Mehrfachauswahl aus HUM-029; die History hat bisher eine einzelne Auswahl
(`historySelectionProvider` trägt eine `FlowId`). Der Umfang heißt deshalb „die
gewählte Anfrage" und nicht „die Auswahl". Mit der Mehrfachauswahl wird daraus
eine Menge, ohne dass der Rest des Exports sich ändert.

**Die Filterleiste lehrt eine Grammatik, die trifft.** Der Platzhalter zeigt
`host:github.com decision:block since:1h`. `state:` vergleicht gegen die sieben
Zustände des Automaten, und `blocked` ist keiner davon — der Hinweis der
Spezifikation (`state:blocked`) fände nichts, und ein Beispiel, das null Treffer
liefert, lehrt das Gegenteil von dem, wofür es da ist.

**Ein `Lagged` lädt die Seite neu.** Der Ereignisstrom erzeugt bei jedem
Wiederverbinden ein synthetisches `Lagged`; die History lädt daraufhin dieselbe
Abfrage neu und behält dabei die sichtbaren Zeilen, bis die Antwort da ist.
Ohne das bliebe eine gehaltene Zeile stehen, die die Warteschlange längst nicht
mehr hält, und die Fußzeile zählte eine Menge, die es nicht mehr gibt.

**Eine Ankunft unter einem Filter wird gezählt, nicht verworfen.** Nur die
Aufzeichnung weiß, ob sie den Filter trifft und wohin sie gehört. Die Pille
bietet deshalb unter einem Filter ein Neuladen an und am ungefilterten Kopf ein
Zusammenführen; verworfen wird nichts.

**Der leere Bildschirm unterscheidet drei Fälle.** Nichts aufgezeichnet, ein
Filter trifft nichts, und: alles aufgezeichnete ist Durchreich-Verkehr und
damit ausgeblendet. Der dritte ist der Normalfall einer jungen Sitzung, weil
der Agent zuerst das Modell ruft; er nennt den Chip als Rückweg.

**Ereignisstrom und Übergabe liegen in `core`.** `flowEventsProvider` samt
`reconnectBackoffProvider` und `connectFlowEvents` sind nach
`core/ipc/flow_events.dart` gezogen: jeder Bildschirm ist eine Projektion
derselben `Subscribe`, und ein zweiter Provider wäre ein zweites Abonnement.
Eine gehaltene Anfrage reicht die History über `core/ipc/flow_handoff.dart` an
die Warteschlange weiter; ausgeführt wird die Übergabe von der Shell, die die
Sektionen ohnehin zusammensetzt (ARCHITECTURE 5).

### 4.19 Aus der Umsetzung von Notification und Tray (HUM-034, 2026-09-04)

**Die stehende Meldung wird einmal je Bündelungsfenster nachgezogen, nicht bei
jeder Ankunft.** HUM-034 und `docs/UX.md` 4.9 verlangen, dass weitere Ankünfte
dieselbe Meldung aktualisieren. Das tut sie, aber am Ende des Fensters von fünf
Sekunden (`notificationBundle`), nicht im Augenblick der Ankunft. Solange das
Fenster offen ist, kann also „1 request held" stehen, während schon fünfzehn
warten; nach spätestens einem Fenster stimmt die Zahl wieder. Das Protokoll
verlangt für `replaces_id` ausdrücklich, dass der Dienst die stehende Meldung
atomar und ohne Flackern ersetzt, eine stille Änderung ist also vorgesehen;
unzuverlässig ist die Umsetzung. GNOME Shell und Plasma heben eine ersetzte
Meldung neu hervor, und ein Dienst, der die vorige Meldung hat ablaufen lassen,
kennt ihre Kennung nicht mehr, so dass die Ersetzung zu einer zweiten Meldung
wird. Sofort nachziehen hieße auf diesen Arbeitsumgebungen, bei fünfzehn
Ankünften fünfzehnmal aufzupoppen. Tragbar ist die Verzögerung, weil das
Anzeigesymbol und der Fenstertitel währenddessen die wahre Zahl mitführen: der
Mensch wird einmal angesprochen und liest die genaue Zahl dort, wo sie immer
steht. Die Schranke ist ein Fenster und wird von
`the_standing_message_lags_at_most_one_window` festgehalten.

**Angekündigt wird eine Ankunft, keine Änderung.** Der Zustandsautomat merkt
sich die Ids der gehaltenen Anfragen und meldet nur, wenn eine Id dazukommt.
Die Länge der Liste taugt dafür nicht: `heldFlowsProvider` rechnet bei jeder
Änderung von `flowsProvider` neu und liefert jedes Mal eine neue Liste, und
eine einzige durchlaufende Anfrage erzeugt sechs solcher Änderungen.

**Angekündigt wird jede Ankunft, während das Fenster nicht vorn ist, nicht nur
der Übergang von null auf eins.** HUM-034 nennt wörtlich den Übergang;
`docs/CONFIG.md` beschreibt die Bedingung bei `ui.notifications` als „eine
Anfrage wartet und das Fenster ist nicht vorn", und das gilt. Unter der
wörtlichen Lesart erführe ein Mensch, der das Fenster mit einer wartenden
Anfrage verlässt, von den nächsten fünfzehn nichts, weil die Warteschlange nie
leer wurde. Beim Verlassen des Fensters wird deshalb die Warteschlange dieses
Augenblicks als gesehen verbucht; danach hält allein das Bündelungsfenster eine
Ankunft zurück.

**Nach einem Verbindungsabriss und nach jeder Lücke im Ereignisstrom ist die
Zahl unbekannt, bis die Warteschlange selbst wieder etwas sagt.** `GetInfo` und
der Ereignisstrom verbinden sich unabhängig voneinander neu, jeder mit eigenem
Backoff bis 30 Sekunden. Eine zurückgekehrte Verbindung sagt deshalb nichts
über die Warteschlange; erst die erste Meldung des Stroms nach der Lücke tut
das. Der Strom markiert jede Verbindung mit einem `Lagged`, und dieses
Ereignis, nicht der Herzschlag von `GetInfo`, setzt den Merker. Bis zur
Antwort zeigt das Anzeigesymbol den Offline-Zustand, nicht die Zahl von vorher
(4.13).

**Auch beim Start ist die Zahl zuerst unbekannt.** `Subscribe` ohne
`since_flow_id` heißt „ab jetzt". Ein Client, der startet, während der Daemon
drei Anfragen hält, erführe davon sonst nie. Deshalb fährt seit HUM-034 auch
die **erste** Verbindung in `core/ipc/flow_events.dart` mit `afterGap: true`,
also mit einem synthetischen `Lagged` und der `ListFlows`-Neusynchronisation,
die es auslöst. Die Änderung gehört sachlich zu HUM-020; sie steht hier, weil
das Anzeigesymbol der erste Ort war, an dem die Lücke sichtbar wurde. Der
Zustandsautomat startet entsprechend im Zustand „unbekannt" und nicht bei null,
und die Naht zur Shell speist beim Start nur die Verbindung, nicht die noch
leere lokale Karte.

**Jeder Aktionsschlüssel der Meldung trägt die Flow-Id** (`allow:<flowId>`,
`block:<flowId>`, `show:<flowId>`), und die Kennung der Meldung wird beim
Empfang eines `ActionInvoked` bewusst nicht verglichen. Ein Dienst, der
`replaces_id` ignoriert, lässt die vorige Meldung stehen; ein Druck darauf muss
die Anfrage nennen, um die es in **jener** Meldung ging. Eine Anfrage, die die
Warteschlange nicht mehr hält, wird mit `IPC_003` und dem Fenster beantwortet,
nie mit Schweigen.

**Das `dbus`-Paket wirft nackte Zeichenketten.** `on Exception` fängt sie
nicht; jeder Fang um einen Aufruf dieses Pakets ist `on Object catch`. Dazu
setzt das Paket seinen Verbindungs-Completer, bevor es den Socket öffnet, und
schließt ihn bei einem Wurf nie: nach dem ersten fehlgeschlagenen Socket wartet
jeder weitere Aufruf für immer. Ein Adapter darüber merkt sich den ersten
Fehlschlag und kehrt danach sofort zurück. Aus demselben Grund fragt der
Notification-Adapter zuerst nach den Fähigkeiten des Dienstes und abonniert die
Signale erst danach: ein Signal-Abo auf einem Bus, der sich nicht öffnen lässt,
vergiftet den Completer, bevor der erste Methodenaufruf überhaupt läuft.

**Der Weg über „Beenden" räumt auf, bevor er das Fenster zerstört.** Zwei
D-Bus-Verbindungen und ein Busname bleiben sonst offen; das Paket warnt selbst,
dass der Prozess dann womöglich nicht endet.

#### Abweichungen von der Spezifikation des Issues

Die „Betroffene Pfade" von HUM-034 sind vollständig ersetzt; die genannten
Dateien gibt es nicht. Was statt dessen steht, und warum:

| Spezifikation | Umgesetzt | Grund |
|---|---|---|
| `tray_manager` | eigener StatusNotifierItem-Adapter über `dbus` | `tray_manager` bindet `libayatana-appindicator3`; ohne dessen Entwicklungspaket scheitert schon `flutter build linux`, auf einer Maschine, die nie ein Tray wollte. |
| `flutter_local_notifications` | eigener `org.freedesktop.Notifications`-Adapter über `dbus` | dasselbe Protokoll hinter einem Plugin; ein Plugin heißt ein Eintrag in `linux/flutter/generated_plugin_registrant.cc` und eine Systembibliothek zur Bauzeit. `dbus` ist reines Dart. |
| PNG-Symbole `idle`, `held_1..9`, `held_9plus`, `alert` in 22 px und 44 px, erzeugt von `tools/gen_tray_icons.dart` | in `tray_icon.dart` gezeichnet, aus `HColors`, in denselben zwei Größen | kein Generator, keine Assets, kein Auseinanderdriften von Symbol und Gestaltungstoken. |
| feste Notification-`id = 1` | `replaces_id` | die Kennung vergibt der **Dienst**, nicht der Client; `replaces_id` tut das, was die feste Kennung tun sollte. |
| Prüfung auf `libayatana-appindicator3` über `Process.run('ldconfig -p')` | Registrierung beim Wächter entscheidet | es wird keine Bibliothek geladen, also sagt ihre Anwesenheit nichts; ob ein Wächter antwortet, sagt alles. Ein Prozessaufruf beim Start entfällt. |
| drei Symbolzustände (`docs/UX.md` 4.9) | vier: dazu `offline` | was der Daemon nicht bestätigt hat, steht als unbekannt (4.13). Ein Symbol, das die letzte bekannte Zahl weiterzeigt, behauptet etwas. |
| `UI_002` „in der Diagnostics-Ansicht" | Hinweisbanner im Meldungsplatz unter der Kopfzeile, über die ganze Fensterbreite (seit HUM-276) | die Ansicht gibt es noch nicht. Das Banner trägt Code, Schweregrad, Grund und Vorschlag wie eine `HDiagnosticCard` und verschwindet nach einmaligem Schließen für immer, auch über einen Neustart hinweg (`noticeDismissed.UI_002` in `ui-state.json`). Die Tray-Prüfung des Doctors bleibt davon unberührt. |
| `attentionProvider` unter `features/intercept/`, Plattformcode unter `core/platform/` | `features/tray/` mit `platform/` darunter, Naht in `features/shell/widgets/tray_host.dart` | ein Feature darf kein anderes importieren (ARCHITECTURE 5); die Shell ist der Rahmen, der Warteschlange und Schreibtisch kennt. |
| `ui.notifications` Stufe `basic` (HUM-034) | Stufe `advanced` | `docs/CONFIG.md` führt den Schlüssel mit `advanced`, und das Register gewinnt gegen die Angabe im Issue. Gebunden ist der Schlüssel noch nicht: dem Client fehlt `GetConfig`. |

### 4.20 Entscheidung ohne Prototyp bei HUM-035 (2026-09-04)

HUM-035 sah einen Prototyp-Branch `spike/forui` mit einer Zeitbox von einem Tag
vor, dazu ein Akzeptanzkriterium („Spike-Branch ist gepusht oder gelöscht mit
Vermerk"). Der Branch ist nicht gebaut worden. Das ist eine bewusste Abweichung
und steht hier, weil ein unerfülltes Akzeptanzkriterium sonst als erledigt
durchginge.

**Grund.** Die Bedingung, an der die Entscheidung hängt, steht ohne Prototyp
fest und wäre durch ihn nicht anders ausgefallen: `shadcn_flutter` 0.0.54 und
forui 0.26.0 verlangen beide Flutter ≥ 3.47.0 und Dart ≥ 3.13.0, während der
Pin in `app/.fvmrc` am Tag dieser Entscheidung auf 3.44.0 stand; er steht seit demselben Tag auf 3.47.2, siehe 3.9. Ein Port hätte mit dieser Anhebung
begonnen, und die Zeitbox wäre vor der ersten portierten Zeile verbraucht
gewesen. Der Fallstrick des Issues, ein halbfertiger Port sei kein Argument,
zeigt in dieselbe Richtung.

**Preis.** Vier Kriterien der Matrix bleiben für beide Bibliotheken Schätzung
statt Messung: 2 (getroffene Bugs), 4 (Theming-Passung), 5 (Tastatur und
Fokus), 6 (Performance in der History), zusammen 11 der 20 Gewichtspunkte.
`docs/adr/0009-ui-stack.md` rechnet unter „Wie belastbar das Ergebnis ist" vor,
wie weit sie das Ergebnis tragen könnten, und nennt unter „Entschieden ohne
Prototyp" die drei Beobachtungen, an denen ein Fehlurteil auffiele.

**Regel für künftige Entscheidungs-Issues.** Eine Bewertungsmatrix braucht
neben Kriterien und Gewichten einen Punkte-Maßstab: je Kriterium eine Schwelle
für 0, 1, 2 und 3 Punkte, für alle Kandidaten dieselbe. Ohne ihn ist jede
Einzelwertung ein Prosa-Urteil, und dieselbe Lücke lässt zwei Maßstäbe zu — im
ersten Entwurf von HUM-035 wurde ein Element, das dem Bestand erlassen war,
einem Bewerber angerechnet. Wird eine im Issue vorgeschriebene Messung
weggelassen, steht die Abweichung in diesem Abschnitt, mit Grund, Preis und
einer nachprüfbaren Bedingung, unter der die Entscheidung wieder aufgemacht
wird.

### 4.21 Aus der Umsetzung der LLM-Durchreiche (HUM-039, Daemon-Hälfte, 2026-09-04)

Abweichungen von `backlog/sprint-3.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt. Die Oberflächen-Hälfte des
Issues (Endpunkt-Feld und Test-Knopf im Setup) steht noch aus.

**Ein Präfix benennt einen Endpunkt, keine API-Fläche.** Die Vorgabe von
`llm.passthrough_paths` ist `["/v1/", "/api/"]`, und beide Einträge sind
Flächen. Unter `/api/` liegt bei Ollama neben der Inferenz auch
`POST /api/pull`, `POST /api/create`, `POST /api/copy`, `POST /api/push`,
`POST /api/blobs/…` und `DELETE /api/delete`; unter `/v1/` liegen bei OpenAI
`POST /v1/files`, `/v1/uploads`, `/v1/vector_stores` und `/v1/fine_tuning/jobs`,
bei vLLM `POST /v1/load_lora_adapter` und `/v1/unload_lora_adapter`. Ein Agent
könnte damit ungefragt am Bestand des Servers arbeiten, und zwar über die eine
Regel, die nicht gehalten wird und private Adressen erlauben darf.

`OpenCodeAdapter::passthrough_prefixes` ersetzt deshalb **beide** Flächen durch
Endpunkte: `/api/` durch `OLLAMA_INFERENCE_PATHS` (`/api/chat`,
`/api/generate`, `/api/embed`, `/api/embeddings`, `/api/tags`, `/api/show`,
`/api/ps`, `/api/version`) und `/v1/` durch `OPENAI_INFERENCE_PATHS`
(`/v1/chat/completions`, `/v1/completions`, `/v1/responses`, `/v1/embeddings`,
`/v1/models`; das letzte deckt über das Präfix auch `/v1/models/<id>`). Mit und
ohne abschließenden `/` gilt dasselbe — ohne ihn wäre die Fläche sogar breiter,
weil `/api` auch `/apifoo` träfe.

Die Regel ist syntaktisch und erklärbar. Wer `POST /api/pull` oder
`POST /v1/files` ohne Rückfrage will, schreibt den Pfad selbst in
`llm.passthrough_paths`; ein Präfix, das mehr nennt als das nackte `/api/` oder
`/v1/`, bleibt unverändert stehen. Die Vorgabe ist damit die sichere Seite, und
was sie nicht deckt, wird gehalten statt geblockt — der Mensch sieht es also,
statt es zu vermissen. Der Test `no_mutating_path_is_covered_by_the_default`
hält die Zusage gegen eine Liste echter verändernder Pfade beider APIs.

**`Matcher.path_prefixes` steht neben `Matcher.path`, nicht an seiner Stelle.**
Beide schränken ein; sind beide gesetzt, müssen beide zutreffen. Eine leere
Liste heißt „egal". Jeder Eintrag muss `humanitl_core::path_prefix_is_valid`
bestehen (beginnt mit `/`, mindestens zwei Zeichen); `rules.yaml` lehnt einen
anderen mit `RULES_005` ab, und eine im Programm gebaute Regel, von der kein
gültiges Präfix übrig bleibt, trifft nichts statt alles.

**Ein genauer Pfad endet auf `?`, einer ohne Query auf `??`.** `/v1/models?`
(`humanitl_core::exact_path_entry`, HUM-261) trifft den Pfad mit beliebiger
Query, `/api/hello??` (`exact_path_entry_without_query`, GitHub #360) nur ohne
eine, auch ohne eine leere. Sonst sieht keine Bedingung die Query.

**Über `..`-Segmente entscheidet die Aktion der Regel (HUM-204).**
`/api/chat/../pull` beginnt mit `/api/chat` und meint `/api/pull`; der Server
dahinter löst das auf, bevor er antwortet. Der Proxy reicht den Pfad
unverändert weiter. Entschieden wird an einer Stelle,
`CompiledRule::path_matches` in `humanitl_rules::eval`;
`humanitl_rules::path::prefix_matches` vergleicht nur Zeichen.

- Als `..` zählt ein Segment auf einer Kopie, in der nur `%2e` zu `.` und
  `%2f`, `%5c` sowie `\` zu `/` werden, ohne Rücksicht auf Groß- und
  Kleinschreibung; das ist keine allgemeine Prozent-Dekodierung. Pfadparameter
  ab dem ersten `;` fallen weg (`..;x` zählt als `..`, wie bei Tomcat und
  Spring). Eine doppelte Kodierung (`%252e`) zählt nicht, der Server dekodiert
  nur einmal (`humanitl_rules::path::has_dot_dot_segment`).
- `allow` und `redact` mit Pfadmuster (Glob oder regulärer Ausdruck) oder
  Präfixen treffen nie einen Pfad mit `..`-Segment. Ein Glob `/repos/me/**`
  träfe `/repos/me/../../user/keys` sonst Zeichen für Zeichen, und ein Server,
  der auflöst, bediente `/user/keys`. Die Anfrage fällt an die nächste Regel
  und ohne sie an den Menschen.
- `block` und `ask` mit Pfadbedingung treffen den unveränderten Pfad **oder**
  den aufgelösten (`normalize_path`, ohne Query): einmal entschlüsselt werden
  die Punkt- und Trennerformen und zusätzlich die nicht reservierten Zeichen
  nach RFC 3986 6.2.2.2 (Buchstaben, Ziffern, `-._~`); Pfadparameter in jedem
  Segment entfernt; leere Segmente entfernt wie bei nginx `merge_slashes`,
  Tomcat und Spring, ein abschließender `/` bleibt; danach
  `remove_dot_segments` nach RFC 3986 5.2.4. Ein `block` mit Präfix `/admin`
  fängt so `/x/../admin`, `/x/%2E%2E/admin`, `//admin` und `/%61dmin`, eine
  `ask`-Regel vor einer hostweiten Freigabe lässt `/repos/me/../../user/keys`
  nicht an ihr vorbei. Trifft der aufgelöste Pfad mehr als der Server, blockt
  oder fragt die Regel öfter; eine Freigabe entsteht daraus nie. Groß- und
  Kleinschreibung bleiben unterschieden.
- Eine Regel ohne Pfadbedingung ist hostweit und von alldem nicht berührt.
- Ein Regelvorschlag (`PROXY_008`) übernimmt aus einem Pfad mit `..`-Segment
  kein Präfix.

**`Rule.passthrough_llm` kommt nie von der Leitung.** `rule_from_proto` setzt
das Feld immer auf `false`, aus demselben Grund wie bei `bundled`: Ein Client,
der sich eine Durchreichregel anlegen könnte, könnte Verkehr an der
Warteschlange und an der voreingestellten Ansicht vorbeiführen. Gesetzt wird es
vom Agent-Adapter und von `rules.yaml`; in der Antwort steht es, damit die
Oberfläche die Regel als das zeigen kann, was sie ist. In `rules.yaml` gilt es
nur zusammen mit `action: allow`, und eine Durchreiche ohne jede Pfadbedingung
ist `RULES_008` (Warnung, keine Ablehnung).

**Der Fluss trägt die Durchreiche als `DecisionSource::Passthrough`, nicht als
`FlowEvent::Decided.passthrough`.** Die Spezifikation skizziert ein neues Feld
am Ereignis. Die Herkunft gibt es schon, sie bedeutet genau dasselbe, der
Zustandsautomat lässt sie nur aus `Analyzed` zu (eine Durchreiche wird also nie
aus dem Halten heraus entschieden), und der Recorder schreibt daraus
`flows.passthrough`. Ein zweites Feld daneben hätte dieselbe Aussage zweimal
gemacht.

**Preis:** `flows.rule_id` bleibt für einen durchgereichten Fluss leer.
`DecisionSource::Passthrough` trägt keine Regel-Id, und
`humanitl_recorder::writer::rule_of` füllt die Spalte nur aus
`DecisionSource::Rule` oder aus einem `BlockReason::Rule`. Die Zeile ist
trotzdem eindeutig zuzuordnen: `flows.passthrough = 1`, und die Durchreichregel
hat die feste Id `01920000-0000-7000-8000-0000000000ff`. Wer die Spalte
braucht, erweitert `DecisionSource::Passthrough` um die Id; das berührt
`humanitl-core`, `humanitl-recorder`, die Proto und den Fake und gehört
deshalb in ein eigenes Issue.

**`LLM_002` hat seinen Titel geschärft.** Er lautete „LLM-Endpoint antwortet
nicht als OpenAI-kompatible API"; diese Bedeutung trägt jetzt `LLM_003`, und
`LLM_002` steht für „verlangt eine Anmeldung" (401/403), wie die Tabelle in
HUM-039 es vorgibt. Die Nummer wird damit nicht wiederverwendet: Bis HUM-039
hat kein Codepfad sie je ausgegeben.

**`llm.probe_timeout_ms` gibt es nicht; die Frist steht in der Anfrage.**
`ProbeLlmRequest.timeout_ms` trägt sie, `0` heißt die Vorgabe von 3000 ms
(`humanitl_proxy::llm_probe::DEFAULT_TIMEOUT_MS`). Grund: Die Probe ist eine
Handlung im Setup und keine Dauereinstellung, und der einzige Aufrufer kennt
seine eigene Geduld besser als eine Datei. Wer den Schlüssel später doch will,
legt ihn in `humanitl-config` an und lässt den Dienst ihn als Vorgabe
einsetzen.

**Die Probe bekommt einen eigenen Resolver-Stapel.** `IpcServer::new` baut ihn
aus derselben Konfiguration wie der Proxy (`resolver.*`, `limits.*`), aber als
eigene Instanz. Der Zähler des Proxy-Resolvers ist der Zeuge dafür, dass vor
einer Freigabe kein Name aufgelöst wird (ADR-006, Escape-Test 3); eine
Auflösung, die ein Mensch im Setup selbst angestoßen hat, gehört nicht in
diesen Beweis. Dasselbe Verhalten gegenüber `ollama.lan` haben beide trotzdem,
weil die Einstellungen dieselben sind. Der Daemon braucht dafür keine
zusätzliche Verdrahtung; `IpcServer::with_llm_probe` gibt es nur für Tests.

**`Upstream` hat `resolve` und `forward_to` getrennt.** `forward` ist beides
nacheinander. Die Probe braucht die aufgelöste Adresse, um über `LLM_006`
etwas sagen zu können, und darf dafür nicht ein zweites Mal fragen. Die
Anheftung bleibt: Zwischen der Prüfung und dem Verbinden kommt keine zweite
Auflösung dazwischen.

**Die Probe fragt die API-Wurzel, nicht den Endpunkt-Pfad.** Ein abschließendes
`/v1` gehört zur OpenAI-kompatiblen Oberfläche und wird abgeschnitten:
`http://host:1/v1` und `http://host:1` fragen beide `…/api/tags` und
`…/v1/models`. Das ist das Gegenstück zu `OpenCodeAdapter::base_url`, das an
dieselbe Wurzel wieder ein `/v1` hängt. Ein anderer Pfadanteil (`/openai`)
bleibt erhalten.

**`ProbeResult` trägt eine Liste von Befunden, nicht nur einen.** `LLM_003`
(keine bekannte API) und `LLM_006` (nicht im eigenen Netz) stehen **neben**
einem Ergebnis und nicht an seiner Stelle; nur `LLM_001` und `LLM_002` sind
ein `Err`. `ProbeLlmResponse` hat deshalb `diagnostics` und daneben
`diagnostic` mit dem ersten Eintrag, wie `RulesResponse` es schon tut.

**Die Regel muss auch im laufenden Daemon stehen.** `llm_passthrough()` allein
tut nichts: `humanitld::load_rules` stellt das Ergebnis vor die mitgelieferten
Regeln, und ohne diese Zeile hält der Proxy jede Inferenz an, während der
Durchreich-Zweig, `DecisionSource::Passthrough` und `LLM_005` toter Code
bleiben — in den Crate-Tests grün, im Programm wirkungslos. Die Reihenfolge ist
Teil davon: Die Durchreiche steht **vor** allen anderen mitgelieferten Regeln,
sonst stünde die Blockregel `host: "**"` des Profils `llm-only` davor. Der
Beleg ist ein Test am gestarteten Binary
(`the_configured_llm_endpoint_becomes_a_passthrough_rule`), nicht am Adapter;
ein Adapter-Test hätte diese Lücke nie gesehen. `humanitld` hängt dafür an
`humanitl-sandbox`, was `tools/deps-allow.toml` für die Gruppe `bins` erlaubt.

**Ein Befund fällt nie unter den Durchreich-Filter.** `Subscribe` versteckt ohne
`include_passthrough` jedes Ereignis eines durchgereichten Flusses. Ein
`FlowEvent::Diagnostic` ist davon ausgenommen, im echten Daemon wie im Fake:
`LLM_005` warnt vor genau der Anfrage, die der Filter versteckt, und mit ihr zu
verschwinden kehrte die Zusage aus `docs/SECURITY.md` 3.1 um. Eingeklappt heißt
nicht stumm.

**Ein Befund mit Fluss reist als `FlowEvent.flow_diagnostic` (Feld 16).** Der
Strom ist sitzungsweit; der alte Arm `diagnostic` (12) trägt keine `flow_id`,
und ohne sie könnte kein Client die Meldung ihrem Fluss zuordnen. Der alte Arm
bleibt für Befunde, die zu keinem Fluss gehören — ein `ClientHello` ohne SNI
etwa (`TLS_003`), aus dem noch gar kein Fluss geworden ist.

**Eine Durchreiche muss genau ein Ziel nennen.** `too_broad` warnt mit
`RULES_008`, sobald `passthrough_llm` ohne exakten Host, ohne Port, ohne Schema
oder ohne Pfadbedingung dasteht. Der Host wiegt am schwersten: Eine Durchreiche
mit `host: "**"` reichte jeden Host der Welt ungehalten durch und bliebe dabei
aus der voreingestellten Ansicht heraus. `too_broad` gibt deshalb eine Liste
zurück statt eines einzelnen Befunds; vorher übersprang ein früher `return` die
Prüfung auf „alles".

**Was privat heißt, steht im Register.** Für `LLM_006` zählen die aufgelöste
Adresse (RFC 1918, Loopback, Link-Local, CGNAT) und der Name: `localhost` sowie
`.local`, `.lan`, `.home.arpa` und `.internal`. Die Spezifikation nennt nur die
ersten drei Suffixe; `localhost` und `.internal` kamen bei der Umsetzung dazu,
weil beide dasselbe meinen und ein Mensch sie tippt. Der Doc-Kommentar an
`LLM_006` in `codes.rs` ist die verbindliche Liste.

**Eigene Codes für eigene Zustände.** `LLM_007` steht für eine Adresse, die sich
gar nicht als HTTP-Adresse lesen lässt — nicht `LLM_001` und nicht `LLM_003`,
weil beide eine Beobachtung am Endpunkt behaupten würden und hier weder
aufgelöst noch verbunden wurde. `IPC_006` steht für „diesen RPC gibt es, aber
dieser Daemon hat nicht, was er dafür braucht"; vorher lieh sich die fehlende
Probe `IPC_005`, das „Rules-Anfrage ungültig" heißt.

**Eine Frist über der Obergrenze wird geklemmt.** `ProbeLlmRequest.timeout_ms`
gilt bis `MAX_TIMEOUT_MS` (30 000 ms). Eine Probe hält einen Task und eine
ausgehende Verbindung fest, solange sie läuft; ohne Obergrenze band ein
Aufrufer beides für bis zu 49 Tage.

**Eine Zeitüberschreitung nach einer Antwort ist keine Unerreichbarkeit.** Hat
der Server schon einmal geantwortet und läuft die Frist erst beim zweiten Pfad
ab, sagt der Befund das auch. Derselbe Code `LLM_001`, weil der Agent so oder so
nicht arbeiten kann, aber ein `why`, das die Beobachtung nicht überzeichnet
(4.13).

**`latency_ms` misst die Probe, nicht das Modell.** Gezählt wird vom Beginn der
Auflösung bis zur Antwort, aus der das Ergebnis stammt; bei einem
OpenAI-kompatiblen Server zählt der erste Umlauf nach `/api/tags` mit, der ins
Leere ging. Das ist die Zahl, die ein Mensch am Testknopf erlebt.

**Die Probe nutzt den mitgelieferten Wurzelsatz, nicht den System-Trust-Store.**
Die Spezifikation verlangt den des Hosts. Umgesetzt ist `webpki-roots`, also
derselbe Satz, den `Upstream` für jede Verbindung nach draußen benutzt. Der
Grund ist die Gleichheit mit dem Proxy-Pfad: Ein zweiter Vertrauensweg neben
dem einen, der zählt, wäre eine Aussage mehr, die niemand prüft. Der Kern der
Vorgabe bleibt erfüllt — es ist nicht die Humanitl-CA. *Überholt seit HUM-257
(2026-10-20):* Beide Stapel, Probe und Proxy, nehmen jetzt `TrustAnchors` aus
`tls.trust_system_store`, per Vorgabe also die Zertifikatsablage des Systems mit
Rückfall `webpki-roots`. Gleich sind sie weiterhin (4.45).

**Das Verhalten des Resolvers ist über `resolver.overrides` belegt, nicht über
`/etc/hosts`.** Der Fallstrick von HUM-039 nennt einen `/etc/hosts`-Eintrag im
CI. Der Test `probe_and_proxy_resolve_a_lan_name_the_same_way` gibt beiden
Seiten dieselbe `ResolverConfig` mit einer festen Zuordnung für `ollama.lan`
und lässt den Namensdienst darunter für diesen Namen scheitern; kommt trotzdem
eine Verbindung zustande, hat die Zuordnung geantwortet, und zwar auf beiden
Wegen. Ein `/etc/hosts` täte dasselbe, verlangte aber Schreibrechte am System
und wäre keine Prüfung mehr, sondern eine Umgebung.

**Der Name ist das Restrisiko der Durchreiche.** Steht in `llm.endpoint` ein
DNS-Name, entscheidet der Resolver bei jeder Anfrage neu, wohin sie führt, und
`allow_private` macht auch den Router und `169.254.169.254` zu gültigen Zielen.
Das ist DNS-Rebinding an der einen Stelle, an der ADR-0006 es nicht verhindern
kann, weil dort niemand gefragt wird. `docs/SECURITY.md` 3.1 und
`docs/THREAT-MODEL.md` K-02 nennen es und empfehlen eine IP-Adresse oder einen
festen Eintrag unter `resolver.overrides`.

**Nachgeholt mit HUM-114 (2026-09-07).** `docs/PROTOCOL.md` 4.9 verlangt zu
jedem neuen RPC ein CLI-Subkommando im selben Issue. `ProbeLlm` hatte keines,
weil `humanitl rules test` bis dahin mit `CLI_003` antwortete und ein zweites
Kommando neben einer fehlenden Grundlage niemandem hilft. Beide gibt es jetzt:
`humanitl rules test URL [--method M] [--upgrade websocket] [--json]` und
`humanitl llm test URL [--timeout-ms N] [--json]`. Ebenso offen bleibt:
`app/lib/core/ipc/proto_version.dart` steht noch auf Minor `1`, während der
Daemon `2` meldet — das ist verabredetermaßen keine Störung
(`docs/PROTOCOL.md` 5), und die Oberflächen-Hälfte zieht die Zahl nach.

### 4.22 Aus der Umsetzung des M2-Demoskripts (HUM-036 2026-09-04, Oberflächen-Hälfte HUM-097 2026-09-12)

Abweichungen von `backlog/sprint-2.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt. Die Oberflächen-Hälfte des
Issues steht seit HUM-097: `app/integration_test/m2_first_decision_test.dart`
fährt den Bildschirm, während der Agent hält, und der HAR-Export entsteht im
Lauf. Fehlt die Datei, überspringt `tests/e2e/m2_first_decision/run.sh` den
Zweig nicht mehr stillschweigend, sondern bricht ab; nur `M2_UI=0` schaltet ihn
ausdrücklich aus und sagt dann, was ungeprüft blieb. Der Kopf einer Gruppe
nennt seit HUM-094 den Dienst aus dem Katalog, und der Bildschirm-Zweig prüft
das an der Datei, die der Treiber schreibt.

**Fake-Upstream und Fake-Agent sind Python, keine Rust-Binaries.** Die
Spezifikation nennt einen axum-Server und ein statisch gelinktes
musl-Binary. Beide wären zwei weitere Workspace-Member samt Bauzeit in jedem
Lauf, für ein Ziel, das zurückmeldet, wonach gefragt wurde, und einen Agenten,
der eine Liste von Zeitpunkten abarbeitet. Der M1-Lauf hat für sein Ziel
denselben Weg gewählt und ihn dort begründet. In der Sandbox liegen `python3`
und `curl` unter `/usr`, das jedes Profil ohnehin nur lesbar einhängt; der Lauf
belegt vor dem ersten Schritt, dass beide da sind, und der Agent bricht mit
einer Meldung ab, wenn `curl` fehlt. `daemon/Cargo.toml` und
`tools/deps-allow.toml` bleiben damit unberührt.

**Der Agent spricht über `curl`, nicht über eine eigene HTTP-Bibliothek.**
Derselbe Grund, aus dem das Demoskript über `humanitl` fährt und nicht über
einen eigenen gRPC-Klienten (3.11): Gemessen werden soll der Weg, den ein
echter Agent nimmt. `curl` liest `HTTP_PROXY` und `CURL_CA_BUNDLE` aus dem
Umgebungs-Kit des Profils, löst deshalb selbst keinen Namen auf und spricht
ausschließlich mit dem Proxy auf `127.0.0.1:3128`.

**Das Ziel liegt auf einer Adresse aus TEST-NET-2, nicht auf `127.0.0.1`.** Die
Spezifikation stellt den Fake-Upstream auf `127.0.0.1:8443` und lenkt den Port
mit `experimental.upstream_port_map` um. Beides geht nicht: Der Proxy weist
jede aufgelöste Adresse in einem privaten Bereich ab (`ip_is_private`, ADR-006),
und `127.0.0.1` ist eine; eine Freigabe wäre dort immer `502
upstream_private_address` statt einer Antwort. Der Lauf nimmt deshalb denselben
Weg wie M1: ein eigener Netz-Namensraum, in dem `198.51.100.7` (RFC 5737) auf
`lo` liegt, und `resolver.overrides` zeigt die drei Hosts dorthin. Im eigenen
Namensraum ist der Lauf root und bindet die Ports 80 und 443 direkt, also
braucht er gar keine Umlenkung.

**`experimental.upstream_port_map` ist mit HUM-088 entfernt (2026-09-06).** Der
Schlüssel stand im Schema, wurde geprüft und hatte im Proxy nie einen Aufrufer;
von außen war er von einem wirksamen nicht zu unterscheiden. Gebaut wurde er
trotzdem nicht nachträglich, aus zwei Gründen:

1. **Er hätte auch dann nichts gerettet.** Beide Aufbauten, für die er gedacht
   war (HUM-024, HUM-036), stellen ihr Ziel auf `127.0.0.1:8443`, und
   `ip_is_private` weist eine Loopback-Adresse unabhängig vom Port ab, solange
   die Regel nicht `allow_private` setzt. Ein anderer Port an derselben
   verbotenen Adresse ist immer noch die verbotene Adresse.
2. **Kein ausgelieferter Test braucht ihn.** Die Rust-Tests des Proxys setzen
   den flüchtigen Port direkt in die Authority (`pinned_addr_used` in
   `daemon/crates/proxy/tests/dns_after_allow.rs`); der M2-Lauf bindet in
   seinem eigenen Netz-Namensraum die echten Ports 80 und 443. Beide Wege sind
   gebaut und in Gebrauch.

Das ist der Unterschied zu `resolver.test_ca`, das HUM-087 am selben Tag
verdrahtet statt gestrichen hat: Dort gab es einen ausgelieferten Lauf, der
ohne den Schlüssel das Falsche maß, und keinen zweiten Weg. Hier gibt es zwei
zweite Wege und keinen Lauf, der wartet. Ein Hebel, der beeinflusst, wohin der
Proxy seine eigene Verbindung öffnet, bekommt keinen Leser auf Vorrat.

Die Bedingung für die Rückkehr steht in `backlog/sprint-3.md` unter `## HUM-088`
als Spezifikation B und ist eng: Ein ausgelieferter Test braucht die Umlenkung
und lässt sich ohne sie nicht schreiben. Tritt sie ein, gilt derselbe Zuschnitt
wie bei `resolver.test_ca` — die Umlenkung greift nur, wenn der Mensch, der den
Daemon startet, sie auf der Kommandozeile verlangt hat, und der Schlüssel allein
bewirkt weiterhin nichts. Bis dahin steht der Pfad in `alias::RETIRED`: Eine
`config.toml`, die ihn noch setzt, bekommt `CONFIG_005` als Warnung und der
Daemon startet (4.25).

**Der Verkehr des Laufs geht über HTTPS (seit HUM-087, 2026-09-05).** Bis
dahin waren sechzehn der siebzehn Anfragen Klartext und die einzige
verschlüsselte existierte, um zu scheitern; für keinen freigegebenen oder
geblockten Fluss liefen das Prägen eines Blatts aus der eigenen CA, der
TLS-Handschlag mit dem Agenten hinter seinem `CONNECT`, die TLS-Sitzung nach
oben und der Fund im entschlüsselten Rumpf. Das war die Hauptbauart des
Produkts, und der einzige vollständige Lauf ging sie nicht. Mit
`--allow-test-ca` ist diese Abdeckung zurück: Alle siebzehn Anfragen in
`script.json` stehen auf `https://`, das Ziel bedient sechzehn davon über TLS
(die siebzehnte Klartext-Zeile in seinem Protokoll ist die
Erreichbarkeits-Probe des Laufs), und die beiden Funde entstehen jetzt in
Rümpfen, die der Proxy selbst entschlüsselt hat.

Der Fake-Upstream zeigt auf 443 ein Testzertifikat für die drei Hosts, das bei
jedem Lauf neu entsteht (`tests/e2e/fake-upstream/gen-test-ca.sh`, `umask 077`
vor der ersten Datei) und nie im Repository liegt. Der Daemon nimmt es an, weil
zwei Dinge zusammenkommen: `resolver.test_ca` zeigt auf die Wurzel, und
`start_daemon` startet ihn mit `--allow-test-ca`. Eine Hälfte allein bewirkt
nichts — der Schlüssel ohne Flag ergibt `CONFIG_011` und eine leere
Wurzelliste, das Flag ohne Schlüssel ebenso, und eine unbrauchbare Datei mit
Flag beendet den Start mit `CONFIG_010`. Eine fremde Wurzel, die ohne Flag
gälte, wäre ein Loch in `docs/SECURITY.md` 5; die Trennung ist deshalb kein
Umstand, sondern der Punkt.

Schritt 7 hält seit HUM-087 die andere Richtung fest: `200` mit dem Rumpf des
Ziels statt `502 upstream_tls`. Drei Vorkehrungen halten die Aussage ehrlich,
und alle drei gehören dazu, wenn jemand den Schritt anfasst.

Erstens der Stolperdraht, umgedreht statt gestrichen. Er prüfte die
Kommandozeilen-Fläche, solange das Flag fehlte, und stirbt heute, wenn
`humanitld --help` es **nicht mehr** kennt — mit der Anweisung, was dann
zurückzudrehen wäre. Daneben steht, dass dieser Lauf das Flag auch übergeben
hat: geprüft wird `DAEMON_ARGV` aus `start_daemon`, also das, was wirklich an
den Daemon ging, und nicht die Konstante im Skript. Eine Prüfung, die nach der
Reparatur ersatzlos verschwände, hinterließe eine Lücke genau dort, wo vorher
eine Zusicherung stand.

Zweitens die Zeile aus dem Daemon-Protokoll, ebenfalls umgedreht: Früher sagte
der Daemon, dass er den Schlüssel nicht liest, heute sagt er, dass er die
Wurzel geladen hat — mit ihrer Zahl (`"roots":1`), dem Pfad und auf der Stufe
`WARN`. Der Lauf prüft alle drei und dazu, dass kein `CONFIG_010` oder
`CONFIG_011` im Protokoll steht. Die Behauptung stammt damit vom Daemon und
nicht aus einem Ausbleiben.

Drittens die positive Kontrolle, unverändert: Ein `curl` im selben
Namensraum, mit `--cacert` auf dieselbe Wurzel, am Proxy vorbei und auf einem
eigenen Pfad (`/tls-control`), schafft den Handschlag — und derselbe Aufruf
ohne die Wurzel scheitert. Sie belegt, dass das Material gültig ist und dass
eine Prüfung dagegen überhaupt etwas entscheidet. Der eigene Pfad trennt sie im
Protokoll des Ziels von `/tls-probe`, das jetzt ebenfalls genau einmal bedient
wird; Schritt 9 zählt beide getrennt.

Dazu kommt, was der Status allein nicht sagt: Schritt 7 prüft den Rumpf, den
der Agent gesehen hat (`path` und `host` aus der Antwort des Fake-Upstreams).
Ein `200` von irgendwoher wäre sonst genauso gut wie das richtige.

Die Richtung „ohne Flag gilt die Wurzel nicht" misst der Lauf **nicht**. Sie
steht als Rust-Test in `daemon/bin/humanitld/tests/daemon_end_to_end.rs`
(`a_test_ca_is_only_trusted_with_the_flag`, `a_broken_test_ca_stops_the_start`);
eine zweite Daemon-Instanz nur dafür gehört nicht in das Demoskript.

Die Zahlen des Laufs nach der Umstellung: 69 geprüfte Behauptungen
(`M2_EXPECTED_ASSERTIONS`), 17 bediente Anfragen am Ziel (vorher 16), davon 16
über TLS, und 14 mit `200` an die Paket-Registry (vorher 13).

**Der Daemon warnt für beide verbliebenen Test-Hebel** (bis HUM-024 nur für
`resolver.test_ca`). Der Fallstrick der Spezifikation verlangt eine Warnung beim
Start, damit `resolver.overrides` und `experimental.upstream_port_map` „nie
unbemerkt in Produktion landen". `humanitld` meldet beim Start nur
`resolver.test_ca` ohne sein Flag (`CONFIG_011`, seit HUM-087) und, seit
HUM-115 auf Stufe `INFO`, den Server aus `resolver.nameserver`, den dann allein
der Hickory-Adapter fragt; eine nicht leere Zuordnungstabelle geht still durch.
Der Demolauf lebt davon, also fällt es dort nicht auf; im Alltag ist es
eine fehlende Warnung an genau der Stelle, an der die Spezifikation eine
verlangt. `resolver.test_ca` ist mit HUM-087 aus diesem Bündel heraus: Der
Schlüssel hat einen Leser, und der Daemon meldet mit `CONFIG_011`, wenn er ohne
sein Flag gesetzt ist. `experimental.upstream_port_map` ist mit HUM-088
entfallen und braucht deshalb keine Warnung mehr. Für `resolver.overrides`
steht sie seit HUM-024 (`CONFIG_016`, Stufe `WARN`, mit den Namen der Tabelle
in der Zeile); gemessen von `a_table_of_fixed_names_is_announced_at_the_start`
und seinem Gegenfall in `daemon/bin/humanitld/tests/daemon_end_to_end.rs`.

**Die Sitzungsregel entsteht in der Entscheidung, seit HUM-095 auch auf der
Kommandozeile.** `DecideRequest` trägt `remember`, legt die Regel also im selben
Aufruf an, in dem die Entscheidung fällt, und nimmt sie zurück, wenn kein Flow
entschieden wurde. Bis HUM-095 erreichte `humanitl flows decide` das Feld nicht:
Der Lauf legte die Regel über `humanitl rules add --expires session` daneben an,
und sie trug kein `created_from_flow_id` — das Abzeichen „from #n" des
Regel-Bildschirms hatte für sie nichts anzuzeigen. Jetzt trägt
`humanitl flows decide <ID> allow|block --remember <PATTERN>
[--remember-method M]… [--remember-path P] [--remember-expires WHEN]
[--remember-note TEXT]` die Regel mit, setzt `created_from_flow_id` auf die
entschiedene Id und lässt die Regel ohne eigenes Flag für die Sitzung gelten.
Der Lauf entscheidet den Stapel weiter in einer Schleife, und nur ihr erster
Durchlauf trägt `--remember`: Eine Id je Aufruf bleibt die Regel der
Kommandozeile (`daemon/bin/humanitl/src/cmd/flows.rs`), zwölf Aufrufe mit dem
Flag legten zwölf Regeln an. Ohne `--remember` bleibt `--json` das Objekt aus
`{flow_id, decision, note, applied}`; mit ihm kommen `created_rule_id` und
`created_rule` dazu. Nie `rules add` und danach `decide`: Der Rücknahmeweg des
Dienstes gilt nur für die Regel aus `remember`.

**Der Akzeptanzschritt 8 gilt trotzdem, seit HUM-097 den Bildschirm fährt.**
Hier stand, er sei „auch für die Oberflächen-Hälfte unerfüllbar, solange die
Regel neben der Entscheidung entsteht statt in ihr". Das galt nur für die
Kommandozeile: Die Oberfläche legt die Regel *in* der Entscheidung an
(`decision.dart` `remember: i == 0 ? rule : null`, `rule_sentence.dart`
`createdFrom: flow.id`, über die Leitung `convert.dart`), und das Abzeichen
zeichnet `rule_row.dart`. Der Bildschirm-Zweig des Laufs prüft beides: das Feld
`created_from_flow_id` am Daemon und das Abzeichen am Regel-Bildschirm. Seit
HUM-095 gilt der Schritt auch für den Kommandozeilen-Zweig, der dieselbe
Herkunft über `--remember` setzt.

**Die Haltefrist des Laufs ist 10 Sekunden, nicht 8, und sie ist zweierlei.**
Sie ist die Zeit, nach der die eine unentschiedene Anfrage 504 bekommt — dafür
soll sie kurz sein —, und zugleich das Budget, in dem die Kommandozeile die
zwölf gehaltenen Anfragen entscheiden muss, bevor die erste von ihnen verfällt.
Ein eigener Prozess je Entscheidung braucht davon gemessen 21 bis 30 Prozent;
auf einem langsamen Läufer wird der Lauf rot, ohne dass am Produkt etwas falsch
wäre. Das ist der eine Punkt, an dem dieses Gate an fremder Hardware wackeln
kann. HUM-095 nimmt ihn nicht weg: Es bringt `--remember` in die Entscheidung,
lässt es aber bei genau einer Id je Aufruf, also bleiben es zwölf Prozesse. Das
Budget verschwindet erst, wenn ein Aufruf mehrere Ids trägt (HUM-090 `--also`);
dann reichen 8 Sekunden wieder.

**`state:blocked` und `findings:>0` sind nicht dasselbe Paar wie in der
Spezifikation.** `state:` vergleicht gegen die sieben Zustände des Automaten,
und `blocked` ist keiner davon (4.18). Eine Zeitüberschreitung ist ausserdem
`decision = timed_out` mit `block_reason = timeout`, nicht `decision = block`:
Der Lauf zählt deshalb `decision:block` (eine Zeile, der Block eines Menschen)
und `decision:timed_out` (eine Zeile) getrennt und prüft die Gründe über
`reason:user` und `reason:timeout`.

**Der Export wird ohne die Oberfläche als Menge geprüft, nicht als Datei.** Das
HAR entsteht in `app/lib/features/history/export/har.dart`, also in der
Oberfläche; ohne sie gibt es keine Datei. Der Lauf prüft statt dessen die
Menge, aus der der Export entsteht: siebzehn Flüsse, fünfzehn `allow`, ein
Block eines Menschen, eine Zeitüberschreitung, zwei mit Funden, zwei durch die
Sitzungsregel. Sobald die Oberflächen-Hälfte da ist, prüft Schritt 10
zusätzlich die geschriebene Datei.

**`tests/e2e/lib.sh` zählt die Behauptungen.** `e2e_check` erhöht
`E2E_ASSERTIONS`, durch das jede Behauptung geht. Der M2-Lauf vergleicht den
Zähler am Ende mit einer festen Zahl im Skript und scheitert, wenn weniger
gelaufen sind: Ein Demoskript, das grün ist, weil ein Zweig übersprungen wurde,
ist schlimmer als keines. Beim M1-Lauf läuft der Zähler mit, ohne dass er ihn
prüft.

**Der Einstieg `tests/e2e/run.sh` fährt beide Demos.** Ein Meilenstein, ein
Skript, und jedes bleibt stehen (BACKLOG.md 8). `E2E_ONLY=m1` oder `m2` fährt
eines davon; die CI nutzt das, weil M1 im Job `e2e` und M2 im Job `e2e-xvfb`
läuft. Der zweite Lauf baut nicht noch einmal.

**Jede Demo hat ihr eigenes Artefakt-Verzeichnis.** M1 schreibt nach
`target/e2e/m1`, M2 nach `target/e2e/m2`, und jede räumt vor dem Lauf nur ihr
eigenes leer. Vorher lag M1 direkt in `target/e2e` und begann mit `rm -rf`
darauf — wer die Demos in der anderen Reihenfolge fuhr, verlor damit die
Artefakte der anderen. Die CI lädt weiter `target/e2e` als Ganzes hoch.

**Ein Abbruch bricht ab.** `e2e_trap` in `lib.sh` hängt den Aufräumer nicht nur
an `EXIT`, sondern auch an `INT`, `TERM` und `HUP`, und endet dort mit 130. Der
Grund ist gemessen: Ein Demoskript wartet die meiste Zeit in `wait` auf einen
Hintergrundprozess; trifft `SIGINT` die Shell dort und ist kein eigener Handler
gesetzt, bricht nur der Wartelauf ab, das Skript läuft weiter, entscheidet
weiter und meldet am Ende „OK". Wer abgebrochen hat, bekäme einen grünen
Bericht über einen Lauf, den er beendet zu haben glaubte; und wer statt dessen
hart tötet, lässt Daemon, Ziel, Sandbox-Baum, Shim, Agent und die privaten
Schlüssel des Laufs stehen. Beide Demos benutzen `e2e_trap`, und beide räumen
ihren Baum unter `/tmp` am Ende weg — auch nach einem Abbruch.

**Der Isolationsbericht wird gelesen, nicht nur geschrieben.** `humanitl
sandbox run -v` schreibt die drei Zeilen `check <name> pass|FAIL: <evidence>`
nach stderr, und `sandbox run` beendet die Sandbox mit Exit 3, sobald eine
davon rot ist. Beendet, nicht verhindert: Der Befehl ist zu diesem Zeitpunkt
schon gestartet (korrigiert 2026-09-04, HUM-041; `docs/THREAT-MODEL.md` K-15).
Der M2-Lauf prüft die Zeilen deshalb ausdrücklich: Er ist der
einzige Lauf, in dem die Sandbox echten Verkehr trägt, und ein Bericht, in den
niemand sieht, ist kein Beleg. Drei Zusicherungen, aus derselben Datei, die
auch der Agent beschrieben hat.

**Zusicherungen, die aus zwei Gründen leer sein könnten, kommen paarweise.**
Eine Zahl null am Ziel („die geblockte Anfrage kam nie an") ist ohne
Gegenstück auch dann grün, wenn das Ziel gar nicht lief; ein leeres Feld in der
Ausgabe des Agenten auch dann, wenn er nie gestartet ist. Deshalb hängt in
diesem Lauf jede solche Null an einer positiven Zahl aus derselben Quelle: die
Null-Treffer im Protokoll des Ziels an den sechzehn bedienten Anfragen darin,
die leeren Agentenfelder an den siebzehn Zeilen seiner Ausgabe, der
gescheiterte Handschlag an dem, der mit derselben Wurzel gelingt. Wer eine
weitere Zusicherung dieser Form hinzufügt, bringt ihr Gegenstück mit.

**Beide Hälften des M2-Gates stehen (HUM-097, 2026-09-12).** HUM-036 verlangt
den vollen Kreislauf mit echtem Daemon, echter Sandbox **und echtem UI unter
xvfb**, samt gültiger HAR-Datei, und `CONTRIBUTING.md` erklärt M2 zur
Voraussetzung für jeden Merge ab Sprint 3. Bis HUM-097 lief nur die Hälfte, die
ohne Oberfläche prüfbar war, und `run.sh` meldete trotzdem Erfolg — genau die
Sorte Behauptung, die 4.13 verbietet. Jetzt startet der Bildschirm-Treiber
(`app/integration_test/m2_first_decision_test.dart`) **vor** dem Agenten,
entscheidet die Abschnitte 2 bis 4, während gehalten wird, und schreibt am Ende
die HAR-Datei, die Schritt 10 zurückliest. Ein grünes `e2e-xvfb` heißt damit
„M2 hält".

**Die Naht zwischen Skript und Bildschirm sind zwei Handschläge über Dateien.**
Beide Seiten warten aufeinander, und beide Wartezeiten haben einen Grund:
`HUMANITL_E2E_READY` schreibt der Treiber, sobald der Bildschirm steht und der
Daemon ihm geantwortet hat — erst danach startet `run.sh` den Agenten, denn der
Stapel hat ab der ersten Anfrage nur die Haltefrist, und ein `flutter`, das in
dieser Zeit noch baut, verbrauchte sie. `HUMANITL_E2E_GO` schreibt `run.sh`,
sobald es die Ids des Stapels festgehalten hat — erst danach entscheidet der
Treiber, denn die Abschnitte 6 und 8 vergleichen gegen diese Ids und gegen die
Id der Sitzungsregel, und beide gäbe es nicht mehr, wenn der Bildschirm
schneller wäre. `M2_EXPECTED_ASSERTIONS` wird deshalb je Zweig geführt: Mit
Oberfläche entfallen die Abschnitte 2 bis 4 und Schritt 10 kommt dazu.

**Was ein grüner M2-Lauf trägt, und was nicht.** Ein Gate ist nur so viel wert,
wie ein späterer Leser über seine Reichweite weiß; der Kopf von `run.sh`
wiederholt das, damit niemand dafür diesen Abschnitt suchen muss. Er sagt
nichts über eine zweite Sitzung, über Neustarts (das prüft M1), über OpenCode
(HUM-046) und über Benachrichtigungen (abgeschaltet). Und er sagt nichts über
die Richtung „ohne Flag gilt die Wurzel nicht": Er fährt mit
`--allow-test-ca`, und die andere Richtung misst der Rust-Test
`a_test_ca_is_only_trusted_with_the_flag` (HUM-087, Absatz oben). Mit `M2_UI=0`
sagt er zusätzlich nichts über den Bildschirm und nichts über das HAR-Format;
der Schalter ist für Maschinen ohne `flutter` oder `xvfb`, die CI fährt ohne
ihn.

Den MITM-Pfad übt er seit HUM-087 (2026-09-05): Alle siebzehn Anfragen gehen
über `https://`, das Ziel bedient sechzehn davon über TLS, und die beiden Funde
entstehen in Rümpfen, die der Proxy selbst entschlüsselt hat. Bis dahin stand
hier das Gegenteil, und ein grüner Lauf war kein Beleg für die Hauptbauart des
Produkts.

### 4.23 Aus der Umsetzung der Profile (HUM-066, 2026-09-04)

Abweichungen von `backlog/sprint-3.md`, die dauerhaft gelten. Wo die
Spezifikation oder 4.4 anderes sagt, gilt dieser Abschnitt.

**Sieben Ebenen statt sechs.** Die Präzedenz aus 3.7 und 4.4 bekommt eine
zweite Profil-Ebene: eingebaute Vorgabewerte, `config.toml`, Profil `default`,
gewähltes Profil, Projekt-Profil, Umgebung, Kommandozeile. `default` gilt
immer, auch wenn ein anderes Profil gewählt wurde; das gewählte liegt darüber.
Beide Ebenen nehmen die Datei aus `$XDG_CONFIG_HOME/humanitl/profiles/`, sonst
die eingebettete Fassung. `docs/CONFIG.md` und `docs/profiles.md` sind die
Beschreibung.

**Das mitgelieferte Profil `default` setzt keinen Wert.** Es liegt über
`config.toml`; ein Wert darin — auch einer, der nur den Vorgabewert wiederholt,
wie ihn das Beispiel im Issue zeigt — machte die Datei des Nutzers für diesen
Schlüssel wirkungslos, ohne dass er es sähe. Der gängige Fall steht deshalb als
Kommentar in `profiles/default.toml`, und der Test
`the_default_profile_sets_no_value` hält es fest. `llm-only` setzt sehr wohl
Werte: es zu wählen ist eine ausdrückliche Entscheidung und soll `config.toml`
überstimmen.

**Ein Profil hat vier Schlüssel, nicht fünf.** `name`, `description`,
`[config]` und `[rules]`. Der Block `[agent]` aus 4.11 entfällt: `agent.adapter`
und `agent.command` sind Konfigurationsschlüssel und stehen unter
`[config.agent]`. Ein `[agent]` auf der obersten Ebene ist damit `CONFIG_002`
mit dem Hinweis auf `[config.agent]`, statt still übergangen zu werden;
`PROFILE_PASSTHROUGH` gibt es nicht mehr, an seine Stelle tritt
`humanitl_config::PROFILE_KEYS`.

**`ConfigOverlay` ist eine Menge von Blattpfaden, kein `Option`-Spiegel von
`Config`.** Die Spezifikation skizziert „`Config` mit allen Feldern
`Option<T>`". Gemischt wird aber ohnehin auf Blattpfaden, und ein zweiter, von
Hand gepflegter Typ mit denselben vierzig Feldern wäre die doppelte Pflege, die
ADR-011 ausschließt. `ConfigOverlay` hält deshalb `BTreeMap<Blattpfad, Wert>`;
feldweise wirkt es dadurch von selbst, und eine freie Tabelle bleibt ein Blatt.

**`EffectiveConfig` heißt weiter `Resolved`.** Der Typ aus HUM-062 hat schon
`config` und `origins`; dazu kommen `profiles: Vec<Profile>` und die Methode
`profile_chain() -> Vec<Origin>`. Ein zweiter Name für dieselbe Sache hätte
jeden Aufrufer in `humanitl-ipc`, `humanitl-proxy` und beiden Binaries berührt,
ohne etwas auszusagen. `Origin` bekommt die Variante `ProfileBuiltin(String)`
(`kind()` = `profile_builtin`), die Ränge rücken auf 0..6.

**`resolve()` nimmt `Env` und `&[(String, String)]`.** Die Signatur der
Spezifikation (`env: &[(String,String)]`, `cli: &CliOverrides`) hätte zwei neue
Typen neben `Env` und `Sources::cli` gestellt. Es gilt
`resolve(&ProfileSelection, work_dir: Option<&Path>, &Env, &[(String, String)])`;
daneben steht `sources_for(..)` mit denselben Argumenten für Aufrufer, die vor
dem Laden noch an den Quellen etwas ändern (die Kommandozeile mit `--config`).

**`--profile` benennt zwei Dinge, und eine Regel unterscheidet sie.**
**Verworfen am 2026-09-04, siehe den Nachtrag am Ende dieses Abschnitts. Die
Fassung hier ist nicht mehr gültig und steht nur noch da, damit die Begründung
der Rücknahme einen Bezug hat.** 3.8 nennt
`--profile NAME` sowohl für `humanitl run` (Sitzungsprofil) als auch für
`humanitl sandbox run|argv` (bwrap-Profil unter `profiles/sandbox/`). Es ist
deshalb kein Zweitname von `--sandbox-profile` mehr, sondern ein eigenes
globales Argument: Gibt es ein Sitzungsprofil dieses Namens, ist es gemeint;
sonst benennt der Name das bwrap-Profil und landet als `sandbox.profile` auf der
Kommandozeilen-Ebene. `--profile test` verhält sich damit wie bisher (die
Escape-Tests und `tests/e2e` bleiben unberührt), und `--profile llm-only` lässt
`sandbox.profile` in Ruhe, statt eine Datei `profiles/sandbox/llm-only.toml` zu
suchen, die es nicht gibt. `humanitl run` ist die Ausnahme und immer streng:
dort ist `--profile` das Sitzungsprofil, ein unbekannter Name ist `CONFIG_001`,
und wer das bwrap-Profil meint, schreibt `--sandbox-profile`.
`humanitl_config::discover_with` bleibt entsprechend nachsichtig,
`humanitl_config::resolve` ist streng.

**Drei Grenzen für das Projekt-Profil statt einer.** Zu `x-project-scope` aus
4.11 kommen zwei dazu: Ein `[rules]`-Block im Projekt-Profil ist `CONFIG_003` —
ein geklontes Repository entscheidet nicht, was die Sandbox verlassen darf —,
und `sandbox.mounts.extra_ro` / `sandbox.mounts.extra_rw` aus dieser Ebene sind
`CONFIG_003` mit dem Satz, dass nur globale Profile Host-Pfade einhängen dürfen.
Die Schlüssel stehen nicht im Schema (Einhängungen wohnen im Sandbox-Profil);
ohne diese Ausnahme wäre die Antwort „unbekannter Schlüssel, meintest du
`sandbox.profile`?" und damit die irreführendste, die möglich ist.
`hold.ask_mode` bleibt entgegen dem Text des Issues gesperrt: 4.11 führt es als
`denied`, und Abschnitt 4 geht vor.

**Zwei neue Diagnose-Codes.** `CONFIG_007` (Warning) für ein Projekt-Profil, das
einem anderen Konto gehört — das Issue nennt dafür `CONFIG_004`, die Nummer ist
seit 4.11 für den Ersatz des Laufzeitverzeichnisses vergeben, und eine Nummer
wird nie wiederverwendet. `CONFIG_008` (Info), wenn eine eigene Profildatei ein
mitgeliefertes Profil desselben Namens verdeckt und sich von ihm unterscheidet;
eine wortgleiche Kopie wird nicht gemeldet. Der Bereich `CONFIG` hat damit noch
`009` frei und muss für den übernächsten Code wachsen.

**`Env::default()` trägt die Nutzerkennung des Prozesses.** Bisher war sie 0,
weil `Default` abgeleitet war, während `Env::from_pairs` schon `current_uid()`
setzte. Seit `CONFIG_007` die Kennung gegen den Besitzer einer Datei hält, machte
die 0 aus jeder Datei die eines Fremden. Wer eine feste Kennung braucht, nimmt
`Env::with_uid`.

**Regeln aus einem Profil reisen als Dokument, nicht als `Rule`.**
`humanitl-config` darf nicht auf `humanitl-rules` zeigen (`deps-allow.toml`).
`Profile::rules_document()` liefert die Regeln aus `[rules].inline` deshalb als
JSON, das gültiges YAML ist und das `humanitl_rules::parse_rules` unverändert
liest; `Profile::rule_files()` liefert die Pfade aus `[rules].files`, relativ zur
Profildatei aufgelöst. Die Test-Abhängigkeit auf `humanitl-rules` steht unter
`[dev-dependencies]` und zeigt damit nicht nach außen.

**`humanitl run` löst auf und startet nichts.** Bis HUM-067 endet es weiter mit
`CLI_003`; neu ist, dass es vorher `Context::session()` ruft. Ein Projekt-Profil,
das Host-Pfade einhängen will oder einen gesperrten Schlüssel setzt, verweigert
damit schon hier den Start mit `CONFIG_003`. Die aufgelöste Sitzung steht unter
`-v` auf `stderr`; `stdout` bleibt leer, weil es kein Ergebnis gibt.

#### Nachtrag aus dem Review von HUM-066 (2026-09-04)

Sechs Befunde, alle übernommen. Wo dieser Nachtrag dem Text darüber
widerspricht, gilt der Nachtrag.

**Ein Projekt darf mit `name` nur ein mitgeliefertes Profil wählen.** Vorher
setzte der `name` des Projekt-Profils jedes Profil des Nutzers als Ebene 4 ein.
Ein geklontes Repository kam damit über den Umweg an jeden Schlüssel, den ihm
die Projekt-Ebene verwehrt: `.humanitl/profile.toml` mit `name = "loose"`, und
`agent.command` und `sandbox.profile` aus `loose.toml` galten — der Prozess in
der Sandbox und ihre Einhängefläche. `name` wählt jetzt nur unter
`BUILTIN_PROFILES`; ein anderer Wunsch wird übergangen und mit `CONFIG_009`
(Warning) gemeldet. Wer sein eigenes Profil meint, nennt es mit `--profile`.
Damit hat das Projekt-Profil vier Grenzen statt drei, und die erste trägt die
anderen drei.

**Das Projektverzeichnis ist `sandbox.work_dir`, nicht das aktuelle
Verzeichnis.** Vorher wurde das Projekt-Profil immer unter `cwd` gesucht: Mit
`--work` von außen sah niemand das Profil des Projekts, und stand die Shell in
einem feindlichen Repository, wirkte dessen Profil auf eine Sitzung, die
woanders arbeitete. `sources_for` lädt deshalb die Ebenen 1 bis 4 samt Umgebung
und Kommandozeile einmal vorab, nimmt `sandbox.work_dir` (sonst `cwd`) und sucht
erst dort. Zirkelfrei, weil der Schlüssel auf der Projekt-Ebene gesperrt ist.

**Die elfte Abweichung ist zurückgenommen: `--profile` bekommt seine Bedeutung
vom Unterkommando, nicht von der Platte.** Das ist keine Behebung im Rahmen der
alten Regel, sondern deren Verwerfung — wer oben die elfte Abweichung liest,
liest eine Fassung, die nicht mehr gilt.

Verworfen wurde die Regel „gibt es ein Sitzungsprofil dieses Namens, ist es
gemeint; sonst das bwrap-Profil". Sie machte die Bedeutung eines Arguments von
der Anwesenheit einer Datei abhängig, und das hat zwei Folgen, die eine Regel
nicht haben darf. Erstens kippte sie im Betrieb: Legt jemand ein
`profiles/test.toml` an — und `docs/profiles.md` lehrt genau das —, dann meint
`sandbox run --profile test` plötzlich etwas anderes, die `/tests/escape`-
Einhängung verschwindet lautlos und `sandbox.profile` bleibt still auf
`default`. Zweitens verschluckte sie einen Fehler: Ein Profil, das existiert,
sich aber nicht lesen lässt, galt als „kein Sitzungsprofil"; der Aufruf lief mit
Exit 0, ohne Befund und mit der anderen Bedeutung weiter — im Widerspruch zu dem
Satz, den derselbe Code schreibt („Nothing starts while it does not parse").

Es gilt stattdessen: Unter `humanitl sandbox` benennt `--profile` das
bwrap-Profil unter `profiles/sandbox/`, überall sonst das Profil der Sitzung.
Zwei Bedeutungen, eine Zuordnung, und die steht am Kommando. `cmd::ProfileMeaning`
trägt sie, `main::profile_means` trifft sie am `Cmd`. `Context::session`
entfällt; `Context::config` ist der eine, strenge Weg, und
`profile_is_a_session_profile` gibt es nicht mehr.

**`profile_exists` fragt nach der Datei, nicht nach ihrem Inhalt.** Ein Profil,
das sich nicht lesen lässt, ist ein Profil und wird beim Laden zu `CONFIG_001`.

**`discover_with` ist so streng wie `sources_for` und gibt ein `Result`.** Zwei
Auflösungen mit verschiedener Strenge nebeneinander waren die eigentliche
Fehlerquelle; es gibt nur noch eine. Zusätzlich prüft die Stelle, die aus einem
Namen einen Pfad macht (`resolve::layer`), den Namen selbst: Ein `../` erreicht
keine Datei außerhalb des Profilverzeichnisses, unabhängig davon, ob ein Mensch
ihn tippen könnte.

**Die Rangfolge der Herkunft ist ein Band, kein Vergleich.**
`Origin::ProfileBuiltin` und `Origin::ProfileGlobal` teilen sich Rang 2; die
Ränge darüber rücken auf 3, 4, 5. Welche von zwei Ebenen gewonnen hat,
entscheidet der Ebenen-Index, den `load::Merge` mitführt, nicht `rank()`. Vorher
benannte `alias_diagnostics` in der Mischung „eigenes `default.toml` auf Ebene 3
plus eingebettetes `llm-only` auf Ebene 4" den falschen Gewinner und hätte dem
Nutzer gesagt, er solle die falsche Zeile löschen.

**Der Bereich `CONFIG` reicht bis 019.** `CONFIG_009` ist der Befund für einen
übergangenen Profilwunsch des Projekts; mit `007` und `008` wäre der alte
Bereich bis `009` sonst voll gewesen. Die Tabelle `AREAS` und
`docs/DIAGNOSTICS.md` sind nachgezogen.

**Ein Name wird geprüft, wo er entsteht, nicht wo er dasteht.** `Profile::parse`
prüfte `check_name` nur am ausdrücklich gesetzten `name`. Fehlt der Schlüssel —
was erlaubt ist und wozu die Meldung bei einem Namenskonflikt sogar rät —, kam
der Name aus dem Dateistamm und blieb ungeprüft; ein `Work.Profile.toml` trug
seinen Stamm durch Auflösung, Herkunftsanzeige und Profil-Kette. Die Prüfung
steht jetzt hinter der Auswahl, also am Namen, der gilt.

**Eine Liste, die ein kaputtes Profil als brauchbar ausgibt, lädt zum Fehlschlag
ein.** Verdeckte eine unlesbare Datei ein mitgeliefertes Profil, zeigte
`humanitl config schema --profiles` weiter die Einbettung mit `bundled`, obwohl
`resolve::layer` die Datei nimmt und jeder Aufruf mit `CONFIG_001` endet.
`ProfileSummary` trägt deshalb `broken`, und ein Fehlschlag bekommt seine Zeile
an derselben Stelle wie ein Erfolg; die Kommandozeile schreibt `(does not load)`
hinter die Herkunft. Die Befunde stehen weiterhin daneben.

### 4.24 Aus der Umsetzung des Meta-Endpunkts (HUM-073, 2026-09-04)

Abweichungen von `backlog/sprint-3.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt.

**`FlowEvent::AgentAsk` liegt in `event.rs`, nicht in `flow.rs`.** Die
Spezifikation nennt `daemon/crates/core-types/src/flow.rs`; der Ereignistyp
wohnt aber seit HUM-004 in `event.rs`, und `flow.rs` trägt den
Zustandsautomaten. Die Variante trägt `ask_id`, `at`, `text` und
`suggested_host` — nicht `{ text, ts }` wie im Ziel des Issues —, weil die
Proto-Nachricht `FlowEvent.AgentAsk` diese drei Felder schon vorsah. `AskId`
ist eine neue typisierte Id in `ids.rs`: Eine Bitte ist kein Flow, hat aber
eine Kennung, damit die Oberfläche zwei gleichlautende Bitten auseinanderhält.

**Die Weiche liegt hinter der Authority-Prüfung und vor allem anderen.** Sie
steht in `FlowHandler::handle_request` unmittelbar nach
`connect::check_authority` und vor dem Puffern des Bodys, den Detektoren, der
Regelauswertung und jeder Namensauflösung. Hinter der Prüfung, damit sie auf
dem geprüften Ziel arbeitet: Ein `CONNECT github.com:443` mit
`Host: humanitl.internal` darin ist ein Widerspruch und wird geblockt, nicht
beantwortet; sonst wäre die Weiche über eine Kopfzeile steuerbar. Über CONNECT
zum reservierten Namen selbst kommt die Anfrage über denselben Weg an.

**Der reservierte Name ist der Name, nicht ein Dienst auf einem Port.**
`is_meta_host` vergleicht den normalisierten `HostName`. `HUMANITL.INTERNAL`
und `humanitl.internal.` sind derselbe Name und lösen die Weiche aus — genau
dafür normalisiert `HostName::parse`. Jeder Port desselben Namens gehört
ebenfalls dem Endpunkt: Ginge `humanitl.internal:8080` durch die Regeln, könnte
eine Freigabe dafür eine Namensauflösung auslösen, und ADR-014 schließt aus,
dass der Name je aufgelöst wird. Ein Name, der nur so *aussieht* —
`evil-humanitl.internal`, `sub.humanitl.internal`,
`humanitl.internal.evil.io` —, ist ein gewöhnlicher Host und läuft durch die
Regeln.

**Meta-Anfragen erzeugten zunächst keinen Flow; seit HUM-103 tun sie es, ohne
Entscheidung.** Die Spezifikation von HUM-073 wollte sie „im Recorder als Flow
mit `state=Recorded`, `decision=meta`" sehen. Der Zustandsautomat kannte keinen
Weg von einer Nicht-Sperre nach `Recorded`, und eine erfundene Entscheidung wäre
eine Behauptung über einen Menschen, der nichts getan hat (4.13); bis HUM-103
entstand für `/` und `/why` deshalb gar kein Flow, und sichtbar wurde allein
`/ask` als `FlowEvent::AgentAsk` und als Karte. Seit HUM-103 gibt es die Zeile,
und sie trägt **kein** `decision=meta`, sondern die Spalte `flows.meta` neben
der Entscheidung; wie das gebaut ist, steht in 4.27.

**Das Ratenlimit ist ein gleitendes Fenster.** Zehn angenommene Bitten je
Sitzung in sechzig Sekunden, gezählt über die Zeitpunkte der angenommenen
Bitten. Ein fester Minutenzähler ließe zwanzig Bitten in zwei Sekunden durch,
wenn sie um die Grenze herum liegen. Eine abgelehnte Bitte belegt keinen Platz,
sonst sperrte sich ein Agent, der einmal zu schnell war, dauerhaft selbst aus —
und **die Reihenfolge der Prüfungen in `/ask` gehört zu dieser Zusage**: erst
die Länge des Rumpfes, dann Säuberung und Leerprüfung, und erst danach der
Platz im Fenster. Andersherum verbrauchten zehn leere Rümpfe das Fenster, und
die Grenze wäre eine Waffe gegen den, den sie schützt. Die Fenster werden bei
jedem Zugriff gegen `now` beschnitten und danach die leeren weggeworfen, in
dieser Reihenfolge; sonst bliebe das Fenster einer Sitzung, die nicht mehr
fragt, für immer nicht-leer und die Tabelle wüchse über die Laufzeit des
Daemons (`MetaEndpoint::tracked_sessions` macht das prüfbar). Die Zeit kommt
aus `MetaClock`, nie aus der Wanduhr; die Antwort `429` trägt `Retry-After`.

**Was `/` zeigt und was nicht.** Eine Zeile je Regel mit Aktion, Methoden,
Host (mit Port, wenn die Regel einen verlangt), Pfad und Ablauf, dazu die
Vermerke `(llm passthrough)` und `(bundled)`; die letzte Zeile ist der Ausgang
ohne Treffer (`ask`, Spalte `default`). Nie Notiz, `created_from`, Regel-Id
oder Position. Abgeschaltete, abgelaufene und fremde Sitzungsregeln stehen
nicht in der Liste: Sie entscheiden nichts. Die Reihenfolge ist die von
`RuleSet::evaluate` — erst die Regeln dieser Sitzung, dann alle übrigen. Jedes
Feld läuft durch `sanitize_note`, weil ein Pfadmuster aus `rules.yaml` sonst
eine zweite Zeile in die Ausgabe schreiben könnte.

**`/why/<id>` antwortet nur für Flows derselben Sitzung.** Ein Flow einer
anderen Sitzung wird behandelt, als gäbe es ihn nicht (`404`), ebenso eine
unlesbare Id. `note=` trägt die Notiz **der Entscheidung**
(`Decision::Block { note }`, HUM-072), nie die Notiz einer Regel; sie steht als
letztes Feld der Zeile, weil sie das einzige mit Leerzeichen ist. Ein noch
nicht entschiedener Flow antwortet `decision=pending reason=<zustand>`.

**Der Vorschlag für das Regel-Blatt entsteht im Daemon, und er trägt den
Pfad.** `suggested_target` sucht die **erste** Fundstelle von `http://` oder
`https://` im gesäuberten Text, wirft Benutzerangaben vor einem `@` und den
Port weg und lässt das Ergebnis durch `HostName::parse`. Vorgeschlagen wird nur
ein DNS-Name mit mindestens einem Punkt; eine Adresse, ein einzelnes Label
(`https://ein Satz` liest sich als Host `ein`) und `humanitl.internal` selbst
ergeben keinen Vorschlag. Ist die erste Fundstelle kaputt, wird nicht
weitergesucht: Sonst lenkte ein Text den Blick des Menschen auf die eine und
den Vorschlag auf die andere URL.

Der Pfad derselben URL reist als `suggested_path` mit (Proto-Feld 4 in
`FlowEvent.AgentAsk`) und ist der Grund, warum es das Feld gibt: **Ohne ihn
wäre eine Regel aus einer Bitte eine Freigabe für jeden Pfad und jede Methode
des Hosts, während der Agent nach genau einer Adresse gefragt hat.** Query und
Fragment fallen weg (ein Glob vergleicht Pfad *und* Query), ein `*` aus dem
Text des Agenten macht den Vorschlag ungültig statt weit, alles außerhalb der
sichtbaren ASCII-Zeichen fällt aus, und `/` allein zählt als „kein Pfad". Genau
dieser Fall ist der, den das Blatt ausdrücklich benennen muss.

**Die Karte steht über der Warteschlange, nicht in ihr.** `AgentAskStrip` hängt
im `QueuePane` zwischen Kopfzeile und `AnimatedList`. Eine Bitte ist keine
angehaltene Anfrage; als Zeile in der Liste könnte sie mit einer verwechselt
werden, und sie hätte Anteil an Auswahl, Gruppierung und Einfrieren, die alle
eine `FlowId` voraussetzen. Der Text wird als `Text` gezeichnet, nie als
`Text.rich` und nie als Verweis, in der Schreibmaschinenschrift und unter dem
Abzeichen „Agent" im Violett der Durchreiche: Er ist Zitat, keine Meldung des
Programms.

**Das Regel-Blatt der Intercept-Seite ist klein und eigen.** Ein „HUM-028-Sheet"
gibt es nicht: HUM-028 ist der `RememberGrid` in der Aktionsleiste, und der
Editor der Regel-Seite ist von `features/intercept` aus unerreichbar, weil eine
Feature-Schicht keine andere importiert (`tools/check-deps.sh`). Die Karte
öffnet deshalb ein eigenes `HSheet` mit Host, Pfad, Aktion und Dauer. Es legt
nichts an, bis der Mensch den Knopf drückt, und beide Felder bleiben änderbar —
die Vorschläge stammen aus Text, den der Agent geschrieben hat.

**Keine Vorauswahl bei der Aktion.** Das eine Feld, das entscheidet, ob Verkehr
fließt, wird von Hand gewählt; der Knopf bleibt aus, bis das geschehen ist. Ein
vorgewähltes `allow` machte aus einem bestätigenden Klick einen Netzzugang, der
aus der Bitte eines Programms entstand, dem wir nicht trauen. Ein vorgewähltes
`ask` wäre die andere Falle: Es schriebe eine Regel, die nichts ändert — `ask`
gilt ohnehin ohne Regel —, und der Mensch ginge in dem Glauben weg, er habe
etwas eingerichtet (4.13). Ist das Pfad-Feld leer, steht im Blatt der Satz, dass
die Regel jede Methode und jeden Pfad des Hosts abdeckt.

**Nichts wird rechts abgeschnitten.** Der vorgeschlagene Host stand mit
`TextOverflow.ellipsis` in der Karte; aus `pypi.org.attacker.com` wurde
`pypi.org…`. Das ist Domain-Täuschung durch die eigene Oberfläche, genau in dem
Augenblick, in dem ein Mensch entscheidet. Der Name bricht jetzt um. Die
registrierbare Domäne wird auch nicht hervorgehoben: Der Vorschlag des Agenten
ist ein Text aus der Sandbox und gehört zu keinem Flow, also sagt der Daemon zu
ihm keinen Apex — `FlowSummary.apex` (HUM-091) hängt an einer Anfrage —, und
ein hier abgeleiteter wäre dieselbe Täuschung mit umgekehrtem Vorzeichen.

**Gestapelte kombinierende Zeichen werden begrenzt, und die Karte clippt
trotzdem.** `sanitize_note` lässt höchstens `MAX_COMBINING_MARKS` (zwei)
kombinierende Zeichen je Basiszeichen stehen; sechzig Akzente auf einem `a`
laufen sonst über alles, was daneben steht. Die Prüfung `is_combining` deckt die
reinen Kombinationsblöcke ab und ist **keine** vollständige Prüfung der
Eigenschaft `Mn` — eine vollständige bräuchte eine Bibliothek und damit einen
Eintrag in `daemon/Cargo.toml`. Weil sie unvollständig ist, deckelt die Karte
zusätzlich ihre Zeilen (`agentAskMaxLines`) und beschneidet ihren Rahmen; das
gilt für jedes Zeichen, gleich aus welchem Block.

**Ein Fehlschlag beim Anlegen bleibt sichtbar.** Scheitert `AddRule`, steht der
Satz des Daemons im Blatt und der Entwurf bleibt stehen. Ein still gescheitertes
Anlegen ist schlimmer als eines, das nie versucht wurde: Der Mensch geht in dem
Glauben weg, die Regel gebe es. Der Host wird vorher mit `hostPatternProblem`
geprüft, damit ein untauglicher Vorschlag gar nicht erst hinausgeht.

### 4.17 Aus der Umsetzung des Sandbox-Bildschirms (HUM-040, 2026-09-04)

Abweichungen von `backlog/sprint-3.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt.

**Die Einhängetabelle wird aus der Kommandozeile gelesen, nicht daneben
geführt.** `daemon/crates/ipc/src/sandbox.rs` baut den Argumentvektor mit
`SandboxProfile::to_bwrap_args` und liest die Tabelle anschließend aus genau
diesem Vektor (`--ro-bind`, `--bind`, `--ro-bind-data`, `--tmpfs`, `--proc`,
`--dev`, `--symlink`, bis zum ersten `--`). Eine zweite Buchführung aus den
Abschnitten des Profils wäre die naheliegende Umsetzung und hätte den Fehler,
den dieser Bildschirm nicht haben darf: Sie könnte von der Zeile abweichen, die
wirklich startet. So ist ein Mount, der in der Zeile steht, zwangsläufig auch in
der Tabelle. Die Spalte „Woher" ist die einzige Ableitung daneben; sie ist eine
Zuordnung des Ziels und keine zweite Quelle.

**Werte der Umgebung gehen nach einer Erlaubnisliste, nicht nach einer Liste
verdächtiger Namen.** Die Spezifikation sieht einen Reveal-Toggle vor, der den
maskierten Wert zeigt, und nennt als Regel die Endungen `_TOKEN`, `_KEY`,
`_SECRET`, `PASSWORD`. Beides gilt nicht mehr.

Die Endungsregel ist fail-open, und ihre Lücken sind die gefährlichen:
`AWS_ACCESS_KEY_ID` endet auf `_ID`, `DATABASE_URL` trägt das Passwort in der
URL, `GH_PAT`, `AUTHORIZATION` und `APIKEY` heißen nach gar nichts. Sie wäre
auch nicht zu schließen: Zwei der drei Quellen der Umgebung sind offen und vom
Menschen geschrieben — das `[env]` eines eigenen Profils und `sandbox.env` aus
`config.toml`, und genau dort landet später die Zugangsdaten-Injektion. Über
einem offenen Namensraum kann keine Namensregel vollständig sein.

`humanitl_ipc::sandbox::visible_env` (bis GitHub #197 die Konstante
`VISIBLE_ENV`; die Namen der Adapter kommen seitdem aus ihren
Beschreibungen) dreht die Richtung um: Gezeigt wird nur,
was der Bildschirm als Beleg braucht — wohin der Agent darf (Proxy), wem er
glaubt (Zertifikate), wo er steht (Pfade, Sprache, XDG) und was ihn steuert (die
fünf Variablen des Shims, `HUMANITL_SESSION`, die zehn des Adapters). Jeder
andere Wert bleibt zurück, auch ein harmloser. Damit ist eine neue Variable
stumm statt versehentlich sichtbar, und die Vorgabe steht auf der sicheren Seite
(4.13). Die Namen des Shims und des Adapters stehen als Konstanten und nicht als
Text; wer eine umbenennt, bricht den Bau, statt sie still von der Liste zu
nehmen. Kein Präfix: `OPENCODE_*` als Muster hieße, dass ein künftiges
`OPENCODE_API_KEY` von selbst sichtbar wäre. Das Feld heißt deshalb
`EnvVar.withheld` und nicht `secret`: Der Daemon behauptet nicht, den Wert
beurteilt zu haben; er hat ihn nur nicht gebraucht.

Aufgedeckt wird nichts. Die Oberfläche hat den Wert gar nicht, und ein Control,
das es verspräche, wäre eine Lüge auf dem einen Bildschirm, der geglaubt werden
muss. Die Hälfte der Zusage, die bleibt, ist die wichtigere: Ein
zurückgehaltener Wert sieht nie aus wie ein leerer. Er steht als Punkte plus das
Wort dafür in der Fehlerfarbe, eine wirklich leere Variable sagt „leer" im
Klartext, und ein Satz über der Tabelle sagt, wonach gezeigt wird. Wer den Wert
prüfen will, prüft ihn dort, wo er herkommt.

**Die angezeigte Kommandozeile schwärzt dieselben Werte wie die Tabelle.** Die
Zeile enthält `--setenv <KEY> <VALUE>` für jede Variable der Sandbox; ein
Geheimnis, das die Umgebungstabelle zurückhält und die Zeile daneben
ausschreibt, wäre zurückgehalten nur dem Namen nach — und die Zeile ist genau
das Stück dieses Bildschirms, das ein Mensch in die Zwischenablage legt.
`redact_hidden_values` setzt deshalb `<withheld>` an die Stelle jedes Werts, den
auch die Tabelle zurückhält — dieselbe Regel und keine zweite daneben, sonst
zeigte die Tabelle Punkte und die Zeile den Wert. Das ist zulässig, weil die
Zeile Anzeige und
nie Ausführung ist: Gestartet wird die Liste, die der Launcher beim Start selbst
baut (`SandboxProfile::to_bwrap_args`). Die Einhängetabelle bleibt unberührt,
weil `--setenv` hinter `--clearenv` steht und damit hinter allem, was sie liest.
Gefunden hat das der Test `a_value_whose_name_ends_in_token_never_leaves_the_daemon`.

**Ein erlaubter Name sagt nichts über den Wert darunter; die Herkunft
entscheidet mit.** Die Erlaubnisliste allein löst nur die eine Hälfte: neue
Namen sind stumm. Die andere Hälfte ist, dass `HTTP_PROXY` auf der Liste steht
und in `sandbox.env` trotzdem `http://nutzer:passwort@host` lauten kann. Der
Dienst führt deshalb die Herkunft durch die Zusammenführung mit — mitgeliefertes
Profil, Adapter, Sitzung, und `User` für alles, was ein Mensch geschrieben hat
(`[env]` eines eigenen Profils, `sandbox.env`) — in genau der Reihenfolge, in
der `effective_env` zusammenführt, letzter Schreiber gewinnt. Gezeigt wird ein
Wert nur, wenn **beides** gilt: Name auf der Liste **und** Herkunft nicht
`User`. Eine Herkunft, die sich nicht zuordnen ließ, zählt als `User`; eine
unbekannte Quelle ist der Fall, in dem die Vorgabe zurückhalten muss. Folge, die
man kennen muss: Wer ein eigenes Sandbox-Profil schreibt, sieht dessen Werte
nicht mehr im Bildschirm — Namen und Herkunft stehen weiter da. Das ist gewollt;
sein Profil ist die Quelle, die er selbst lesen kann.

**Was über den Socket hereinkommt, wird geprüft, bevor es irgendwo landet.**
`Plan` und `Start` tragen Profilname und Projektverzeichnis. Beides bestimmt,
was die Sandbox einhängt; der Socket ist die Vertrauensgrenze, nicht die
Oberfläche.

- **Der Profilname ist ein Name, kein Pfad.** Ohne Prüfung machte
  `format!("{name}.toml")` aus `/tmp/evil` den Pfad `/tmp/evil.toml`, denn
  `Path::join` ersetzt die Basis, sobald das Angehängte absolut ist, und `..`
  liefe aus dem Suchpfad heraus. Geprüft wird mit
  `humanitl_config::profile::check_name`, derselben Regel wie für die Profile
  der Sitzung, und an der Stelle, die aus dem Namen einen Pfad macht.
- **Das Projektverzeichnis kommt aus dem Heimatverzeichnis.** Drei Stufen: es
  ist absolut, ohne `..`, vorhanden und nach dem Auflösen der Symlinks ein
  Verzeichnis; es besteht `MountPolicy::check_work_dir`; und es liegt unter
  `$HOME` oder ist genau das Verzeichnis aus `sandbox.work_dir`. Die dritte
  Stufe ist nötig, weil die Denylist `/etc`, `/usr` und `/var/lib` nicht kennt —
  ein Bildschirm, der „der Agent sieht nur dein Projekt" verspricht und `/etc`
  zeigt, hat die Zusage gebrochen. Wer ein Projekt außerhalb des
  Heimatverzeichnisses hat, schreibt es in `config.toml`; dort steht die
  Erklärung eines Menschen und nicht der Wunsch eines Clients.
- **Gemerkt wird nur ein Wunsch, der ganz durchkommt.** Ein halb übernommener
  hinterließe einen Zustand, den niemand gewählt hat, und die Momentaufnahme
  nach einem abgelehnten Wunsch zeigt den alten Stand, nie den abgelehnten.
- **Der Ordner wird nicht gemerkt** (HUM-293). Er hat eine Quelle,
  `sandbox.work_dir` in `config.toml`; die Oberfläche schreibt ihn mit
  `SetConfig`, und `SetConfig` prüft ihn mit denselben drei Stufen, bevor es
  schreibt. Ein `work_dir` in `Plan` gilt nur für diesen Plan, eines in
  `Start` (`--work`, das aktuelle Verzeichnis von `humanitl run`) nur für
  diesen Start. Jeder `SANDBOX_006` über den Ordner nennt seine Quelle
  (`SandboxRequest.*.work_dir_source`, `humanitl_sandbox::WorkDirSource`).

**Der Zustand kommt vom gehaltenen Handle, `agent_running` von der Lebendigkeit
des Kindes.** Eine Sitzung, deren Agent sich beendet hat, läuft weiter: Sie hat
eine Kennung, eine Startzeit und einen Stopp, der noch etwas tut. Beides zu
vermengen meldete `stopped` mit einer Startzeit daneben.

**Das Ziel eines Verweises ist kein Wirtspfad.** `Mount.src` heißt in der
Oberfläche „auf diesem Rechner"; bei `--symlink` stand dort das Sprungziel, also
ein Pfad **in** der Sandbox. `Mount.link_target` (Feld 5) trägt es jetzt, `src`
bleibt leer, und die Tabelle schreibt „Verweis auf {target}" in die Spalte, die
die Art nennt.

**Der gewählte Projektordner gilt für die Sitzung, nicht für `config.toml`.**
Die Spezifikation schreibt ihn über `configProvider.set(...)` fest. `SetConfig`
antwortet bis HUM-069 mit `UNIMPLEMENTED`, und ein zweiter Schreibweg neben dem
Einstellungs-Bildschirm wäre teurer als die Abweichung. Der Wunsch reist
stattdessen in `SandboxRequest.Plan` und `SandboxRequest.Start` mit; der Dienst
merkt ihn sich für die laufende Sitzung, und die Rangfolge ist: was läuft, vor
dem, was gewählt wurde, vor dem, was konfiguriert ist. Mit HUM-069 wandert die
Wahl in die Konfiguration, und diese Merkstelle entfällt.

**`Sandbox(Plan)` ist die neue Operation, mit der die Oberfläche fragt, bevor
sie handelt.** Sie liefert dieselbe Momentaufnahme wie `Status` — Einhängungen,
Umgebung, Kommandozeile —, aber für ein Projektverzeichnis, das noch nicht gilt.
Ohne sie müsste die Oberfläche den Satz „Der Agent sieht nur `/work` = …" selbst
zusammensetzen, also genau die Fachlogik führen, die ADR-018 im Daemon haben
will.

**Der Isolations-Reiter und das Terminal sind erklärte Platzhalter.** Beide
sagen, was dort stehen wird und was bis dahin an ihrer Stelle den Beleg trägt
(die Kommandozeile). Ein leerer Kasten liest sich als Fehler, und ein halbes
Terminal wäre schlimmer als keines (HUM-041, HUM-042).

**Der geteilte Aufteiler zwischen Terminal und Reitern entfällt vorerst.**
`HResizablePanes` teilt nur waagerecht; ein senkrechter Aufteiler gehört in
`app/packages/ui` und nicht in dieses Feature. Die Aufteilung steht deshalb fest
bei 60 zu 40 — derselben Aufteilung, die die Spezifikation als Startwert nennt,
damit die Panes nicht springen, sobald HUM-042 das Terminal füllt.

**Was `app/packages/ui` für diesen Bildschirm fehlt.** Ein Reiter-Streifen, eine
Tabelle, ein Zustandspunkt, ein senkrechter Aufteiler und markierbarer Text ohne
Material. Alle fünf stehen vorerst in `app/lib/features/sandbox`, gebaut aus den
Teilen des Pakets (`HButton`, `HAnimatedFill`, `HHairline`, die Token) und ohne
einen einzigen Import von `package:shadcn_flutter`.

### 4.25 Aus der Umsetzung des Leser-Registers (HUM-101, 2026-09-05)

**`limits.idle_timeout_secs` ist entfernt; die Leerlaufgrenze der Verbindung
zum Agenten heißt `limits.header_timeout_secs`.** Das ist die erste
Entscheidung von HUM-101, und sie fiel gegen den Einbau, aus vier Gründen:

1. Auf einer Keep-Alive-Verbindung beschreiben beide Schlüssel dieselbe Spanne.
   `header_read_timeout` in `hyper` deckt beides ab, das Eintreffen der
   Kopfzeilen und die Lücke bis zur nächsten Anfrage; die Uhr ist genau so
   lange gespannt, wie die Verbindung auf einen Anfragekopf wartet.
2. Auf **dieser** Spanne war der zweite Schlüssel unerreichbar: 90 Sekunden
   Leerlauf gegen 30 Sekunden Kopf-Frist, die kürzere Uhr läuft immer zuerst
   ab. Das gilt nur für Kopf und Keep-Alive-Lücke; auf den Spannen unten wäre
   er die einzige Uhr gewesen.
3. Auf zwei Spannen hätte er genau das getroffen, was er verschonen soll. Der
   Hold sitzt in der Service-Future innerhalb `serve_connection`; solange er
   läuft, fließen auf der Verbindung des Agenten null Bytes. Dasselbe gilt für
   den streamenden Antwort-Rumpf: Vom Client kommt nichts, während das
   Sprachmodell antwortet. Eine Uhr über der ganzen Verbindung kann diese
   Stille nicht von der eines hängenden Clients unterscheiden — sie hätte mit
   den Vorgaben jeden gehaltenen Fluss nach 90 Sekunden getötet, obwohl die
   Haltefrist 300 Sekunden beträgt, und dazu jede schweigende Durchreiche.
   Nachgemessen: Eine naive Leerlaufuhr vor `serve_connection` macht
   `a_held_request_survives_the_header_timeout` und
   `a_streaming_passthrough_survives_the_header_timeout` rot und
   `an_idle_connection_does_not_survive_the_header_timeout` grün
   (`daemon/crates/proxy/tests/timeouts.rs`).
4. Weil kein zweiter Schlüssel bleibt, braucht es auch keinen Wrapper vor
   `serve_connection` und keinen Zähler gehaltener Flüsse im
   `ConnectionContext`: Es gibt keine Uhr, die anzuhalten wäre. Was stattdessen
   nötig ist, sind Grenzen **je Spanne** mit eigenen Namen. Eine Uhr über der
   ganzen Verbindung ist der falsche Zuschnitt, nicht der falsche Wert.

**Drei Spannen bleiben damit unbewacht, und HUM-120 trägt sie.** Sie stehen
hier, damit die Entfernung nicht als Schließen einer Lücke gelesen wird, die
sie offenlässt:

- Der **Anfrage-Rumpf** (`handler.rs:597`, `body::buffer` ohne Frist). Hypers
  Kopf-Uhr ist gelöscht, sobald der Kopf geparst ist; ein Client, der
  `Content-Length` ankündigt, zehn Bytes schickt und schweigt, hält die
  Verbindung unbegrenzt. Es greift allein `limits.hold_body_cap_bytes`, eine
  Byte-Grenze.
- Der **gestreamte Antwort-Rumpf** (`body.rs`, `TeeBody`). Bis zu den
  Antwort-Kopfzeilen deckt der `handshake_timeout` des Upstreams alles ab,
  danach nichts.
- Der **TLS-Handschlag nach `CONNECT`** (`handler.rs:337`, `tls::accept` ohne
  Frist). Wer den Tunnel öffnet und nie ein `ClientHello` schickt, hält den
  Task für immer; die Kopf-Frist des inneren `serve_connection` beginnt erst
  danach.

`limits.body_timeout_secs` speist in HUM-120 die beiden Rumpf-Spannen,
`limits.header_timeout_secs` den Handschlag. Beide Rumpf-Grenzen begrenzen die
Stille **zwischen zwei Stücken** und nicht die Gesamtdauer; das ist eine
Umdeutung des heutigen Doku-Kommentars und gehört samt `docs/CONFIG.md` und
Abschnitt 4.4 in denselben Commit.

Ein `reason: idle_timeout` ist nie entstanden und entsteht auch nicht: Im
Leerlauf ist keine Anfrage in Flug, es gibt also keine Antwort, in die ein
Banner passen würde; der Leerlauf schließt still und meldet sich im Protokoll.

**Ein entfernter Schlüssel warnt, er scheitert nicht.** Das gilt für jeden
Schlüssel, den wir selbst streichen, also auch für
`experimental.upstream_port_map` in HUM-088. Die Regel:

- Der Pfad kommt in `alias::RETIRED` (`daemon/crates/config/src/alias.rs`), mit
  dem Issue und einem Satz Grund. Kein Alias — es gibt kein Ziel, auf das er
  zeigen könnte.
- Das Laden übergeht ihn und legt `CONFIG_005` mit `Severity::Warning` dazu:
  Schlüssel, Ebene, Issue, Grund, und die Aufforderung, die Zeile zu löschen.
  Der Wert erreicht die Konfiguration nicht, der Daemon startet.
- Ein unbekannter Schlüssel, der **nicht** in `RETIRED` steht, bleibt der harte
  `CONFIG_002` von vorher. Die Milde gilt genau den Pfaden der Liste.
- **Der Pfad allein reicht nicht; die Form gehört dazu (Nachtrag HUM-088,
  2026-09-06).** Ein Eintrag in `RETIRED` nennt deshalb auch, ob dort ein
  Skalar oder eine freie Tabelle stand (`alias::RetiredShape`), und das
  entscheidet über alles, was in einer alten Datei **unter** dem Pfad steht:
  Was unter einem entfallenen Skalar steht, hat es nie gegeben und scheitert;
  was unter einer entfallenen Tabelle stand, gehörte ihr und wird mit ihr
  verworfen. `[limits.idle_timeout_secs.deeper]` ist damit weiterhin ein harter
  `CONFIG_002` — die Zahl hatte nie eine Ebene unter sich —, während
  `experimental.upstream_port_map.extra` ein Eintrag der freien Tabelle war und
  mit ihr in einer einzigen Warnung verschwindet. Ohne die Formangabe nähme das
  Laden jede Untertabelle eines entfallenen Pfades mit, und ein Tippfehler
  hinter einem entfallenen Namen wäre stillschweigend erlaubt.

Der Grund für die Ausnahme: Ein `CONFIG_002` sagt „du hast dich vertippt". Wer
`limits.idle_timeout_secs` in seiner Datei stehen hat, hat sich nicht vertippt
— die Datei war gestern gültig, und die Entscheidung, den Schlüssel zu
entfernen, haben wir getroffen. Ein Update, das den Daemon nicht mehr starten
lässt, verlangt vom Nutzer die Reparatur einer Änderung, die er nicht
veranlasst hat. Stilles Übergehen wäre die andere Hälfte desselben Fehlers und
genau das, was dieses Issue behebt: ein Schlüssel, der dasteht und nichts tut.
`docs/CONFIG.md` führt die entfallenen Schlüssel in einer eigenen Tabelle, damit
der Text der Warnung nicht der einzige Ort ist, an dem sie noch vorkommen.

Eine `FixAction` trägt der Befund nicht: Es gibt keinen Nachfolger, auf den ein
Knopf zeigen könnte, und `ChangeSetting` auf einen anderen Schlüssel wäre eine
Empfehlung, die niemand geprüft hat. Was zu tun ist, steht im Satz.

**Das Register der Leser steht in `daemon/crates/config/tests/config_readers.rs`.**
Eine Zeile je Blattpfad des Schemas, genau eine Einstufung: `effective` oder
`pending(HUM-xxx)`. Sein Test liest `schema::leaf_paths()` und wird rot, sobald
das Schema einen Pfad kennt, den das Register nicht kennt, sobald das Register
einen Pfad nennt, den es nicht mehr gibt, und sobald eine Einstufung von der
Angabe am Feld abweicht. Die Angabe am Feld ist `x-pending-issue` in
`src/model.rs`, gebaut wie `x-tier` und `x-project-scope`; aus ihr schreibt der
Generator die Spalte „Wirkung" in `docs/CONFIG.md`. Ein Eintrag `pending` muss
ein Issue nennen, das `BACKLOG.md` als Zeile führt — ein Verweis ins Leere ist
schlechter als keiner.

**Wo das Register aufhört, sagt sein Kopf.** Eine Zeile deckt einen Blattpfad,
und Blätter findet der Durchlauf über `properties`. Die Schlüssel *in* einer
freien Tabelle (`sandbox.env`, `resolver.overrides`) und die Elemente einer
Liste sind deshalb nicht einzeln erfasst; der Behälter trägt die Zeile, und
seine Einstufung gilt für alles darin. Das reicht, solange darin Skalare stehen, und genau das prüft
`the_schema_hides_no_leaf_from_the_walk`: eine Tabelle oder Liste von
Strukturen macht ihn rot, ebenso `allOf`, `anyOf` und `$ref`.
`#[serde(flatten)]` ist dabei kein Loch — nachgemessen: `inline_subschemas`
schmilzt die Felder in die `properties` des Elternknotens, sie erscheinen als
gewöhnliche Blätter, und der Vollständigkeitstest nennt sie beim Namen. Der
Riegel gegen `allOf` bleibt für den Fall, dass jemand `inline_subschemas`
abschaltet. Aliase stehen neben dem Schema; `every_alias_leads_to_a_registered_key`
hält fest, dass jeder auf ein registriertes Blatt zeigt und selbst keines ist.

Ein Gate über Feldnamen aus der Shell wäre untauglich gewesen und ist deshalb
nicht gebaut: `env` trifft im Repository 244-mal, `profile` 464-mal,
`timeout_secs` ist Teilzeichenkette von vier Schlüsseln, `enabled` ist zweimal
vergeben, ein Doku-Kommentar zählt als Treffer, und `humanitl config get` liest
über serde ohnehin jeden Schlüssel. `effective` ist deshalb die Behauptung
eines Menschen und keine Messung. Das ist Absicht: Das Register soll den
**vergessenen** Schlüssel finden; wer beim Anlegen „wirkt" schreibt, ohne zu
verdrahten, hat nicht übersehen, sondern gelogen.

Die Zählung hat drei Fälle mehr gefunden, als HUM-101 nannte:
`resolver.nameserver` (der Daemon warnte beim Start und fragte trotzdem
`/etc/resolv.conf`; HUM-115 hat den Hickory-Adapter dahinter gebaut, seitdem
ist der Schlüssel `effective`), `ui.theme`
(dieselbe fehlende Naht wie bei `ui.notifications`: dem Client fehlt
`GetConfig`, deshalb beide HUM-069) und `resolver.test_ca`, das HUM-087 bereits
als eigenes Issue führte und inzwischen verdrahtet hat. Genau dafür ist das Register da. Neu angelegt wurden
nur zwei Issues: HUM-120 für die Rumpfgrenze und HUM-121 für `ui.sound` und
`experimental.ws_hold`.

**Der IPC-Stapel bleibt von den Zeitgrenzen ausgenommen.** `limits.*` speist
über `ipc/src/server.rs` denselben Verbindungsstapel; eine symmetrische
Verdrahtung einer Leerlaufgrenze dorthin schnitte den Ereignisstrom der
Oberfläche ab, der minutenlang stumm sein darf.

**Warum die Grenzen nicht in diesem Commit stehen.** Alle drei Spannen werden
an Stellen bewacht, die in `daemon/crates/proxy/src/handler.rs` liegen — an
dieser Datei wurde parallel gearbeitet. `limits.body_timeout_secs` trägt
deshalb bis auf Weiteres `pending(HUM-120)` statt einer Zusage, und
`docs/SECURITY.md` nennt ihn ausdrücklich als heute wirkungslos, statt ihn in
einer Zeile mit den drei wirksamen Grenzen zu führen.
**Nachtrag (HUM-120, 2026-09-05): die drei Spannen sind gebaut.** Beide Rumpf-Spannen laufen
über `limits.body_timeout_secs`, der Handschlag über `limits.header_timeout_secs`, und beide
Rumpf-Grenzen messen die Stille zwischen zwei Stücken (Abschnitt 4.4 nennt die Umdeutung). Der
Absatz oben, der die Grenzen für ein anderes Issue zurückstellt, ist damit erledigt; das Register
führt `limits.body_timeout_secs` als `effective`. Dazu kam `limits.max_client_connections`: Eine
Uhr je Spanne begrenzt die Dauer, nicht die Menge, und ohne Obergrenze bindet derselbe Angriff
dieselben Ressourcen, nur kürzer und dafür öfter. Was HUM-120 sonst entschieden hat — kein neuer
`BlockReason`, zusammengefasste Befunde, und warum `start_paused` für diese Tests untauglich ist —
steht im Stand-Abschnitt unter `## HUM-120` in `backlog/sprint-3.md`.

**Nachtrag HUM-121, 2026-09-06: `ui.sound` und `experimental.ws_hold` sind
entfernt.** Beide Schlüssel standen im Schema, wurden beim Laden geprüft und
hatten außerhalb von `#[cfg(test)]` keinen Leser; HUM-101 hat sie im Register
auf `pending(HUM-121)` gesetzt, dieses Issue entscheidet sie. Beide fallen
weg, nach dem Muster von HUM-088: Ein Schalter, der nie einen Weg geschaltet
hat, bekommt nicht nachträglich einen.

- **`ui.sound`.** Es gab keinen Ton, den er hätte abschalten können. Ihn
  einzubauen hieße, einen Tonausgabepfad in die Oberfläche zu ziehen — eine
  Fähigkeit mit eigener Plattformnaht, kein Verdrahten eines vorhandenen
  Weges. Wer sie will, legt sie als eigenes Issue an und bringt den Schlüssel
  im selben Commit wie den Leser zurück; der Ort dafür ist der Melder aus
  HUM-069, an dem auch `ui.notifications` hängt.
- **`experimental.ws_hold`.** Ein WebSocket-Upgrade entscheidet heute allein
  die Regel; der Proxy hat den Schalter nie gelesen. `BACKLOG.md` ordnet dieses
  Issue hinter HUM-110 ein, das den Upgrade-Pfad überhaupt erst baut — HUM-110
  steht offen in `backlog/sprint-1.md` und gehört nicht in diesen Sprint. Bis
  dahin zu warten hieße, einen Schlüssel im Schema zu lassen, der eine Wirkung
  auf einem Weg zusagt, den es nicht gibt; das ist genau der Zustand, den das
  Register melden soll. Er ist deshalb jetzt entfallen. Baut HUM-110 den Weg
  und will ihn anhalten können, kommt der Schalter mit seinem Leser im selben
  Commit zurück — ein Eintrag in `alias::RETIRED` ist eine Feststellung, keine
  Sperre. `docs/adr/0007-rule-model.md` nennt die Streichung an der Stelle, an
  der es den Schalter bisher als offene Tür geführt hat.

Beide waren ein Wahrheitswert, also `RetiredShape::Scalar`: Was in einer alten
Datei **unter** ihnen steht, hat es nie gegeben und scheitert weiter hart. Wer
sie noch gesetzt hat, bekommt je einen `CONFIG_005` mit `Severity::Warning`,
und der Daemon startet — die Milde dieses Abschnitts gilt auch hier. Die
Spezifikation des Issues verlangte an dieser Stelle einen harten `CONFIG_002`
mit dem Schlüsselnamen; das ist der Stand vor HUM-088 und widerspricht der
Regel oben. Sie gewinnt: Ein Schlüssel, den **wir** streichen, warnt.

Für `ui.sound` ist die Streichung ein Bruch ohne Ankündigung — `ui.*` trägt
kein `experimental` im Namen. Eine Datei mit Freigabe-Notizen gibt es noch
nicht; bis sie entsteht, ist dieser Absatz der Ort, an dem der Bruch steht,
und die Warnung beim Laden nennt Issue und Grund im Klartext.

### 4.26 Aus der Umsetzung von `humanitl run` (HUM-067, 2026-09-05)

Abweichungen von `backlog/sprint-3.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt. Der Zuschnitt dieses
Issues — was gebaut wurde und was nicht — steht als Stand-Abschnitt unter der
Spezifikation.

**Die Sitzungskonfiguration ist der Rumpf, und sie steht an zwei Stellen.**
`humanitl_ipc::session::SessionResolver` löst je Start neu auf;
`humanitl_proxy::session::SessionSettings` hält, was der laufende Proxy davon
liest. `SandboxService::new` nimmt deshalb den Resolver statt einer
eingefrorenen `Config`, und `Inner::config` steht hinter einem `RwLock`: Was
der Sandbox-Bildschirm zeigt, ist die Sitzung, die läuft, und nicht die
Auflösung des Daemon-Starts.

Die Trennung ist eine Aussage. Die Regeln haben mit dem `RulesStore` schon
einen Ort, der sich ändern lässt und Zuhörer benachrichtigt; sie bekommen
deshalb keine zweite Stelle daneben, sondern `RulesStore::set_bundled`. Alles
andere aus der Konfiguration ändert sich innerhalb eines Daemons nicht: Wer
Grenzen, Detektoren oder Resolver anders will, startet ihn neu.

**Ein Client darf zwei Konfigurationspfade setzen, und die Liste ist eine
Erlaubnisliste.** `humanitl_ipc::session::SESSION_OVERRIDE_KEYS` nennt
`llm.endpoint` und `hold.timeout_secs`; jeder andere Pfad ist `CONFIG_003`.
Die Richtung ist dieselbe wie bei `VISIBLE_ENV` (4.17) und aus demselben Grund:
Über einem offenen Namensraum kann keine Sperrliste vollständig sein, und die
Lücken wären die gefährlichen. `sandbox.profile` bestimmt die Einhängefläche,
`agent.command` den Prozess darin, `sandbox.env` seine Umgebung,
`resolver.overrides` und `experimental.*`, wohin der Verkehr wirklich geht,
`findings.enabled`, ob vor einer Entscheidung überhaupt noch gesucht wird, und
`recorder.retention_days`, wie lange die Aufzeichnung sie belegt. Keiner davon
gehört einem Prozess am Socket.

Die beiden erlaubten stehen aus verschiedenen Gründen darauf.
`hold.timeout_secs` vergrößert nichts: Eine kürzere Frist blockt früher, eine
längere lässt nur den Menschen länger warten, und null ist nicht einstellbar.
`llm.endpoint` **vergrößert sehr wohl etwas** — `AgentAdapter::llm_passthrough`
baut daraus eine Regel in Rang 1 mit `allow_private`, die nicht gehalten wird
und die Block-Regeln des Nutzers überholt. Er steht trotzdem darauf, weil 3.8
ihn als Flag von `humanitl run` führt und weil seine Wirkung an drei Stellen
sichtbar ist: als eigene Regel in der Liste, unter `http://humanitl.internal/`
und in der Aufzeichnung. Dazu meldet der Start `LLM_006`, wenn der Endpunkt
nach seinem Namen nicht im eigenen Netz liegt
(`humanitl_proxy::not_private_by_name`, ohne Auflösung — ein Name verlässt den
Rechner erst nach einer Freigabe, ADR-006).

Seit HUM-431 steht `sandbox.backend` als dritter Schlüssel darauf. Er
vergrößert nichts: Jede Wahl geht durch `humanitl_sandbox::choose_backend`, die
eine Stufe unter `sandbox.min_isolation` (`SANDBOX_035`), eine, die das
Sandbox-Profil nicht verlangt (`SANDBOX_036`), und eine, die nicht in
`ADMITTED_BACKENDS` steht (`SANDBOX_048`), ablehnt, und jedes zugelassene
Backend hält die drei Garantien, sonst stünde es nicht auf der Liste. Die
Untergrenze selbst steht seit HUM-489 auf der Liste (unten): Über alle Ebenen
gilt dort der strengste Wert, und ein Wunsch über den Start kann sie nur heben.

Von HUM-432 bis GitHub #297 stand auch die Laufzeit der entfallenen
Isolationsstufe mit Containern darauf; seit 4.71 ist sie dort `CONFIG_003`.
Was die Stufe schützt, sind Untergrenze und Zulassung, nicht die Richtung des
Wunsches: Ohne Untergrenze kann ein Wunsch über den Start das Backend, das der
Mensch in `config.toml` gewählt hat, auch gegen eines mit schwächerer Stufe
tauschen. Wer die Kernel-Stufe verlangt, setzt
`sandbox.min_isolation = "kernel"`; dann ist jedes andere Backend
`SANDBOX_035`. Weil der Daemon mit seiner eigenen Umgebung läuft, schickt
`humanitl run` die Wahl aus der Umgebung des Aufrufs
(`HUMANITL_SANDBOX__BACKEND`) als `cli_overrides` mit; ein Flag gewinnt über
sie. Am Socket ist sie damit ein Wert der Kommandozeile und wird geprüft wie
ein Flag.

Seit HUM-489 steht `sandbox.min_isolation` als vierter Schlüssel darauf
(`humanitl run --sandbox-min-isolation kernel`, ebenso `humanitl go`). Er
vergrößert nichts: Beim Mischen gilt für ihn der strengste Wert aller Ebenen
(Konfiguration, Profile, Projektwahl, Firmenvorgabe, Kommandozeile), nicht der
oberste; ein Wunsch über den Start hebt die Untergrenze also nur, ein
schwächerer bleibt draußen, und die Herkunft nennt weiter die Ebene des
strengsten. Vorher ließ `humanitl run` das Flag still fallen, und der Daemon
startete unter einer Stufe, die der Mensch ausgeschlossen hatte. Geschickt
wird der aufgelöste Wert des Clients, sobald ihn eine Quelle gesetzt hat, die
nur der Client sieht (Flag, `HUMANITL_SANDBOX__MIN_ISOLATION`, eine Datei aus
`--config`); ein schwächeres Flag verdrängt so nie eine strengere Variable. Ein Daemon vor Vertrag 1.49 lehnte den
Schlüssel mit einem irreführenden `CONFIG_003` ab; `humanitl run` sagt dann
`CLI_004` und schickt ihn nicht.

Seit GitHub #113 steht `llm.cloud` als siebter Schlüssel darauf
(`humanitl run --llm-cloud block`). Er vergrößert nichts: Wie bei der
Untergrenze gilt beim Mischen der strengste Wert aller Ebenen (`allow` <
`block`), ein Start kann die Sperre der Cloud-Inferenz einschalten, nie ein
`block` aus Konfiguration, Projekt-Profil, Projektwahl, Profil oder
Firmenvorgabe aufheben. Geschickt wird wie bei der Untergrenze nur ein
`block`, das eine Quelle gesetzt hat, die nur der Client sieht (Flag,
`HUMANITL_LLM__CLOUD`, eine Datei aus `--config`). Ein Daemon, der den
Schlüssel nicht kennt, lehnt den Start mit `CONFIG_003` ab, startet also
nicht ohne die Sperre.

**Eine Profilregel kann sich den Rang der Durchreiche nicht selbst ausstellen.**
`set_bundled` stempelt auf jede Regel der mitgelieferten Gruppe `bundled`, und
Rang 1 gilt für `bundled && passthrough_llm`. `humanitl_rules::parse_rules`
verwirft `bundled` aus einer Datei, `passthrough_llm` aber nicht — seit
Profilregeln in dieser Gruppe stehen, genügte deshalb ein globales Profil mit
`[rules].inline` und `passthrough_llm = true`, um für einen beliebigen Host
einen ungehaltenen Weg zu öffnen, der die Block-Regeln des Nutzers überholt.
`humanitl_ipc::session::BundledRules` trennt die Durchreiche deshalb im Typ:
Ihr Konstruktor nimmt jeder anderen Regel den Vermerk und meldet den Entzug.
Nur was aus `llm_passthrough_rule` kommt, trägt ihn (4.5, HUM-104).

Profil, Projektverzeichnis, Arbeitsmodus, Frage-Modus und Befehl reisen
**nicht** in dieser Liste, sondern in eigenen Feldern von `Start` mit je
eigener Prüfung. Zwei Wege zu einem Feld wären zwei Regeln, welcher gewinnt —
dieselbe Begründung, mit der `cli.rs` `--ro` neben `--work-mode` ablehnt.

**Das Projektverzeichnis reist geprüft weiter, nie geschrieben.** `Start`
trägt es als Text, `SandboxService::remember` prüft es nach den drei Stufen aus
4.17 und legt den aufgelösten Pfad ab; die Sitzungsauflösung nimmt genau
diesen, auch für die Suche nach dem Projekt-Profil. Ein Pfad, der die Prüfung
nicht besteht, erreicht die Auflösung nie.

**`--ask none` bleibt `504`.** Die Spezifikation ließ offen, ob eine Anfrage
ohne Regel bei `ask_mode = none` weiter in die Zeitüberschreitung läuft (`504`,
`reason: timeout`, `DECISION_KIND_TIMED_OUT`) oder einen eigenen Blockgrund
bekommt (`403`, `BlockReason::AskModeNone`). Es bleibt bei `504`: Der Wert ist
wahr — niemand hat entschieden, und genau das heißt `504` —, das Briefing des
Agenten sagt es seit HUM-071 wörtlich und hält es mit einem Test fest, und
`403` hieße „ein Mensch hat entschieden", was in diesem Modus niemand getan
hat. Der Kommentar in `profiles/llm-only.toml` behauptete das Gegenteil und ist
korrigiert. `BlockReason::AskModeNone` gibt es damit nicht.

**Die mitgelieferte Regelgruppe entsteht an einer Stelle.**
`humanitl_ipc::session::bundled_rules` setzt sie zusammen: Durchreiche, dann
die Regeln der beteiligten Profile (`[rules].inline` und `[rules].files`, Rang
4), dann `rules/default.yaml`. Dieselbe Funktion ruft `humanitld` beim Start
und der Sandbox-Dienst bei jeder Sitzung; `BUNDLED_RULES` ist aus
`humanitld/src/main.rs` dorthin gewandert. Zwei Stellen, die dieselbe Gruppe
bauen, liefen auseinander, und die Reihenfolge darin ist genau das, woran
HUM-104 gearbeitet hat.

**`SandboxService` bekommt seine Anschlüsse als Wert, nicht über `with_`.**
`SandboxPorts` trägt Regelspeicher und Sitzungszustand, beide wahlfrei. Ein
`with_rules(mut self)` hätte `Arc::get_mut` und damit ein `expect` gebraucht,
das die Codebasis außerhalb von Tests und `main` nicht kennt.

**Der Strom von `Sandbox(Start)` endet erst mit dem Agenten.** Er trägt jetzt
auch dessen Ausgabe (`SandboxEvent.output`) und seinen Exit-Code
(`SandboxEvent.exit`). Wer nur den Zustand wissen will, liest bis zum ersten
`running`, `failed` oder `stopped` und hört auf; die Tests tun genau das.

**Die Ausgabe des Agenten wird gefiltert, bevor sie den Daemon verlässt, und
der Filter ist eine Erlaubnisliste.** `humanitl_core::TerminalFilter` lässt von
allen Steuerfolgen genau eine hinaus: `ESC [ … m`, Farbe und Attribute. Alles
andere wird verworfen — jede OSC-Folge, jede Zeichenkettenfolge (DCS, SOS, PM,
APC), jede andere CSI-Folge und jede Ein-Zeichen-Escape-Folge, jeweils auch in
ihrer einbytigen C1-Form (`0x9b` ist CSI, `0x9d` ist OSC).

Die Richtung ist dieselbe wie bei `VISIBLE_ENV` (4.17) und
`SESSION_OVERRIDE_KEYS` und aus demselben Grund. Die erste Fassung sperrte
OSC 52 und OSC 8; der Review von HUM-067 fand vier wirksame Wege daran vorbei
(`OSC 052`, `OSC 0`, `\x9d52;…`, `ESC P tmux;…`). Über einem offenen
Namensraum kann keine Sperrliste vollständig sein.

Cursorbewegung, Löschen, Scrollen und das Zurücksetzen des Terminals gehen
damit ebenfalls nicht hinaus. Das ist gewollt: `\x1b[1A\x1b[2K` überschreibt
eine Zeile, die schon steht, und die drei Zeilen der Isolationsprüfung von
`humanitl run` stehen genau dort. Ohne PTY braucht kein Agent mehr als Farbe;
mit PTY entscheidet HUM-042 neu.

Erkannt wird jede Folge in drei Schreibweisen: mit `ESC`, als einzelnes
C1-Byte und als dessen wohlgeformte UTF-8-Kodierung (`C2 9B` ist `U+009B`,
also CSI). Die dritte fehlte in der zweiten Fassung und war voll wirksam:
VTE-basierte Terminals dekodieren UTF-8 vor dem Parser. Entschieden wird
deshalb am Codepunkt und nicht am Byte — `0xC2` ist das einzige Anfangsbyte,
aus dem ein C1-Steuerzeichen werden kann, und wird zurückgehalten, bis das
Folgebyte es entscheidet.

Der Filter hat Zustand, weil eine Folge über die Grenze zweier Lesevorgänge
laufen darf; ein zustandsloser Filter je Stück sähe die Hälfte und ließe sie
durch. Die Restlücke — ein Terminal, das nicht in UTF-8 arbeitet — steht in
`docs/SECURITY.md` 3.3. Er sitzt im Daemon und nicht im Client: Es gibt mehr
als einen Client, und die Zusage darf nicht an dem hängen, der gerade liest.
HUM-042 erweitert diesen Filter für den PTY-Pfad, statt einen zweiten daneben
zu bauen.

**Ein Start beansprucht die Sitzung, bevor er etwas merkt.** `SandboxService`
setzt `self.running` erst, wenn `bwrap` steht; dazwischen liegen die Auflösung
der Sitzung und der Start selbst. Zwei gleichzeitige `Start` kämen an
`is_running()` beide vorbei, beide starteten, und der zweite verdrängte den
ersten aus `running` — der erste Prozess liefe dann weiter, ohne dass ihn noch
jemand beenden könnte. `Pending::claimed` wird deshalb unter demselben Schloss
geprüft und gesetzt, und ein `StartClaim` gibt ihn beim Fallenlassen frei,
damit kein Fehlerpfad ihn vergisst. Aus demselben Grund gibt `remember` das
geprüfte Projektverzeichnis zurück, statt dass der Aufrufer es später ein
zweites Mal aus `pending` liest: Dazwischen könnte ein anderer Aufruf ein
anderes hineingelegt haben.

**Der Zuhörer der Ausgabe hängt am Start, nicht an dem, was gehalten
wird.** Er steht in den `LaunchOptions` genau dieses Starts
(`LaunchOptions::output_sink`, seit HUM-428; davor
`BwrapBackend::with_output_sink`); `Running.backend` und `Prepared.options`
tragen ihn nicht. Ein gehaltener Sender schlösse seinen Kanal
nie, und wer auf dessen Ende wartet — der Weiterleiter der Ausgabe — wartete
für immer. Losgelassen wird er in `supervise`, nachdem die Leser eingesammelt
sind: Die Ausgabe ist zu Ende, wenn die Pipes zu sind, und nicht, wenn jemand
ein Handle fallen lässt.

**`CLI_005` ist der zweite Start.** Der Daemon führt genau eine Sitzung; ein
zweiter `Sandbox(Start)`, während eine läuft, bekommt den Befund vor der
Momentaufnahme. Das weicht von HUM-040 ab, wo ein Start auf eine laufende
Sandbox stillschweigend die Momentaufnahme lieferte — die Oberfläche schaltet
ihre Schaltfläche ohnehin ab, `humanitl run` dagegen bekäme einen laufenden
Zustand ohne Ausgabe und ohne Exit-Code und wüsste nicht, warum. Der Text nennt
keinen Anhänge-Befehl, weil es keinen gibt.

**Die Vertrags-Minor steht auf 4.** Neu sind `Start.session_profile`,
`Start.ask_mode`, `Start.cli_overrides`, `SandboxEvent.output` und
`SandboxEvent.exit`. Die Spiegelung in `app/lib/core/ipc/proto_version.dart`
bleibt bei 3 und darf nachziehen: Eine abweichende Minor ist verabredetermaßen
kein Grund, die Verbindung abzulehnen, und die Oberfläche liest die neuen
Felder nicht.

### 4.27 Aus der Umsetzung der Meta-Flüsse in der Historie (HUM-103, 2026-09-05)

Abweichungen von `backlog/sprint-3.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt. Der Zuschnitt des Issues —
was gebaut wurde und was nicht — steht als Stand-Abschnitt unter der
Spezifikation.

**Es gibt kein `decision=meta`, und es soll keines geben.** `BACKLOG.md` und das
vierte Akzeptanzkriterium von HUM-073 nennen eine neue Variante in `Decision`
und in `DecisionKind`. Gebaut ist die Spalte `flows.meta` **neben** der
Entscheidung, und `decision` bleibt an einem Meta-Fluss leer. `decision` sagt
aus, wie ein Mensch oder eine Regel über eine Anfrage entschieden hat; über eine
Anfrage an `humanitl.internal` entscheidet niemand. Der Gewinn ist nicht nur
Ehrlichkeit: Jede Auswertung über Entscheidungen — `decision:allow`,
`decision:block`, die Zahlen des Demolaufs — lässt einen Meta-Fluss dadurch von
selbst aus und musste ihn nicht ausnehmen. **Für jedes künftige Feld dieser Art
gilt dieselbe Frage: Ist es eine Art von Entscheidung oder etwas daneben? Wenn
es niemand entschieden hat, ist es etwas daneben.**

**Der einzige Weg nach `Recorded` ohne Entscheidung hängt am Fluss, nicht an
Disziplin und nicht an einem Wert.** `TransitionInput::Answer(MetaAnswer)` führt
aus `Received` unmittelbar in den Endzustand (ADR-0004, Nachtrag). Geprüft wird
er in `Flow::apply`, an `Flow::is_meta`, im Augenblick des Abschließens; die
einzige Tür dorthin ist `Flow::answer`, die den Grund nennt (`PROXY_009` für den
falschen Host) und den Nachweis nicht herausgibt. `MetaAnswer` ist
`#[non_exhaustive]`, außerhalb der Crate nicht baubar, und trägt keine Angaben.

**Die Lehre, teuer bezahlt:** Der erste Entwurf hängte den Weg an einen
Nachweis, den `MetaAnswer::for_request(&HttpRequest)` ausstellte. Das war zu
wenig. Ein solcher Nachweis belegt, dass *eine* Anfrage an den reservierten
Namen ging, nicht dass **diese** es tat — ein Aufrufer konnte sich einen für
`humanitl.internal` holen und ihn über `Flow::apply` auf einen gewöhnlichen
Fluss anwenden, der noch in `Received` stand; jede Anfrage steht dort nach der
Ankunft, und der Fluss landete in `Recorded`, ohne dass ein Mensch ihn je
gesehen hätte. Codex hat das am 2026-09-05 gefunden. **Wer künftig einen
Übergang hinzufügt, der eine Zusage dieses Produkts umgeht, bindet ihn an den
Gegenstand, um den es geht — nicht an seine Gattung —, prüft ihn dort, wo dieser
Gegenstand bekannt ist, und schreibt den Test dazu, dass ein echtes Zeugnis am
falschen Gegenstand abgelehnt wird.**

**Der reservierte Name wohnt im Kern.** `humanitl_core::META_HOST` und
`HostName::is_meta`; `humanitl_proxy::meta` reicht beide weiter. Zwei Kopien
derselben Zeichenkette liefen auseinander, und an der einen hinge ein Endpunkt,
an der anderen ein Weg am Menschen vorbei.

**Ein Meta-Fluss geht nicht durch `HoldQueue::publish`.** Der Handler ruft
`Recorder::apply` direkt. Der Fluss ist fertig, bevor ein Zuhörer etwas mit ihm
anfangen könnte; er gehört nicht in die `FlowRegistry`, die die Flows dieser
Sitzung führt, über die noch entschieden werden kann, und deren Datensätze
`/why/<id>` beantwortet. Folge, ausgesprochen: Die Historie zeigt einen
Meta-Fluss erst beim nächsten Laden, nicht als Ankunft in der Pille, und
`/why/<meta-id>` antwortet `404` — über einen Meta-Fluss gibt es nichts zu
erklären.

**Der Filterterm `meta:` steht an zwei der drei Auslegungen.** In
`daemon/crates/recorder/src/filter.rs` und im Dart-Fake, als Wahrheitswert wie
`edited:` und `passthrough:`. `humanitl_ipc::convert::matches_filter` bleibt bei
seiner bewusst kleineren Lesart (`host:`, `state:`, `session:`), die auch
`decision:` nicht kennt; HUM-099 führt die drei zusammen. Bis dahin hält ein
Dart-Test die Naht sichtbar: Er liest `KEYS` aus `filter.rs` und vergleicht die
Liste mit `fakeFilterKeys`.

**Ein Meta-Fluss wird nie als gehalten gezeichnet.** `historyVisualState` fängt
ihn vor allem anderen ab; die gemeinsame Ableitung `FlowVisualState` bildet
`decision == null` auf `held` ab, und das behauptete, ein Mensch sei gerade
dabei zu entscheiden. Er trägt bis auf Weiteres das Violett der Durchreiche
(`HFlowState.passthroughLlm`), die Farbe, die dieses Produkt schon für den
eigenen Kanal des Agenten benutzt (4.24, die `AgentAsk`-Karte). Ein eigener
`HFlowState.meta` in `app/packages/ui` bleibt offen.

**Was aufgezeichnet wird und was nicht.** Kopfzeilen der Anfrage, Pfad, Methode
und der Statuscode, den der Proxy selbst geschrieben hat; bei `/ask` zusätzlich
der **gesäuberte** Text der Bitte, nie der rohe Rumpf des Agenten. Der Rumpf
einer Meta-Antwort wird an keiner Stelle aufgezeichnet.
### 4.28 Aus der Umsetzung des Terminals (HUM-042, 2026-09-05)

Abweichungen von `backlog/sprint-3.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt.

**Jede Sitzung läuft an einem Pseudoterminal.** `SandboxService::launch`
startet mit `StdioMode::Pty { cols, rows }`, `80x24` bis ein Client seine
eigene Geometrie nennt. Ein zweiter Modus daneben hätte einen Schalter
gebraucht, den der Vertrag nicht hat: `Start` trägt kein Feld dafür, und jede
Ableitung aus einem anderen Feld wäre eine zweite Bedeutung für dieses Feld.
Drei Dinge ändern sich damit für **jeden** Leser dieser Ausgabe, auch für
`humanitl run`: Ein Terminal hat einen Strom, also kommt alles als
`OutputStream::Stdout`; die Zeilendisziplin macht aus `\n` ein `\r\n`; und die
Eingabe endet nicht mehr von selbst, ein Agent, der von stdin liest, wartet
statt sofort zu enden. Das Letzte ist der Zweck der Übung — ohne Terminal
beendet sich ein Vollbild-TUI sofort.

**Ein Strom, zwei Zusagen.** Die rohen Stücke werden **einmal** gelesen
(`Inner::stream_output`) und bedienen zwei Wege mit zwei Politiken:
`TerminalPolicy::ColourOnly` für `SandboxEvent.output`, das ein Mensch
unverändert in sein eigenes Terminal schreibt, und `TerminalPolicy::FullScreen`
für die `Terminal`-RPC. Der Leser hört nicht auf, wenn der Ereignisstrom
seinen Client verliert: Das Terminal hängt daran, und es gehört nicht dem, der
als erster gestartet hat.

**Der Filter bleibt einer, mit zwei Politiken.** 4.26 verlangt, dass HUM-042
den vorhandenen Filter erweitert statt einen zweiten daneben zu bauen; das gilt
und ist umgesetzt. Der neue Zustandsautomat liegt weiter in
`humanitl_core::terminal` und nicht in `humanitl-sandbox`, wohin die
Spezifikation ihn legen wollte: Er ist eine reine Funktion über Bytes und
gehört damit in den Kern (ARCHITECTURE 1), und der einzige Aufrufer sitzt
ohnehin in `humanitl-ipc`. `daemon/crates/sandbox/src/osc_filter.rs` gibt es
nicht.

**Die erlaubten OSC-Nummern sind eine Erlaubnisliste, keine Sperrliste.** Die
Spezifikation nannte `OscPolicy { deny: [0, 1, 2, 7, 8, 9, 52, 777, 1337] }`.
Diese Liste hat Löcher, und sie sind nachgemessen: OSC 99 ist die
Benachrichtigung in kitty, OSC 12 die Cursorfarbe, OSC 50 die Schriftart, und
jede Nummer, die ein Terminal morgen belegt, wäre offen. Es gilt
`terminal::OSC_ALLOWED` = `[4, 10, 11, 104, 110, 111, 133]`: Farbe, ihre
Rücknahmen, Prompt-Marken. Dieselbe Richtung wie `VISIBLE_ENV` (4.17) und
`SESSION_OVERRIDE_KEYS` (4.26), aus demselben Grund.

Zwei Folgen fallen zusätzlich weg, die die Spezifikation nicht nannte:
`CSI … t` (XTWINOPS setzt und liest den Fenstertitel an OSC 0 vorbei und ändert
die Fenstergröße) und die Nutzlast einer erlaubten OSC-Folge, sobald darin ein
Byte außerhalb von `0x20..=0x7e` steht — ein `ESC` in der Nutzlast ist eine
zweite Folge im Bauch der ersten, und Terminals brechen die äußere daran ab.

**Der Hinweis ist ein eigener Rahmen, der Streifen ist die Zusage.**
Beide entstehen aus demselben Ereignis (`HoldQueue::subscribe`), aber nur der
Streifen über dem Terminal ist das Akzeptanzkriterium: Der Agent kann dieselbe
Zeile selbst schreiben — ein Absender in einem Bytestrom ist keine
Beglaubigung. Die Zeile geht deshalb **neben** den Bytes hinaus
(`TerminalOutput.notice`, seit `1.7`) und nie darin, und jeder Client
entscheidet, wie er sie zeigt: `humanitl sandbox attach` schreibt sie mit
`humanitl_ipc::notice_line` zwischen die Bytes, die Oberfläche zeichnet ihren
Streifen und wirft den Rahmen weg. Bis zum 2026-09-07 schob der Daemon die
Zeile selbst in den Strom; im Emulator der Oberfläche stand sie dann quer über
dem Bild eines Vollbild-TUI, das sie nicht wegzeichnet, weil es nur die
Flächen neu malt, die es selbst kennt. Die Zeile läuft als Ganzes durch
`sanitize_note`, der Pfad wird auf 48 Zeichen gekürzt, und **die eckige
Klammer gehört dem Absender**: `[` wird in allem, was aus dem Agenten stammt,
zu `(`, damit `[humanitl]` in der Zeile genau einmal vorkommt. Verschickt wird
nur an einer Grenze (`TerminalFilter::at_boundary`), damit ein Client, der die
Zeile in die Bytes schreibt, weder eine halbe Folge noch ein halbes Zeichen
zerschneidet; ein Hinweis, der warten musste, geht mit dem nächsten `feed` und
spätestens mit dem Ende der Sitzung hinaus. Er liegt **nicht** im Ringpuffer:
Der Ring ist das Bild, das ein später angehängter Client bekommt, und ein
Hinweis von vorhin gehört nicht in das Bild von jetzt. `ui.terminal_notices`
(Vorgabe `true`, Stufe `advanced`) schaltet den Rahmen ab; der Streifen
bleibt.

**Ein Schreiber, beliebig viele Leser, und die Grenze steht im Daemon.**
`TerminalHub` hält den Platz des Schreibers, und ein `WriterSlot` gibt ihn beim
Fallenlassen frei — ein Platz, der nach einem abgebrochenen Strom belegt
bliebe, verweigerte jeden weiteren Schreiber bis zum Ende der Sitzung. `data`
und `Resize` eines Lesers werden im Handler verworfen. Der Ringpuffer (64 KiB)
hält **gefilterte** Bytes; Ring lesen und Rundfunk abonnieren geschehen unter
demselben Schloss, unter dem gefüttert wird, sonst läge zwischen beidem eine
Lücke oder eine Wiederholung.

**`TERM_002` ist neu:** Das Terminal der Sandbox nimmt weder Eingabe noch
Geometrie an — die Sitzung läuft ohne Pseudoterminal, oder der Agent ist weg
und der Kernel meldet `EIO`. Ohne laufende Sitzung antwortet `Terminal` mit
`IPC_006`, wie `Sandbox`; ein leeres `Open.sandbox_id` heißt „die Sitzung, die
läuft".

**Die Startdiagnostik überlebt das Pseudoterminal.** Ein PTY hat keine
getrennte Fehlerausgabe, und `Shared::verdict` liest genau die. Die ersten
`PTY_MIRROR_BYTES` (2 KiB) der Terminalausgabe werden deshalb in den
Fehlerpuffer gespiegelt — nicht über `append_stderr`, sonst bekäme ein
Zuhörer jedes Byte des Anfangs zweimal. Ohne diese Spiegelung verlöre
`is_userns_failure` seine Quelle, und aus `SANDBOX_003` mit
Behebungsvorschlag würde ein `SANDBOX_012` ohne Grund.

**`resize` ist zwei Schritte.** `tcsetwinsize` trägt die Größe ein, und
`kill_process_group(child_pid, SIGWINCH)` sagt es dem Agenten. Der Kernel tut
das Zweite nicht: Er schickt `SIGWINCH` an die Vordergrundgruppe des
*steuernden* Terminals, und die Sandbox hat mit `--new-session` keines. Aus
demselben Grund erreicht `Ctrl+C` den Agenten als Byte `0x03` und nie als
Signal. Schreiber-Resizes sind auf eine je 50 ms gedrosselt, die letzte
gewinnt.

**`humanitl sandbox attach [--read-only]`** ist die CLI-Hälfte der RPC
(ADR-018). Rohmodus über `rustix::termios`, `SIGWINCH` hinauf, `close` beim
Ende der eigenen Eingabe, und beim Verlassen `ESC [ ? 1049 l ESC [ ? 25 h` in
das eigene Terminal: Ein Vollbild-Agent lässt sonst den Alternativschirm an
und den Cursor versteckt.

**Nur wohlgeformtes UTF-8 geht hinaus, und eine C1-eingeleitete Folge nie.**
Beides kam aus dem Review. Ein Filter, der nur Folgebytes zählt, lässt die
überlangen Formen durch: `E0 82 9B` ist `U+009B` (CSI), `C0 9B` sogar `U+001B`
(`ESC`), und in vier Bytes geht dasselbe. RFC 3629 verbietet sie, und ein
konformer Dekoder macht `U+FFFD` daraus — aber **ein Filter, der zusichert,
dass keine Steuerfolge hinausgeht, darf sich nicht darauf verlassen, dass der
Empfänger korrekt dekodiert**; der Empfänger ist irgendein Terminal des
Nutzers. Ein Mehrbytezeichen wird deshalb zusammengehalten, bis es vollständig
und die kürzeste Kodierung seines Codepunktes ist; was die Prüfung nicht
besteht, fällt weg, auch das schon gesehene Anfangsbyte. Und eine Folge, die
mit einem C1-Byte beginnt, geht nie hinaus, auch wenn dieselbe Folge mit `ESC`
erlaubt wäre: Ohne diese Regel machte der Filter aus `\x9b 2 J` die erlaubte
Sieben-Bit-Form und reichte sie weiter.

**Zwischen `spawn` und der Warteschleife gibt es keinen Rückweg.** `bwrap`
läuft ab dem `spawn`; wer danach zurückkehrt, sammelt es nie ein, und der
Prozess bleibt als Zombie stehen. Der Leser-Deskriptor des Pseudoterminals
wird deshalb schon in `open_pty` verdoppelt und nicht erst nach dem Start.
Einen Fehlerpfad zu entfernen ist besser, als ihn zu behandeln.

**Der Zuhörer der Warteschlange endet mit seiner Sitzung.** `HeldNotices::run`
hängt an einem Kanal, der dem Daemon gehört und länger lebt als die Sitzung.
`accompany` hält deshalb sein `JoinHandle` und bricht es nach `stream_output`
ab. Ohne das bliebe je beendeter Sitzung eine Aufgabe stehen, die einen
`TerminalHub` hält — und mit ihm den `SandboxHandle` und die Herrscherseite
des Pseudoterminals —, und sie könnte noch in den Ring einer Sitzung
schreiben, die es nicht mehr gibt.

**Ein aufgeschobener Hinweis geht mit dem Ende der Sitzung noch hinaus.**
`TerminalHub::finish` gibt aus, was auf eine Grenze gewartet hat, bevor es
`Exit` sendet: Nach dem `flush` steht der Filter wieder auf einer Grenze, und
der Agent schreibt nichts mehr, in das der Hinweis fallen könnte. Ihn dort
wegzuwerfen hieße, genau den Fluss zu verschweigen, der beim Ende noch offen
war.

**Die Oberfläche filtert nicht ein zweites Mal.** `TerminalPane` schreibt, was
kommt, und registriert keinen OSC-Handler; die 16 Farben stehen als
`HTokens.terminal` (`HTerminalPalette`) und leiten sich aus den Zustandsfarben
ab — was ein Mensch in der Warteschlange lernt, gilt im Terminal. Neu in
`packages/ui` ist außerdem `HContextMenu` samt `HContextMenuController`, weil
der Emulator seinen Rechtsklick selbst braucht; zweiter Nutzer ist HUM-030.
Und der Emulator erfährt, wenn er nur zusehen darf (`TerminalView.readOnly`
aus `TerminalSessionState.readOnly` und der Phase): Der Daemon verwirft die
Tastendrücke eines Lesers, und ein Cursor, der auf Eingabe zu warten scheint,
verspricht etwas, das niemand hält.

### 4.29 Aus der Umsetzung des M3-Demoskripts (HUM-046, 2026-09-06)

Abweichungen von `backlog/sprint-3.md`, die dauerhaft gelten. Wo die
Spezifikation anderes sagt, gilt dieser Abschnitt. Sie wurde geschrieben, als
HUM-041, HUM-042, HUM-043, HUM-067 und HUM-087 offen waren, und verlangt
deshalb an fünf Stellen Stolperdrähte statt Zusicherungen. Alle fünf Issues
sind inzwischen gemergt; der Lauf ist die volle Fassung, und die Stolperdrähte
sind Zusicherungen geworden.

**Der Lauf fährt über `humanitl run`, nicht über `humanitl sandbox run`.** Das
ist die eine Entscheidung, aus der die meisten anderen folgen. `humanitl
sandbox run` startet die Sandbox in der Kommandozeile; `humanitl run` bittet
den Daemon darum (`Sandbox(Start)`), und nur auf diesem Weg gibt es die vier
Dinge, die M3 zeigen soll: die Sitzungsauflösung mit Profil und Regeln
(HUM-066, HUM-067), die drei Garantien als `SandboxEvent.check` statt als
Zeilen auf stderr (HUM-041), das Pseudoterminal mit seinen Hinweiszeilen
(HUM-042) und die Zusammenfassung des Laufs (HUM-043). M2 bleibt bei `sandbox
run`; die beiden Wege stehen nebeneinander, und jeder wird von einem Demo
gefahren.

**Das Projektverzeichnis liegt unter dem Heimatverzeichnis des Laufs.**
`SandboxService::check_work_dir` nimmt ein Projekt nur an, wenn es unter
`$HOME` liegt oder genau das Verzeichnis aus `sandbox.work_dir` ist; alles
andere endet mit `SANDBOX_006`. Das ist richtig so — ein Client darf sich
`/etc` nicht als Projekt wünschen —, aber `e2e_short_workdir` aus `lib.sh`
legt sein `work` **neben** das `home` des Wegwerf-Baums, und über `humanitl
run` wäre es abgelehnt worden. Der M3-Lauf legt sein Projekt deshalb selbst
unter `$E2E_WORKDIR/home/project` an und startet `humanitl run` ohne `--work`
aus diesem Verzeichnis heraus: Das ist zugleich der Weg, den ein Mensch geht.

**Fünf Stolperdrähte sind Zusicherungen geworden, zwei bleiben stehen.**
Umgedreht wie in 4.22, nicht gestrichen: Eine Prüfung, die nach der Reparatur
ersatzlos verschwände, hinterließe eine Lücke genau dort, wo vorher eine
Zusicherung stand.

- *Die drei Garantien* (HUM-041): Der Lauf liest die Zeilen `[ok  ] no network
  interface`, `[ok  ] one door` und `[ok  ] seccomp active`, die `humanitl -v
  run` aus `SandboxEvent.check` schreibt.
- *Die Hinweiszeile* (HUM-042): Der Lauf hängt ein zweites Terminal an
  (`humanitl sandbox attach --read-only`) und prüft dort vier Zeilen
  namentlich, dazu die gefälschte.
- *Die Zusammenfassung* (HUM-043): Der Agent schreibt `/work/notes.txt`, und
  `humanitl sessions summary --json` nennt genau diese eine Änderung.
- *`humanitl run`* (HUM-067): Es ist das Fahrzeug des ganzen Laufs, und die
  zweite Sitzung fährt `--profile llm-only`.
- *Die `https`-Variante* (HUM-087): Alle drei moderierten Anfragen gehen über
  TLS; der Stolperdraht auf `--allow-test-ca` ist umgedreht wie in 4.22 und
  stirbt, wenn `humanitld` das Flag nicht mehr kennt.

Stehen bleiben zwei: `humanitl audit` ist ein Platzhalter (HUM-070), also wird
über die Audit-Kette nichts behauptet, und der Draht stirbt, sobald es sie
gibt. Und `humanitl flows list` hat keinen Schalter für `include_passthrough`;
der Draht stirbt, sobald einer da ist.

**Die Durchreiche wird an drei Quellen gemessen, und keine davon ist die
Flow-Liste.** Die Spezifikation verlangt `humanitl --json flows list 'host:…'`
mit `include_passthrough` und ein Feld `decision_source`. Beides gibt es
nicht: `daemon/bin/humanitl/src/cmd/flows.rs` setzt `include_passthrough:
false` fest, die Zeile trägt ein `passthrough`-Bool und kein
`decision_source`, und ein Filterwort `passthrough:true` hilft nicht, weil der
Dienst ohne das Flag `passthrough:false` an denselben Filter hängt. Gemessen
wird deshalb: was der Agent bekam (zehn Rahmen, `tok0` bis `tok9`, `[DONE]`,
und ein Abstand von mindestens 0,15 s zwischen dem ersten und dem letzten
Byte), was der Mock empfing (genau eine Inferenzanfrage, als Strom bedient,
mit dem Rumpf des Agenten unter `/_debug/last`) und die Abwesenheit des
Flusses in der Liste — gepaart mit den vier Flüssen, die dort stehen. Die
Paritätslücke ist dieselbe Sorte wie die von `flows decide` in 4.22 (ADR-018);
sie ist nicht geschlossen, sondern benannt.

**Die Hinweiszeilen stehen nur im `Terminal`-Strom, nicht im
`Sandbox`-Strom.** `TerminalHub::notice` schreibt in den Ring und den Rundfunk
des Hubs; `stream_output` schickt davon unabhängig die gefilterte Ausgabe des
Agenten als `OutputChunk`. Wer `humanitl run` fährt, sieht die Hinweiszeilen
deshalb **nicht** — sie erscheinen erst, wenn sich jemand mit `humanitl
sandbox attach` anhängt. Für den Nutzer ist das folgenlos, weil die Oberfläche
am Terminal hängt; für den Lauf heißt es, dass er zwei Transkripte
mitschreibt (`agent.transcript` von `humanitl run`, `attached.transcript` vom
angehängten Terminal) und die Hinweise im zweiten prüft. Beide sind Artefakte.

**Der Zuhörer der Warteschlange meldet sich erst nach der Isolationsprüfung
an, und was vorher entschieden wird, wird nie angesagt.** `HeldNotices::run`
wird in `accompany` gestartet, also nach `check_isolation_or_kill` und dem
ersten Schnappschuss; der Agent läuft zu diesem Zeitpunkt schon. Die
Warteschlange verteilt ihre Ereignisse als Rundfunk, und wer noch nicht
zuhört, verpasst sie. Für eine **gehaltene** Anfrage ist das folgenlos, weil
sie wartet, bis ein Mensch entscheidet; für eine Anfrage, die eine Regel oder
die Durchreiche sofort entscheidet, ist die Zeile ein Zufall. Gemessen: In
einem Lauf stand `[humanitl] request allowed: POST
<modell>/v1/chat/completions` im Transkript, im nächsten nicht. Der Lauf gibt
dem Agenten deshalb eine Sekunde Vorlauf und zählt nur `request held` — eine
Zahl, die vom Rennen abhinge, wäre auf einem langsamen Läufer mal sieben und
mal acht. Die Lücke selbst gehört behoben (der Zuhörer gehört vor den Start
des Agenten), und solange sie besteht, kann ein Mensch die erste Entscheidung
einer Sitzung im Terminal verpassen.

**Eine gefälschte Hinweiszeile kann durch HTTP nur so weit kommen, wie ein
Request-Target trägt.** Der Unit-Test von `path_for_notice` fälscht mit `\r`,
`ESC` und CSI; über die Leitung geht davon nichts, weil ein Request-Target
weder CR noch LF noch `ESC` enthalten darf — die Rahmung bräche vorher. Übrig
bleibt die eckige Klammer, und die ist der Vektor:
`/a[humanitl]request-allowed`. Der Lauf misst beide Hälften. Die Zeile, die
ein Mensch liest, trägt `(humanitl]request-allowed`, keine Zeile im
Transkript trägt zwei Absender, und die Aufzeichnung trägt den Pfad
unverändert mit der eckigen Klammer: Gesäubert wird die Anzeige, nicht der
Fluss. Die OSC-52-Nutzlast misst der Lauf dort, wo sie wirklich hinkommt — der
Agent schreibt sie selbst in seine Ausgabe, und der Filter des Daemons nimmt
sie heraus, während die Farbfolge daneben stehen bleibt. Zwei Zusicherungen,
ein Paar (4.22).

**`models.dev` steht mit Absicht nicht in `resolver.overrides`.** Die
mitgelieferte Regel `…0001` blockt den Host, und ein Block fällt, bevor
irgendein Name aufgelöst wird (ADR-006). Ohne Eintrag ist der Beleg dafür
stärker: Käme der Block erst nach einer Auflösung, endete der Fluss als
`upstream_dns` statt als Block, und der Lauf sähe es. Der Lauf prüft deshalb
neben der Entscheidung auch, dass das Feld `error` des Flusses leer ist.
`experimental.upstream_port_map` bleibt unberührt: Im eigenen Namensraum ist
der Lauf root und bindet 80 und 443 direkt.

**Ob die OpenCode-Variante fahren kann, entscheidet der `PATH` der Sandbox,
nicht `command -v` auf dem Wirt.** Die Spezifikation prüft `command -v
opencode`. Das ist die falsche Frage: Die Sandbox hängt nur `/usr` ein und hat
`PATH=/usr/local/bin:/usr/bin:/bin` (`profiles/sandbox/default.toml`), ein
Binary unter `~/.local/bin` — der übliche Ort — ist drinnen unerreichbar. Ein
Lauf, der `command -v` glaubte, hielte die Variante für fahrbar und scheiterte
drinnen an einem fehlenden Programm, also an etwas anderem, als er messen
wollte. Der Lauf sucht deshalb in genau den drei Verzeichnissen.

**Ein übersprungener Zweig sieht nie aus wie ein bestandener.** Drei Dinge
zusammen: Die Variante zählt keine Zusicherung, wenn sie nicht lief; ihre
Meldung beginnt mit `SKIPPED:` und nennt den Grund und die Abhilfe; und die
letzte Zeile des Laufs lautet dann `M3 demo: OK with gaps — …` statt `M3 demo:
OK`. `M3_OPENCODE=1` macht aus dem Überspringen einen Fehlschlag,
`M3_OPENCODE=0` schaltet die Variante ab. Läuft sie, vergleicht der Lauf den
Zusicherungszähler vor und nach ihr mit `M3_OPENCODE_ASSERTIONS` und
scheitert, wenn die Zahl nicht stimmt. Der Grund für den Aufwand steht in
`backlog/sprint-3.md` HUM-046: Ein Zweig, der beim Fehlen seiner Voraussetzung
einfach zurückkehrt, meldet Erfolg, ohne etwas geprüft zu haben.

**Der Mock ist Python, eine Datei, mit eigenem Test.** Dieselbe Vorgabe wie in
4.22 für den Fake-Upstream, und aus demselben Grund. Er streamt wirklich: zehn
SSE-Rahmen im Abstand von 30 ms, von Hand gestückelt (`Transfer-Encoding:
chunked`), jeder mit eigenem `flush`. `tests/e2e/mock_llm/self_test.sh` prüft
ihn ohne Daemon und ohne Sandbox in einer Sekunde und läuft in CI als eigener
Schritt vor dem Demo, damit ein roter M3-Lauf von einem kaputten Testdouble
unterscheidbar ist. Meldet er seine Bereitschaft nicht, bricht der Demolauf
dort ab und nicht später an einer Antwort, die niemand erklären kann.

**Der Ausgang jeder Sitzung ist ein Messwert, kein Kommentar.** Die erste
Fassung schrieb an allen drei Stellen `|| e2e_say "… exited non-zero"`: Der
Fehler stand im Protokoll, und der Lauf war trotzdem grün — genau die Klasse,
gegen die dieses Gate gebaut ist. Beide Skript-Sitzungen werden jetzt auf
`0` festgenagelt (`humanitl run exited cleanly`, `the llm-only session exited
cleanly`), und `humanitl run` reicht den Exit-Code des Agenten durch, also ist
jede andere Zahl eine Aussage: 97 eine fehlende Voraussetzung in der Sandbox,
3 eine rote Garantie, 2 kein Daemon. Geschrieben wird das als
`status=0; wait "$pid" || status=$?` und nicht als nacktes `wait`: Unter
`set -e` beendete ein `wait`, das einen Fehlschlag meldet, das Skript, bevor
die Zahl gelesen wäre.

Die OpenCode-Variante ist die eine Ausnahme, und sie ist begründet. Dort läuft
ein fremdes Programm gegen ein Modell, das `tok0 ` sagt; ein `0` zu verlangen
hieße, eine Aussage über OpenCode zu treffen statt über Humanitl. Geprüft wird
deshalb, dass **Humanitl selbst** nicht abgelehnt hat: 2 (kein Daemon), 3
(rote Garantie) und 4 (Sicherheitsverletzung) sind verboten, 1 bleibt
zugelassen, weil es zugleich der Fehlercode der Kommandozeile und ein
möglicher Ausgang des Agenten ist und die beiden über den Code nicht zu
trennen sind.

**Eine Uhr an jeder Spanne, an der etwas stehenbleiben kann.** Jeder `curl` im
Agentenskript, im llm-only-Skript und im eigenen Test des Mocks trägt
`--max-time`, und die Fristen sind verschieden lang, weil die längste erlaubte
Antwort verschieden lang ist: 20 s für die Durchreiche (der Mock ist nach rund
0,35 s fertig), 30 s für die drei moderierten Anfragen (ihre längste erlaubte
Antwort ist die Haltefrist von 20 s, nach der der Proxy selbst `504` schickt),
10 s im eigenen Test des Mocks. Ohne sie bliebe `curl` bei einem Gegenüber
hängen, das mitten in der Antwort stehenbleibt, der Lauf wartete auf einen
Prozess, der nie endet, und das Ganze liefe in den 30-Minuten-Abbruch der CI —
der echte Fehler stünde hinter einer Zeitüberschreitung, die nichts sagt.
Gemessen mit einem Mock, der in der zweiten Sitzung 600 s schweigt: Der Lauf
endet nach 24 s rot, und im Protokoll steht `curl: (28) Operation timed out
after 20001 milliseconds`. Derselbe Gedanke wie in HUM-120; die Uhr misst die
Stille, nicht die Gesamtdauer.

**Der Mock lehnt ein Modell ab, das er nicht bedient.** `--model` sagt, welches
er hat (Vorgabe `mock`), ein anderes bekommt `404` mit dem Namen des
bedienten, und ein Rumpf ohne `model` gilt als „das eine, das da ist". Ein
Testdoppel, das jede Anfrage freundlich beantwortet, verdeckt genau den
Fehler, für den man es hat — einen Modellnamen, den eine Vorlage anders
einsetzt als gedacht. Deshalb steht in der `config.toml` des Laufs auch
`llm.models = ["mock"]`: Der Agent-Adapter setzt den ersten Eintrag als
`{{DEFAULT_MODEL}}` in die `opencode.json` der Sandbox, und ohne ihn fragte ein
echtes OpenCode nach dem Platzhalter. Dazu eine Sperre um den zuletzt
empfangenen Rumpf und um das Zugriffsprotokoll: `ThreadingHTTPServer` bedient
jede Verbindung in einem eigenen Faden, und der Lauf zählt in dieser Datei
Zeilen.

**In einem Zweig, der nie läuft, sammeln sich Zusicherungen, die schon vorher
wahr sind.** Beide Reviewer haben die Schritte 1 bis 12 als messend bestätigt;
die drei inhaltlich schweren Befunde des zweiten Reviews lagen alle in Schritt
13, dem einzigen Zweig, der auf keiner Maschine dieses Issues gefahren werden
konnte. Das ist die Lehre, und sie gehört hierher, weil sie für jeden
künftigen Zweig dieser Art gilt: Ohne Ausführung widerlegt nichts eine Zeile,
die das Falsche misst. Die drei Schatten und ihre Reparatur:

- *„Der echte Agent hat das Sprachmodell erreicht"* zählte alle Zeilen des
  Mock-Protokolls und verlangte mehr als zwei. Zu diesem Zeitpunkt stehen dort
  längst vier: Startprobe, Inferenz des Skript-Agenten, `/_debug/last` und
  Inferenz der llm-only-Sitzung. Die Zeile wäre grün gewesen, wenn OpenCode
  das Modell nie anspricht. Der Zweig nimmt die Zähler jetzt **vor** dem Lauf
  auf und prüft den Zuwachs, und zwar zweifach: dass überhaupt Anfragen
  dazukamen, und dass mindestens eine davon Inferenz war und nicht nur eine
  Modellliste.
- *„Die drei Garantien hielten auch für ihn"* prüfte eine, nämlich
  `no network interface`. Bräche `one door` oder `seccomp active`, bliebe die
  Zeile grün. Der Zweig prüft jetzt dieselben drei einzeln wie beim
  Skript-Agenten.
- *„Hat den Katalog nie geholt"* prüfte, dass kein Fluss dorthin **erlaubt**
  wurde. Ein echter Abruf, den die mitgelieferte Regel blockt, bestünde das
  mühelos — und „hat es nicht versucht" und „wurde daran gehindert" sind zwei
  verschiedene Aussagen über einen Agenten. Der Zweig vergleicht jetzt die
  Zahl der Flüsse zu beiden Katalog-Hosts mit der von vorher; für `models.dev`
  ist das nicht null, sondern der eine geblockte Fluss des Skript-Agenten.

Belegt sind alle drei ohne den Zweig zu fahren: `tests/e2e/mock_llm` liefert
die Zahlen nicht, also werden die Zeilen aus `run.sh` herausgeschnitten und
gegen gestellte Zähler gefahren. In allen drei Fällen wird die neue Fassung
rot und die alte wäre grün geblieben. Ein Ersatz für einen echten Lauf ist das
nicht, und der Abschnitt „Stand" von HUM-046 sagt, welche zehn Zusicherungen
damit weiterhin nie ausgeführt worden sind.

**Bereitschaft wird mit einer Frist gelesen, nicht mit einer Fifo.** `read <
fifo` wartet unbegrenzt, und zwar schon beim Öffnen: Kommt ein Server gar
nicht hoch, steht der Lauf, bis die CI ihn nach dreissig Minuten abbricht.
Beide Server des M3-Laufs schreiben ihre Bereitschaftszeile deshalb in eine
Datei, und `m3_wait_ready` pollt sie mit einer Frist von 20 s und fragt
daneben, ob der Prozess überhaupt noch lebt; bei Ablauf oder Tod steht sein
Protokoll in der Meldung. Gemessen: Ein Mock, der vor `READY` stirbt, färbt
den Lauf nach 0 s rot, einer, der lebt und schweigt, nach 22 s — statt in
beiden Fällen nach dreissig Minuten. Der eigene Test des Mocks liest genauso.
Der M2-Lauf hat die Fifo noch; sie gehört dort in dasselbe Muster überführt.

**Die Historie steht zweimal in den Artefakten.**
`flows-after-first-session.json` ist der Stand, auf den sich die Schritte 7
und 11 beziehen — die vier Flüsse der ersten Sitzung —, und `flows.json`
entsteht am Ende und trägt alles, was danach dazukam. Ein einziger Stand
hieße, dass das hochgeladene Artefakt eine Historie zeigt, die der Lauf selbst
überholt hat.

**Die Zahlen des Laufs.** 95 geprüfte Behauptungen ohne die OpenCode-Variante
(`M3_EXPECTED_ASSERTIONS`), 10 mit ihr (`M3_OPENCODE_ASSERTIONS`). Vier
sichtbare Flüsse in der ersten Sitzung — der geblockte Katalog, die
freigegebene Anfrage, die gefälschte und die verbotene —, fünf nach der
zweiten. Zwei Inferenzanfragen am Mock, eine je Sitzung, beide als Strom
bedient. Zwei bediente Anfragen am zweiten Ziel, beide über TLS. Drei
`request held`-Zeilen im angehängten Terminal. Laufzeit auf dieser Maschine
unter fünf Sekunden ohne das Bauen, gemessen über drei Läufe.

**Die OpenCode-Variante ist geschrieben, aber noch nie gegen ein echtes
OpenCode gelaufen.** Auf der Maschine, auf der sie entstanden ist, liegt
`opencode` unter `~/.local/bin`; die Sandbox sieht es dort nicht, und
`/usr/local/bin` gehört root. Der Zweig ist deshalb aus der Spezifikation und
aus dem Verhalten des Adapters abgeleitet und nicht gemessen. Wer ihn zum
ersten Mal fährt, rechnet damit, dass er etwas findet — und schreibt hierher,
was es war.

**Zwei Kleinigkeiten im Daemon, die dieser Lauf gefunden und nicht angefasst
hat.** `humanitl run --help` sagt weiterhin „Show the session a profile
resolves to; starting it arrives in HUM-067" (`daemon/bin/humanitl/src/cli.rs`,
`Cmd::Run`), obwohl der Befehl seit HUM-067 startet; und die Begründung von
`SANDBOX_006` in `daemon/crates/ipc/src/sandbox.rs` trägt aus einem
umgebrochenen String-Literal zwei Läufe von zwanzig Leerzeichen mitten im
Satz. Beides ist Text, den ein Mensch liest, und beides gehört in das Issue,
das die Datei als Nächstes anfasst. Dazu kommt eine dritte Zeile ausserhalb
des Daemons: `make e2e` beschreibt sich selbst noch mit `E2E_ONLY=m1|m2`
(`Makefile`), obwohl `m3` dazugekommen ist.

### 4.30 Die Notiz einer Entscheidung wird aufgezeichnet (HUM-117, 2026-09-12)

Schritt 6 von HUM-117 verlangt diesen Absatz: er hält fest, was am 2026-09-12
entschieden wurde, damit die Frage nicht ein zweites Mal aufgemacht wird.

**Die Notiz wird gespeichert.** Was ein Mensch beim Blocken schreibt, liegt in
der Spalte `flows.decision_note` (Migration `V8__decision_note.sql`) und reist
als `FlowSummary.decision_note` und `FlowDetail.decision_note` über die
Leitung. Der Grund ist keine Bequemlichkeit: Die Notiz ist der eigene Satz des
Menschen an den Agenten, sie geht ohnehin im Klartext in die 403-Antwort und in
den Kopf `X-Humanitl-Note`, und eine Aufzeichnung, die die Entscheidung ohne
ihre Begründung zeigt, ist die halbe Aufzeichnung. Der frühere Recorder-Test
„the note of the user has no column and must not leak into one" ist damit
hinfällig und ersetzt.

**Nur ein Block, den ein Mensch entschieden hat, trägt eine Notiz.** Die
Bedingung lautet `Decision::Block { reason: BlockReason::User, .. }` zusammen
mit `DecisionSource::User`, und sie steht an allen drei Stellen, die eine Notiz
schreiben könnten: der Spalte im Recorder (`recorder::writer::decision_note`),
der Zeile, die der Daemon live baut (`ipc::convert::human_block_note`), und den
beiden Reduzierern in Dart, die beide durch `humanBlockNote`
(`app/lib/core/domain/flow_event.dart`) gehen: `history_page.dart` und
`fake_daemon_client.dart`. Ein Block der Maschine hat
denselben Typ und trägt trotzdem einen Satz — `block_checksum_secret` schreibt
„a checksum-confirmed secret was found in this request and
hold.hard_block_checksum_secrets is on" —, und ein solcher Satz darf nirgends
als Notiz eines Menschen erscheinen. Die Quelle wird nie geraten:
Wo sie unbekannt ist, bleibt das Feld leer.

**Ins Audit-Log kommt die Notiz nicht.** `docs/SECURITY.md` 8 und HUM-050
schließen das aus. `FlowDecided::new` (`daemon/crates/audit/src/kinds.rs`)
bekommt die ganze `Decision` und nimmt daraus die Art der Entscheidung, wer sie
traf, die Regel, wenn eine sie trug, und ob die Anfrage bearbeitet wurde — den
Satz nicht.

**`/why/<id>` bleibt an der Sitzung.** Der Rückfall auf die Aufzeichnung ändert
nichts an 4.24: Beantwortet wird nur, was zur Sitzung des Fragenden gehört. Da
`humanitld` bei jedem Start mit `SessionId::new` eine neue Sitzung anlegt und
keine alte fortsetzen kann, antwortet `/why` nach einem Neustart des Daemons
`404`. Das ist die Zusage und kein Mangel. Was der Rückfall trägt, ist ein
Flow, den die Registry innerhalb einer laufenden Sitzung nicht mehr hält. Über
`ListFlows` und `GetFlow` steht die Notiz auch nach dem Neustart.

### 4.31 Aus der Umsetzung von `config`, `audit` und `daemon` (HUM-070, 2026-09-18)

**Codes, die von der Spezifikation abweichen.** Die Spezifikation von HUM-070
ist vor dem Register geschrieben und vergibt Codes nach ihrer eigenen
Zählung; es gilt das Register (Abschnitt 4.6).

| Spezifikation | Gebaut | Grund |
|---|---|---|
| `config set` mit ungültigem Wert: `CONFIG_001` | `CONFIG_003` | `CONFIG_001` heißt „Config-Datei ungültig", `CONFIG_003` „Wert außerhalb des Bereichs"; die Datei ist in Ordnung, der Wert nicht. |
| `config edit`, Datei danach kaputt: `CONFIG_002` | `CONFIG_001` | `CONFIG_002` heißt „Unbekannter Schlüssel". |
| `daemon install` ohne Nutzersitzung: `DAEMON_002` | `DAEMON_010` | `DAEMON_002` ist „Proto-Version inkompatibel", `DAEMON_009` gehört dem Abschied (HUM-142). |
| `daemon install`, Binary fehlt: `DAEMON_003` | `DAEMON_007` | `DAEMON_003` ist „Socket bereits belegt"; `DAEMON_007` (HUM-044) sagt genau das. |

Neu im Register: `DAEMON_010` (keine Nutzersitzung), `DAEMON_011` (Binaries
aus dem `AppImage` nicht ablegbar), `DAEMON_012` (`journalctl` fehlt),
`AUDIT_008` (Export nicht schreibbar), `CONFIG_017` (kein Editor),
`CONFIG_018` (Schlüssel ist eine Gruppe).

**Die Form eines Fehlers unter `--json`.** Die Spezifikation schreibt
`{"diagnostic": {code, severity, title, why, fix}}`. Die Kommandozeile schreibt
seit HUM-064 das Objekt selbst, ohne die Hülle, und jeder Test und jedes
Skript liest `code` auf oberster Ebene. Die Hülle kommt nicht: Sie änderte die
Form jedes Fehlers jedes Unterkommandos, um einen Namen zu tragen, den ein
Leser ohnehin an `code` erkennt. Wo ein Befund Teil eines Ergebnisses ist
(`audit verify` bei gebrochener Kette), steht er als Feld `diagnostic` im
Ergebnis.

**`daemon install` aktiviert den Dienst, nicht den Socket.** Die
Spezifikation nennt `enable --now humanitld.socket`. Der Daemon liest
`LISTEN_FDS` noch nicht; ein von systemd gehaltener Socket sähe für ihn wie
eine zweite Instanz aus (`DAEMON_003`). `packaging/systemd/humanitld.socket`
liegt bereit und wird nicht geschrieben; HUM-053 stellt um.

**Unter `--json` entfällt die Ankündigung von `daemon install`.** HUM-044
schrieb sie „an jedem Ausgabeschalter vorbei" auf `stderr`, auch unter
`--json`. Seit HUM-070 gehört `install` zum JSON-Vertrag (ein Objekt auf
`stdout`, `stderr` leer); Text und Befehle stehen dann im Objekt
(`unit_text`, `commands`). `-q` schaltet die Ankündigung weiterhin nicht ab.

**Ein Weg in `config.toml`.** `humanitl config set` und `SetConfig` des
Daemons schreiben beide über `humanitl_config::edit::set_value`: Kommentare,
Verweise, Byte-Reihenfolge und CRLF bleiben, eine `flock`-Sperre auf dem
Verzeichnis ordnet Schreiber über Prozesse hinweg, und ein Prüfschritt vor dem
`rename` lädt die Nebendatei mit allen übrigen Ebenen. Ein zweiter Schreiber
neben diesem wird nicht gebaut.

**Die Probe von `config set` bestimmt die Quellen neu.** Welches
Projekt-Profil gilt, hängt an `sandbox.work_dir`; die Probe ruft deshalb
`humanitl_config::sources_with_global` mit der Nebendatei auf, statt die
Datei in einem vorab bestimmten Satz zu tauschen. Lädt die Konfiguration mit
dem neuen Wert nicht, zählt die Probe alle Befunde vorher und nachher: Die
Ladung meldet nur ihren ersten, also nimmt die Probe den Schlüssel jedes
Befunds (der früheste Blattpfad in `why`) aus globaler Datei, Projekt-Profil
und Umgebung und lädt neu, höchstens 16 Mal. Geschrieben wird, wenn nachher
kein Befund steht, den es vorher nicht gab (gleicher Code am gleichen
Schlüssel), und keiner den gesetzten Schlüssel nennt. Ein Befund ohne
Schlüssel beendet das Zählen und verhindert das Schreiben. Die Prüfung in
`validate.rs` selbst meldet weiter nur den ersten Befund; sie alle sammeln zu
lassen hieße, jede Stufe der Ladung (Parsen, Schema, Vertrauensgrenze, Werte)
auf eine Liste umzustellen.

**Kopien aus einem `AppImage` heißen `<version>.<stempel>`.** Die
Spezifikation nennt `~/.local/lib/humanitl/<version>/`. Wer dieselbe Fassung
ein zweites Mal installiert, müsste dann das Verzeichnis ersetzen, auf das
`current` gerade zeigt, und ein Abbruch zwischen den beiden Umbenennungen
ließe `current` ins Leere zeigen. Jede Kopie bekommt deshalb ein eigenes
Verzeichnis; `current` wird erst umgehängt, wenn sie vollständig ist, und erst
danach geht die alte.

**`output.rs` heißt `render.rs`, `docs/CLI.md` heißt `docs/cli.md`.** Beide
gab es vor HUM-070 unter diesem Namen; ein zweiter Renderer oder ein zweites
Dokument, das sich nur in der Schreibweise unterscheidet, wäre schlechter.

### 4.32 Aus der Umsetzung der `Audit`-RPC (HUM-156, 2026-09-18)

**Ein Rückfall nur bei Schweigen.** Eine Kommandozeile, die zuerst den Daemon
fragt und sonst selbst rechnet, fällt nur zurück, wenn kein Daemon antwortet:
`Unavailable`, `Unauthenticated` oder `Unimplemented` (ein Daemon, der den
Aufruf noch nicht kennt). Eine Ablehnung ist eine Antwort; ihr Befund ist die
Auskunft und wird nicht durch eine schwächere Rechnung ersetzt. Für
`humanitl audit` steht das in `Refusal` (`daemon/bin/humanitl/src/cmd/audit.rs`).

**Ein Export, eine Stelle.** Den Audit-Export schreiben Daemon und
Kommandozeile mit demselben Code (`humanitl_audit::export`). Das CSV hat die
zwölf Spalten aus HUM-050 (`seq,ts,session,kind,flow,host,method,decision,
rule,status,size,hash`); die acht Felder eines Records aus HUM-070 gelten nicht
mehr.

**Zeitraum auf der Leitung einschließlich.** `AuditRequest.Export.from/to` und
`Query.from/to` schließen beide Grenzen ein; ein Client, der halboffen
schneidet, schickt als obere Grenze die letzte ganze Mikrosekunde davor.

**Eine Frage verändert die Kette nicht.** `Audit` schreibt keinen Record,
auch nicht `audit.verified`: Der Kopf, den Oberfläche und Kommandozeile
vergleichen, bliebe sonst nie stehen.

Neu im Register: `AUDIT_009` (Audit-Anfrage ungültig, gRPC `InvalidArgument`).

### 4.33 Aus der Umsetzung der Pause mit offenen Funden (HUM-049, 2026-09-18)

Verkleinerter Umfang, siehe Kopf von `backlog/sprint-4.md`. Die Abweichungen von der Spezifikation:

- **Die harte Sperre bleibt eine sofortige Sperre.** Seit HUM-023 blockt `FlowHandler::analyze` eine Anfrage mit bestätigtem Geheimnis unter `hold.hard_block_checksum_secrets` als System (`BlockReason::Secret`), bevor jemand gefragt wird; auch eine Regel `allow` und die Durchreiche zum Sprachmodell kommen daran nicht vorbei. Die Spezifikation beschrieb stattdessen eine gehaltene Anfrage, deren `Decide(Allow)` mit `HOLD_004` scheitert. Das ist nicht gebaut: Es hätte die Sperre für Regel-Freigaben neu schließen und `daemon/crates/ipc/src/server.rs` umbauen müssen, den HUM-156 gleichzeitig umbaut. Stattdessen trägt die sofortige Sperre jetzt den Befund `HOLD_004`, und dieselbe Prüfung läuft über die Funde des zweiten Scans einer bearbeiteten Fassung: Wer ein bestätigtes Geheimnis in den Entwurf schreibt oder stehen lässt, dessen Freigabe nimmt das System zurück (`BlockReason::Secret`). Der Weg über den Editor bei gesetztem Schalter ist HUM-159.
- **Eine Prüfung, ein Ort.** `humanitl_proxy::findings::check_allow(findings, hard_block)` und `hard_blocks(finding)` stehen in `daemon/crates/proxy/src/findings.rs`, nicht in `hold.rs`: Die Warteschlange kennt keine Funde (Modulkommentar von `hold.rs`). Gesperrt wird nur `Tier::Checksum` in den Arten `ApiKey`, `Jwt`, `Iban`, `CreditCard`; heute tragen nur IBAN und Kreditkarte diese Stufe. `edit::remaining_findings` liefert dafür die Liste statt der Zahl.
- **Bereich `hold`.** `HOLD` mit 001 bis 009 steht in `AREAS`; vergeben ist nur `HOLD_004`, weil der Name in Spezifikation und Oberfläche so feststand. 001 bis 003 sind frei.
- **Keine Bestätigung auf dem Draht.** `DecideRequest.acknowledged_findings` (Feld 8) und `ignore_always` (Feld 9) sind nicht angelegt; „Trotzdem senden" schickt ein gewöhnliches `Decide(Allow)`. Für die harte Sperre ist das gleichgültig, weil eine Bestätigung sie nie aufhebt; was fehlt, ist die Spur in `findings.resolved`, im `Decided`-Ereignis und im Audit (HUM-160).
- **Die Pause in der Oberfläche.** `openFindingsPauseProvider` (Flow-Id oder null) sagt, über welcher Anfrage sie steht; `FindingsPause` in `app/lib/core/ui/findings_pause.dart` (seit HUM-161; vorher unter `features/intercept/widgets/`) ersetzt die Controls der Aktionsleiste. Ein Klick auf die amberfarbene Freigabe, `Enter` und `A` öffnen sie bei **einer** Anfrage; über eine Gruppe bleibt es beim Halten oder einer Taste (`docs/UX.md` 4.7). Das Halten der Freigabe sendet weiter ohne Pause. `InterceptDecision.allow` heißt dafür `allow({remember, acknowledged})`; `allowMany` behält `confirmed` für Gruppen und reicht `acknowledged` an die einzelne Anfrage weiter. Ob die Pause steht, sagt genau ein Prädikat, `findingsPauseVisibleProvider` in `providers/decision.dart`: geöffnet über dieser Anfrage, sie ist gehalten, sie ist die ganze Auswahl, und sie hat noch einen offenen Fund. Die Leiste zeichnet danach, und `S`, `P`, `Esc` wirken nur danach; sonst wäre eine unsichtbare Pause über die Tastatur noch bedienbar. Den gekürzten Wert zeigt die Pause, wie `display_prefix` ihn bringt (`daemon/crates/findings/src/display.rs`, maskiert und mit eigenem `…`); die Liste scrollt ab 160 px, damit die Knöpfe sichtbar bleiben.
- **Tasten der Pause.** `SendAnywayIntent` (`S`, in `decisionKeys`), `PseudonymizeIntent` (`P`), `CloseFindingsPauseIntent` (`Esc`) liegen in `findingsPauseShortcuts()`, gebunden von einem eigenen `Shortcuts` zwischen den Actions und dem Fokus des Bildschirms. Solange keine Pause offen ist, sind ihre Actions aus und die Tasten fallen durch, `Esc` also an den einmaligen Hinweis und `S`, `P` ins Notizfeld. `B` braucht keine eigene Bindung.
- **Pseudonymisieren.** `InspectorEditorBuilder` trägt `{required bool replaceAll}`; `EditorScreen.replaceAllOnOpen` ruft nach dem Laden einmal `DraftNotifier.replaceAllOpen`. Der Editor-Knopf „Editierte Version senden" fragt seit HUM-161 bei verbliebenen Funden: Er heißt dann „Editierte Version senden mit n Funden" (`editorSendWithFindings`), und Klick oder `Ctrl+Enter` öffnen dieselbe Pause an der Stelle der Editor-Leiste, über den offenen Funden des Entwurfs. Dafür nimmt `FindingsPause` `count` und die Liste `findings` statt eines `FindingSet`, dazu `onBlock` (null lässt „Blockieren" weg), `pseudonymizeLabel` (im Editor „Alle durch Pseudonyme ersetzen") und `letterKeys` (im Editor falsch: `S`, `P`, `B` schreiben dort ins Feld). `EditorScreen` bekommt `onBlock` und `sendRefused`; unter der harten Sperre fehlt „Trotzdem senden", solange ein offener Fund die Stufe `checksum` trägt. Ein Fund des Entwurfs trägt seinen Wert als Anker (`FindingView.value`); nach jeder Eingabe und jeder Ersetzung ordnet `reanchorFindings` (`app/lib/features/editor/model/anchoring.dart`) die Funde ihren Werten neu zu: eins zu eins (zwei Funde teilen nie eine Kopie), ersetzt wird nur, wo der Wert noch genau so steht, ein Fund ohne freie Kopie an seinem Ort bleibt offen und ohne Stelle, solange der Wert irgendwo in Rumpf, Kopfzeilen (Name und Wert), Methode, Pfad oder Query steht (in Pfad und Query auch prozentkodiert), `FindingStatus.removed` gilt erst, wenn er nirgends mehr steht, und ein ersetzter oder entfernter Fund wird wieder offen, sobald sein Wert frei dasteht (Zurücktippen, `Ctrl+Z`). `ignored` setzt nur `ignoreFinding`. Ein Fund, dessen Bereich sich nicht auf einen Wert umrechnen lässt oder dessen Kopfzeile unter gleichnamigen nicht eindeutig ist (`FindingView.unplaced`), bleibt offen, zählt für Knopf und Pause und wird nie ersetzt; trägt er einen Wert oder mögliche Werte (`FindingView.alternatives` bei mehrdeutiger Kopfzeile), ist er `removed`, sobald keiner davon mehr hinausginge. Eine Auswahl mit `Ctrl+R` trägt ihren Text als Anker, damit `Ctrl+Z` sie wieder öffnet, gilt aber nur an ihrem Ort: Sie ist eine Entscheidung über diese Stelle, oft ein kurzes Wort, und öffnet sich nicht an zufälligen Kopien anderswo. Pfad und Query werden nachsichtig dekodiert verglichen (nur gültige `%XX`, `+` als Leerzeichen, UTF-8 mit Ersatzzeichen), auch beim Wiederöffnen. „Alle ersetzen“ läuft, bis nichts mehr ersetzt wird. Solange der Editor offen ist, sind die Tasten der Warteschlange aus.

### 4.34 Aus der Umsetzung der Pakete und der Unit (HUM-053, 2026-09-18)

**Abweichungen von der Spezifikation, jede mit Grund.**

| Spezifikation | Gebaut | Grund |
|---|---|---|
| `fastforge release`, `distribute_options.yaml`, `justfile` | `make package` mit `packaging/deb/build-deb.sh` und `packaging/appimage/build-appimage.sh` | Das `.deb` der Vorabversionen baut seit 0.0.1 Debians eigenes Werkzeug, lintian ohne Fehler und Warnungen; ein zweiter Weg zum selben Paket wäre eine zweite Wahrheit. Das Repository hat ein `Makefile` und kein `just`. |
| `daemon install` beim Paket: nur `enable --now humanitld.socket` | Erledigt durch HUM-164: seither wie spezifiziert nur `enable --now humanitld.socket` | Bis HUM-164 las ein Client das Token vor dem Verbinden, und ein Socket allein weckte den Dienst nie; deshalb aktivierte `daemon install` auch den Dienst. Seit HUM-164 öffnet ein Client ohne Token den Socket einmal und wartet höchstens zehn Sekunden auf das Token (`humanitl_ipc::client::token_or_wake`). `daemon uninstall` meldet weiter beide Units ab. |
| `humanitld.service` mit `Requires=humanitld.socket`, `After=humanitld.socket` | keine Zeile zur Socket-Unit | Eine Socket-Unit gleichen Namens ordnet sich selbst vor den Dienst und reicht ihm ihren Socket; `Requires=` legte den Weg ohne Paket (Archiv, `AppImage`) still, auf dem es keine Socket-Unit gibt. |
| `ProtectKernelTunables`, `ProtectKernelLogs`, `ProtectHostname`, `RestrictSUIDSGID`, `MemoryDenyWriteExecute`, `SystemCallArchitectures=native` | nicht gesetzt | Gemessen mit `systemd-run --user` und den Escape-Tests unter der Unit: Die ersten drei verhindern das `/proc` der Sandbox, `RestrictSUIDSGID` lässt bubblewrap an `/usr` scheitern, `MemoryDenyWriteExecute` erbt der Agent, und node stirbt beim Start, `SystemCallArchitectures=native` tötet den Shim bei der Prüfung seines Filters (`docs/INSTALL.md#hardening`). Ungefragt ebenfalls weggelassen: `PrivateDevices` (kein Terminal für den Agenten, `TERM_002`). Dazugekommen: `sethostname` im `SystemCallFilter`, weil bubblewrap die Sandbox benennt. |
| `postinst` mit `update-desktop-database` und `gtk-update-icon-cache` | kein `postinst` | Die Trigger von `desktop-file-utils` und `hicolor-icon-theme` tun dasselbe, ohne ein Skript, das als root läuft. |
| `packaging/deb/dev.humanitl.humanitl.desktop` | die Desktop-Datei des Pakets | Eine zweite Fassung liefe der ersten davon. |
| Setup-Schritt „Dienst aktivieren" mit eigenem Knopf | der Knopf aus HUM-044 („Installieren und starten") | Er ruft `humanitl daemon install`, und das erkennt die Units des Pakets selbst; eine zweite Entscheidung in der Oberfläche wäre Fachlogik im Client (ADR-018). |

Neu im Register: `DAEMON_013` (der von systemd übergebene Socket ist nicht
zu bedienen: mehr als einer, keiner an einem Pfad, oder ein anderer Pfad als
der, an dem die Clients suchen).

**`humanitld` erlaubt `unsafe` nur in `systemd.rs` und in `main`.**
`#![forbid(unsafe_code)]` ist `#![deny(unsafe_code)]` geworden. Erlaubt ist es
für die Übernahme des übergebenen Sockets: `fcntl(F_DUPFD_CLOEXEC)` auf die
Nummer 3, besessen wird nur das Duplikat; `getsockopt` für `SO_TYPE` und
`SO_ACCEPTCONN`; `close(3)` erst nach bestandener Prüfung; und
`std::env::remove_var` für `LISTEN_PID`, `LISTEN_FDS` und `LISTEN_FDNAMES`.
Das Entfernen geschieht in `main` vor dem Bau der Tokio-Laufzeit, solange der
Prozess einen einzigen Thread hat; deshalb ist `claim_from_process` selbst
`unsafe fn` mit diesem Vertrag. `libc` ist dafür von den Dev- in die normalen
Abhängigkeiten von `humanitld` gewandert. Die Standardbibliothek hat für keinen
dieser Schritte einen sicheren Weg, und eine Bibliothek wie `listenfd` täte an
derselben Stelle dasselbe, ohne die Prüfungen auf Typ und `listen`.

**`daemon install --json` trägt `units`.** Die Namen, die `enable --now`
bekommt; `action` ist `packaged`, wenn nichts geschrieben, sondern nur die
Units des Pakets aktiviert wurden.

### 4.35 Aus der Umsetzung der Paritäts-Tabelle (HUM-078, 2026-09-19)

- **Kein Attribut `#[humanitl(rpc = "…")]`.** `clap` lehnt fremde Attribute an seinen `derive`-Typen ab; ein eigenes Makro nur dafür wäre mehr Code als die Zuordnung selbst. Die Zuordnung steht als `PARITY: &[(&str, &str)]` in `daemon/bin/humanitl/src/parity.rs`, eine Zeile je Paar aus RPC und Unterkommando samt Schaltern, zum Beispiel `("Humanitl.GetBody", "flows show --body")`. Die Tests dort lösen jede Zeile gegen `cli::command()` auf: Die Wörter vor dem ersten Schalter müssen ein Unterkommando ohne weitere Unterkommandos ergeben; danach darf nur ein langer Schalter dieses Unterkommandos stehen (Aliasse und globale Argumente zählen), gefolgt von höchstens einem Wert, wenn er einen nimmt, und dann einem erlaubten. Jedes andere Wort, auch ein kurzer Schalter, ist ein Fehler. Das Modul wird nur für Tests übersetzt, im Binary hat die Tabelle keine Aufgabe. ADR-018 nennt noch das Attribut; gemeint ist dieselbe Pflicht.
- **Die Spalte „CLI" nennt Unterkommando und Schalter, nicht die volle Synopse.** `cargo xtask docs` liest `PARITY` als Text und sieht die `clap`-Struktur nicht; eine handgeschriebene Synopse wäre die gepflegte Tabelle, die ADR-018 ausschließt.
- **Der Ort in der Oberfläche ist ein Pfad.** `app/lib/core/parity.dart` nennt je RPC eine Datei unter `app/lib/` ohne `.dart` (`features/intercept/widgets/action_bar`), und der Generator prüft, dass es sie gibt. Ein verschobenes Widget bricht `parity-check`, bis die Zeile folgt.
- **Streng in beide Richtungen.** Eine RPC ohne CLI-Zeile und ohne Ausnahme bricht den Lauf, ebenso ein Eintrag in `PARITY`, in der UI-Registry oder in `daemon/xtask/parity_exempt.toml`, der eine RPC nennt, die der Vertrag nicht kennt, eine Ausnahme ohne Begründung, eine Ausnahme mit CLI-Zeile und jede Zeile in den beiden Tabellen, die nicht im festen Format steht. Nur eine fehlende UI-Zeile ist eine Warnung.
- **Ein Tor, zwei Schritte.** `scripts/ci/parity-check.sh` (CI-Job `parity-check`, lokal `make parity-check` in `make check` und in `tools/verify-commit.sh`) fährt zuerst die Tests in `daemon/bin/humanitl/src/parity.rs`, weil der Generator `PARITY` nur als Text liest und nicht sieht, ob es ein Unterkommando gibt, dann `cargo xtask docs --check` statt eines Vergleichs über die Versionsverwaltung: Der Generator vergleicht die erzeugte Tabelle mit der Datei auf der Platte und schreibt nichts. In der CI ist das die eingecheckte Datei; lokal läuft die Prüfung auch in einem Arbeitsbaum mit offenen Änderungen. Das Skript endet bei einem Befund mit Exit 1 (bei einem roten Test mit 101), `make` meldet daraufhin Exit 2. Nicht geprüft werden Parität auf Feld-Ebene (bietet ein Unterkommando alle Felder seiner RPC an, vergleiche HUM-090) und Fähigkeiten, die nur in einem Client stehen und keine RPC haben (HUM-092).
- **Stand der Zuordnung.** In `PARITY` steht nur ein Unterkommando, das die RPC wirklich über gRPC aufruft. `Subscribe` hat als CLI-Entsprechung `run --ask terminal`, bis es `flows watch` gibt (HUM-169). `GetConfig` und `SetConfig` sind Ausnahmen in `daemon/xtask/parity_exempt.toml`: `config get` und `config set` lesen und schreiben die Konfiguration lokal über denselben Lader und `humanitl_config::edit::set_value` wie der Daemon (4.31), fragen ihn aber nicht, und `SetConfig` nimmt im Daemon heute nur `sandbox.env.*` an (HUM-151). Die echte Anbindung folgt mit HUM-069/HUM-170. `GetConfig` und `GetSessionSummary` haben noch keinen Ort in der Oberfläche (HUM-170).

### 4.36 Aus der Umsetzung der Sprachen (HUM-052, 2026-09-19)

**Das Glossar steht in `docs/GLOSSARY.md` und wird geprüft.** Jede Zeile nennt
den ARB-Schlüssel, der den Begriff trägt; `app/tool/l10n_lint.dart`
(`make l10n-lint`, CI-Schritt „Localizations") verlangt, dass der Schlüssel in
beiden Dateien steht und den Begriff der Sprache als ganzes Wort enthält, und
dass kein deutscher Text ein Wort der Tabelle „Forbidden words" benutzt
(„abgefangen", „Treffer", „anonymisier…", „ablehn…"); die Tabellen heißen seit
HUM-086 „UI terms" und „Forbidden words". Wer einen Begriff ändert,
ändert zuerst diese Datei. Mit dem Glossar sind im Deutschen nachgezogen:
„Nachfragen" statt „Fragen", „Pseudonymisieren" statt „Schwärzen", „Zeit
abgelaufen", „LLM-Durchleitung", „Editiert", „Anhalten" als Rail-Label, „Fund"
statt „Finding", „Secret" statt „Geheimnis", „Session" statt „Sitzung" und die
Du-Form in den sieben Texten, die noch siezten.

**Ein Wort je Begriff, seit Sprint 9 (#79).** Das Glossar legt in den
Abschnitten „Concepts", „Isolation levels" und „Setting levels" für jeden
Begriff, dem ein Nutzer begegnet, genau ein englisches und ein deutsches Wort
fest, gleich in Kommandozeile, Terminal-Ansichten, App, Dokumentation und
Diagnosen; eine zweite, einfachere Sprache für Einsteiger gibt es nicht. Neue
Texte nehmen nur diese Wörter: „wartet auf Entscheidung" statt „angehalten" als
Zustand, „Arbeitskopie" statt „Wegwerf", „Agenten (isoliert installiert)" statt
„Depot", „im Hintergrund weiterlaufen lassen" und „wieder öffnen" statt
Abhängen und Anhängen, „Hintergrunddienst" statt „Daemon",
„manipulationserkennbares Protokoll" statt „Audit-Kette", „Session" statt
„Sitzung", „Projektordner" statt
„Arbeitsverzeichnis", die drei Isolationsstufen mit ihren technischen Namen und
dem Sandbox-Backend als zweiter Angabe, eine sichtbare Projekt-Ebene „Dieses
Projekt" mit der Marke „aus dem Repository". Bezeichner, Konfigurationsschlüssel,
Protokollfelder, Befehlsnamen und Diagnose-Codes bleiben, wie sie sind (`held`,
`disposable`, `depot`, `daemon`). Kein Wort verspricht mehr, als das Werkzeug
tut („sicher", „manipulationssicher"). Die Tabelle „Replacement table" im
Glossar ist die Arbeitsliste der Bereinigung, die als eigenes Issue folgt; bis
dahin beschreibt „UI terms" die ARB-Dateien, wie sie sind, und eine Zeile dort
ändert sich im selben Commit wie ihr ARB-Text. ADRs und die Sprint-Dateien
bleiben in den Wörtern ihrer Zeit.

**Englisch „Allow" auf dem Knopf, nicht „Send".** Die Spezifikation von HUM-052
nannte „Send"; `docs/UX.md` 4.6 legt die drei Orte mit Begründung fest, und
das Glossar folgt UX.md.

**Die Sprachprüfung hat fünf Teile:** Schlüsselgleichheit und gleiche
Platzhalter in `en` und `de` (ICU wird geparst, Zweigtexte eines Plurals sind
keine Platzhalter), `description` an jedem englischen Schlüssel, keine
Literale mit einem Wort in dem, was angezeigt wird, unter `app/lib/features`
und `app/packages/ui/lib` (außer `// l10n-exempt` in Zeile 1, heute nur die
beiden Galerien), Titel und Grund für jeden Code des Registers, das Glossar.
Angezeigt ist das erste Argument von `Text`, `SelectableText`, `RichText` und
ihren `.rich`-Formen und jedes benannte Argument `text:`, `title:`, `hint:`,
`body:`, `message:`, `tooltip:`, `why:`, `detail:`, `semanticsValue:` oder auf
`Label`; gezählt wird der ganze Ausdruck bis zum nächsten Komma (Bedingung,
Verkettung, Literale in einer Interpolation). Ausgenommen, jeweils mit Grund in
`tool/l10n_lint.dart`: Argumente von `Key`/`ValueKey` (Bezeichner),
`debugLabel` (nie auf dem Schirm) und `title:`/`why:` eines `Diagnostic` (die
Worte des Absenders, übersetzt wird am Code). Ein Literal ohne Buchstaben
außerhalb seiner Interpolationen ist kein Wort und bleibt erlaubt. Der Nachweis
des Daemons in der Einrichtung („humanitld 0.4.0, contract 1.9") steht deshalb
nicht mehr als Satz im Provider: `SetupCheck.daemon` trägt die Daten, die Zeile
baut `setupEvidenceDaemon`.

Listen sichtbarer Texte zählen ebenso: benannte Argumente `labels:`,
`columns:`, `options:`, `items:` und alles auf `Labels` (`tabLabels`,
`durationLabels`, `targetLabels`), jeweils nur die Elemente der Liste selbst,
nicht Argumente eines Aufrufs darin (`HSegmentOption(value: 'allow')` bleibt
frei, sein `label:` prüft sich selbst). Eine Konstante derselben Datei
(`const`, `static const`, `final` mit String- oder Listen-Initialisierer)
zählt an einer Textposition wie ihr Literal, außer als Eingabe eines Aufrufs
(`l10n.auditRetentionChain(auditRetentionKey)` zeigt die ARB-Nachricht).
**Grenze:** Konstanten aus anderen Dateien löst die Prüfung nicht auf; dafür
bräuchte sie den Analyzer. Ein Anzeigetext gehört ohnehin nicht in eine
geteilte Konstante, sondern nach ARB. Ebenso ohne Analyzer: `title: title` gilt als
Weitergabe eines Parameters gleichen Namens, nicht als die Konstante, aber nur,
wenn die Datei einen Parameter oder ein Feld dieses Namens ohne
Initialisierer deklariert; sonst zählt die Konstante. Flutters eigene
Textparameter zählen mit: jeder Name auf `Text` (`hintText`, `labelText`,
`errorText`, `helperText`) und `value:` nur innerhalb von `Semantics`. Eine
Konstante zählt auch im `?`-Zweig einer Bedingung, als Wert einer `const`-Map
(`{K.a: 'Allow'}`), in einer Interpolation (`'$_g'`, `'${_g}'`) und als zweite
Konstante einer Deklaration (`const _a = 'x', _b = 'Hello'`). Die einzige
Aufruf-Ausnahme ist `l10n.<member>(...)`: Dort ist die Konstante ein
Platzhalter der ARB-Nachricht. In jedem anderen Aufruf (`emphasize(_title)`,
`Wrap(_g)`, `(_g)`) zählt sie.

**`use-escaping: true`.** Ein Apostroph in einer Nachricht wird in ARB als `''`
geschrieben; ein einzelnes `'` beginnt einen wörtlichen Abschnitt. Die
Beschreibung unter `@schlüssel` ist davon nicht betroffen.

**Diagnosen werden am Code übersetzt.** `DiagnosticL10n.resolve`
(`app/lib/l10n/diagnostic_l10n.dart`) liefert `title` (`diag<CODE>Title`, sonst
der Titel des Daemons, sonst der Code), `why` (`diag<CODE>Why`, sonst der Satz
des Daemons) und `cause`: den gemessenen Satz des Daemons, wenn er einen
mitschickt, sonst `why`. In den Grund-Platz einer Karte gehört `cause`
(`docs/UX.md` 4.4); der übersetzte Grundsatz ersetzt nie Pfad, Host und
Fehlertext des Daemons. Ein Fix-Label je Code gibt es nicht, weil `FixControl`
nach Art der `FixAction` beschriftet. Wer einen Code ins Register aufnimmt,
legt im selben Commit `diag<CODE>Title` und `diag<CODE>Why` in beiden
ARB-Dateien an und die Zeile in `diagnosticTexts`; Lint und
`test/l10n/diagnostic_l10n_test.dart` fallen sonst.

**Sprachwahl.** `languageProvider` (`features/shell/providers/language.dart`)
hält die Wahl, `null` heißt „wie der Desktop". `WidgetsApp.locale` folgt ihm,
ein Wechsel gilt sofort im ganzen Fenster; die Palette bietet „Sprache
wechseln zu …". Ohne Wahl fällt jede Sprache außer Deutsch auf Englisch
zurück, auch `C` und `POSIX`: `preferred-supported-locales: [en]` in
`app/l10n.yaml`, weil `flutter gen-l10n` die Liste sonst alphabetisch sortiert
und ein französischer Desktop Deutsch bekam. Einen `configProvider` gibt es
nicht; `ui.language` zu lesen und zu schreiben ist HUM-172.

**Die Wörter der Komponentenbibliothek.** `hLocalizationsDelegates` aus
`packages/ui` steht in `app.dart` neben den eigenen Delegates. `shadcn_flutter`
0.0.54 kennt nur Englisch, und ohne den Delegate bricht `ShadcnLocalizations.of`
unter `de` mit einem Null-Check ab; er lädt für jede fremde Sprache die
englischen Wörter der Bibliothek. Das Kontextmenü eines `HTextField` stürzt
unabhängig davon in jeder Sprache ab, weil ihm der
`KeyboardShortcutDisplayMapper` der Bibliothek fehlt (HUM-173).

### 4.37 Aus der Umsetzung der Spur offener Funde (HUM-160, 2026-09-19)

- **Die Zahl steht im `Decided`-Ereignis, und die Warteschlange zählt sie.** `FlowEvent::Decided` trägt `findings: DecidedFindings` mit `unresolved: Option<u32>` und `acknowledged: Vec<u32>` (`daemon/crates/core-types/src/event.rs`). Der Automat kennt nur, was sein Zustand weiß: Aus `Analyzed` gibt eine Regel oder die Durchreiche jeden Fund offen frei, eine Sperre trägt keine Zahl. Über einen gehaltenen Flow zählt die `HoldQueue`, denn nur dort kommen die Zahl der Funde beim Halten, die Bestätigung aus `Decide` und die bearbeitete Fassung zusammen, bevor `Decided` hinausgeht. `None` heißt „nichts ging hinaus oder niemand zählte" und ist nie eine geratene Null; auf dem Draht ist das Feld deshalb `optional uint32`.
- **Der zweite Scan läuft zweimal.** Die Warteschlange veröffentlicht `Decided`, bevor der Handler die bearbeitete Fassung prüft; die Zahl des zweiten Scans gehört aber in dieses Ereignis. `HoldQueue::counting_edits` hängt deshalb `edit::SecondScan` ein, das mit demselben Scanner und derselben Grenze durch `apply_edit` und `remaining_findings` geht wie der Handler, der danach die harte Sperre prüft. Die Naht ist der Trait `EditCount`, wie `DomainSink` ohne zweiten Adapter und kein Port; die Warteschlange kennt weiter keine Detektoren. Die Alternative, `Decided` einer bearbeiteten Freigabe erst im Handler zu veröffentlichen, hätte den Vertrag von `FlowPipeline::decide` („zurück in `Decided`") gebrochen.
- **`IPC_004` statt `IPC_002`.** Die Spezifikation nennt für einen Index außerhalb der Funde `IPC_002`. Der Code heißt „AllowEdited nur für genau einen Flow" und behauptete hier etwas Falsches; `IPC_004` („Decide-Anfrage ungültig") deckt jede unbrauchbare `Decide`-Anfrage (4.12). Ebenso `IPC_004`: `acknowledged_findings` mit `block` oder `allow_edited` (bei einer bearbeiteten Fassung zeigten die Indizes in die gehaltene, nicht in die, die hinausgeht; der Editor bestätigt erst mit HUM-161) und mit mehr als einer Flow-Id. Die statischen Fälle prüft `validate::decide_plan`, den Index die Warteschlange (`NotHeld::UnknownFinding`); in beiden Fällen wird nichts entschieden, und der Flow wartet weiter.
- **Nur die Pause bestätigt.** „Trotzdem senden" (Knopf und `S`) schickt über `InterceptDecision.sendAnyway` die Indizes aller offenen Funde, wie das Detail sie nennt (`FindingSet.indices`, der Platz in der Liste des Daemons). Das Halten der Freigabe sendet ohne Bestätigung; die History zählt dann jeden Fund als offen. Das ist die Aussage aus dem Kriterium: `1` über das Halten, `0` nach der Pause.
- **Aufzeichnung und Audit.** `flows.unresolved_findings` (`V9__unresolved_findings.sql`) führt die Zahl des letzten `Decided`; nimmt das System eine Freigabe zurück, wird sie wieder `NULL`. Ein bestätigter Fund bekommt `findings.resolved = 'acknowledged'`. `flow.decided` im Audit trägt `unresolved_findings` und `acknowledged` (die Zahl, nie die Indizes); `acknowledged` steht genau dann, wenn `unresolved_findings` steht.
- **Eine Zurücknahme ist eine zweite Entscheidung, auch im Audit.** Nimmt das System eine Freigabe zurück, bevor etwas hinausging, schreibt der Audit-Sink einen zweiten `flow.decided` (`block`, `decided_by = system`, ohne `unresolved_findings`) samt `flow.blocked_reason`, und `session.ended` zählt den Flow unter `blocked` statt unter der Freigabe. Jedes andere zweite `Decided` desselben Flows bleibt ungezählt. Aus der ersten Review-Runde; war kurz als HUM-175 notiert und ist hier erledigt.
- **Bestätigt wird nur, was beschrieben ist.** „Trotzdem senden" und `S` wirken erst, wenn das Detail jeden offenen Fund beschreibt (`FindingSet.complete`); bis dahin kennt die Oberfläche nur die Zahl, und ein Senden ohne Indizes schriebe das Gegenteil dessen, was der Mensch getan hat. Fragt eine Regel „für immer" vorher im Modal, reisen die Indizes im `BatchRequest` mit.
- **Der Fake zählt keine bearbeitete Fassung.** Er hat keine Detektoren; das Feld fehlt dort, wie im echten Daemon ohne `EditCount`.

### 4.38 Aus der Umsetzung der Ein-Klick-Installation (HUM-077, 2026-09-19)

Das meiste stand schon: die Units und `daemon install` aus HUM-044, HUM-070 und HUM-053, der Knopf in der Einrichtung aus HUM-044, die Zeile `daemon` des Doctors aus HUM-075. Gebaut wurde, was fehlte: `daemon uninstall`, die Erneuerung eines `AppImage` beim Start, der Neustart nach einem Wechsel der Binaries und der Befund der Kommandozeile in der Karte der Einrichtung.

| Spezifikation | Gebaut | Grund |
|---|---|---|
| `app/lib/features/setup/widgets/service_card.dart`, eine eigene Karte „Hintergrunddienst aktivieren" | die Zeile „Hintergrunddienst" mit `FixControl` aus HUM-044 | Steht schon so in 4.34: Der Knopf ruft `humanitl daemon install`, und das erkennt Paket, Archiv und `AppImage` selbst. Eine zweite Karte wäre eine zweite Entscheidung in der Oberfläche (ADR-018). |
| Fehler: `DAEMON_005` mit dem genauen `systemctl`-Befehl zum Kopieren | der Befund der Kommandozeile selbst, gelesen aus `humanitl --json daemon install`; die Kopierzeile ist sein Vorschlag | `DAEMON_005` heißt „fremde Unit". Welcher Schritt scheiterte, weiß nur die Kommandozeile (`DAEMON_008` mit `systemctl --user status humanitld.service`, `DAEMON_010` mit `loginctl enable-linger`, `DAEMON_005` mit dem `mv`). Vorher stand in der Karte `DAEMON_001` und als Grund der ganze Text von `stderr`, also die Ankündigung samt Unit. |
| `AppRun` vergleicht `current` mit der eigenen Fassung, kopiert, schreibt die Unit, `daemon-reload`, `restart humanitld.socket` | `AppRun` ruft `humanitl -q daemon install --refresh`; Vergleich, Kopie, Unit, Neustart stehen in Rust | Eine Stelle mit Tests statt einer zweiten in Shell. Neu gestartet wird `humanitld.service`: Ohne Paket gibt es keine Socket-Unit (4.34). |
| Erster Start des `AppImage` richtet die Unit ein | der erste Start zeigt die Einrichtung mit dem Knopf; `--refresh` erneuert nur, was schon eingerichtet ist | Eine Unit, die bei jeder Anmeldung einen Dienst startet, legt ein Programmstart nicht ungefragt an (`docs/INSTALL.md`: „jeder Mensch für sich, mit einem Befehl oder einem Klick"). Und wer `daemon uninstall` gerufen hat, bekäme den Dienst sonst vom nächsten Start still zurück. |
| Doctor-Zeile 6 nutzt `daemon status --json` | der Doctor fragt weiter selbst `GetInfo` über dieselbe Verbindung | `daemon status` tut nichts anderes; ein Kindprozess seiner selbst wäre ein zweiter Weg zur selben Antwort. Geändert hat sich der Vorschlag: Ohne erreichbaren Daemon trägt `DOCTOR_006` jetzt `InstallService` statt `humanitld`. |
| Versionsabgleich mit Karte „Dienst neu starten", Ausgabe als Fortschritt, Karte grün und nach 2 s weg | nicht gebaut | HUM-186. Die Zeile wird heute grün, sobald der Zwei-Sekunden-Takt den Dienst findet (HUM-044). |
| Nightly: frisches Debian, `.deb`, UI unter Xvfb, Klick | nicht gebaut | HUM-187. `packaging/deb/check-install.sh` prüft das Paket ohne systemd. |

**`daemon install` startet neu, wenn sich geändert hat, was `ExecStart` startet.** `enable --now` lässt einen laufenden Dienst in Ruhe. Zeigte `current` vorher auf eine andere Kopie oder wurde eine Unit mit Marke ersetzt, folgt `systemctl --user restart humanitld.service`; unter `--json` steht `restarted`. Scheitert der Neustart, zeigt `current` wieder auf die vorige Kopie, die Unit bekommt ihren alten Text, ein zweiter Neustart holt den alten Daemon zurück, und der Befund ist `DAEMON_008`. Den zweiten Neustart gibt es nur, wenn beides nachweislich zurück ist (`Staged::restore` liefert ein `Result`); sonst startete er die gescheiterte Kopie noch einmal (Review von Codex).

**Alte Kopien gehen erst nach dem Neustart** (Fallstrick der Spezifikation). Vorher ging die vorige Kopie gleich nach `enable --now`, während der Daemon noch aus ihr lief. Jetzt räumt `daemon install` sie und jede ältere Kopie mit einem Namen der Form `<version>.<nanos>-<pid>` erst weg, wenn der Dienst neu gestartet ist oder vorher keine Kopie bestand; ohne Aktivierung (`--no-start`, kein `systemctl`) bleibt sie liegen.

**`daemon install --refresh`.** Tut nur etwas aus einem `AppImage`, wenn die Unit mit Marke `ExecStart=~/.local/lib/humanitl/current/bin/humanitld` nennt (oder `current/humanitld`, wie vor HUM-165; die Unit bekommt dann den neuen Pfad) und `current` auf die Kopie einer anderen Fassung zeigt. Sonst Exit 0 und `action` `not_appimage`, `not_installed` oder `up_to_date`. Verträgt sich nicht mit `--print`, `--no-start` und `--bin-dir`.

**`daemon uninstall [--purge-binaries]`: erst abmelden, dann entfernen.** `systemctl --user disable --now` für `humanitld.service`, beim Paket `humanitld.socket humanitld.service`. Scheitert das, ist nichts entfernt, und `DAEMON_014` nennt genau diesen Aufruf. Danach gehen die Verweise der Aktivierung, die Unit mit Marke, ein Socket, an dem niemand lauscht, und mit `--purge-binaries` `current`, `current.tmp-*` und die eigenen Kopien unter `~/.local/lib/humanitl`. Eine Unit ohne Marke ergibt `DAEMON_005`, und nichts wird angefasst; die Units des Pakets werden abgemeldet und bleiben liegen. Antwortet nach dem Abmelden noch ein Daemon am Socket, entfernt `--purge-binaries` nichts und meldet `DAEMON_014` (Review von Codex). Der Code steht in `daemon/bin/humanitl/src/cmd/daemon/uninstall.rs`, einem Untermodul von `daemon.rs`, weil `daemon.rs` sonst fast 1900 Zeilen hätte.

Neu im Register: `DAEMON_014` (Deinstallation unvollständig).

**Aus dem Ersatz-Review (für Antigravity).** `daemon install` und `daemon uninstall --purge-binaries` sperren `~/.local/lib/humanitl` mit `flock` auf dem Verzeichnis selbst (`lock_lib`), von der Kopie bis zum Aufräumen, und das Aufräumen lässt stehen, worauf `current` in diesem Augenblick zeigt. Scheitert der Neustart auf eine Unit, die der Lauf erst angelegt hat, gehen Unit und die Verweise der Aktivierung, die dieser Lauf angelegt hat (`Enablement` vor dem Start), und statt eines zweiten Neustarts folgen `stop` und `reset-failed`. Der Satz im `DAEMON_008` entsteht aus dem Ergebnis des zweiten Neustarts. Wo die Kommandozeile die Units des Pakets sucht, bestimmt `HUMANITL_SYSTEM_UNIT_DIR` (Vorgabe `/usr/lib/systemd/user`, ein Unterstrich, also kein Konfigurationsschlüssel); die Testumgebung setzt es auf ein leeres Verzeichnis, damit ein installiertes Paket die Tests nicht umlenkt. Zwei `daemon install` nebeneinander sind nicht deterministisch getestet; gemessen ist nur, dass das Aufräumen das Ziel von `current` stehen lässt.

**Die Einrichtung ruft `humanitl --json daemon install`.** `installServiceArguments` trägt `--json`; angezeigt wird weiter `humanitl daemon install`. Steht auf `stdout` ein Befund (`code` und `why`), gibt `commandLineDiagnostic` ihn unverändert weiter; ein Vorschlag, den die Anwendung nicht ausführt, wird zu seinem `command` zum Kopieren. Steht dort keiner, bleibt der eigene Befund `DAEMON_001` mit `humanitl daemon install` zum Kopieren.

### 4.39 Aus der Umsetzung von „Ein Agent, den es nicht gibt" (HUM-137, 2026-09-19)

- **Nie gelaufen heißt: Der Shim sagt es auf seinem Berichtskanal.** Kommt `execvp` zurück, schreibt das Kind des Shims `EXEC fail errno=<n>` auf `HUMANITL_REPORT_FD` (`humanitl_sandbox::parse_exec_line`, `ReportSnapshot::exec_failed`) und endet mit `127`. Fälschen kann der Agent die Zeile nicht: Der Deskriptor trägt `FD_CLOEXEC`, ein gelungenes `exec` schließt ihn, und vor dem `exec` wartet das Kind an einem Tor (eine Pipe, deren Schreibseite nur der Eltern-Shim hält), das erst aufgeht, wenn der Eltern-Shim nach seiner eigenen Einrichtung auch seine Kopie des Berichts geschlossen hat. Ohne das Tor hielte der Eltern-Shim, der im PID-Namensraum des Agenten lebt, einen Schreiber, den der Agent über `/proc/<pid>/fd` öffnen könnte (Review von Codex). Seit HUM-138 behält der Eltern-Shim den Schreiber für die verweigerten Versuche des Agenten, und das Tor geht auf, sobald er nicht mehr „dumpable" ist (4.42). Mit dieser Zeile ist alles im Terminal Sache des Shims, auch eine Zeile, die ein Kommandoname mit Zeilenumbruch in zwei zerlegt. Der Text im Terminal entscheidet nie; bis zum Review von Codex galt eine Zeile, die mit `humanitl-shim: exec failed:` begann, als Zeile des Shims, und ein Agent, der sie nachdruckt, hätte sich einen falschen Befund ausgestellt. `Inner::report_exit` liest den Bericht nach dem Ende bis zum Schluss der Pipe (`SandboxHandle::report_after_exit`, höchstens `STATUS_DRAIN`), denn die Zeile kommt nach den fünf Prüfungen.
- **Ohne Bericht bleibt die Regel der Spezifikation, und jedes Byte zählt.** Exit-Code `127` oder `126` und kein einziges Byte Ausgabe, auch kein Leerraum, ergeben ebenfalls `AGENT_005`. Eine Shell, die an einem fehlenden Programm scheitert, hat ihre Meldung geschrieben; ein Agent mit `--version` seine Zeile. Kommt der Faden, der die Ausgabe liest, nicht zurück, gilt sie als geschrieben (`FirstOutput::unknown`).
- **`AGENT_005` ist `Error`, nicht `Blocking`.** Die Sandbox steht und ihre drei Garantien gelten; sie ist auch ohne Agenten eine gültige Sitzung. Ein blockierender Befund schaltete in der Oberfläche den Start ab (`SandboxStatus.blocking`), und das wäre eine Aussage über die Sandbox, die nicht stimmt. Der Befund geht vor dem Exit-Code als eigenes `SandboxEvent.diagnostic` hinaus und hängt in der Oberfläche an der Momentaufnahme von `running`; der Ring bleibt grün, weil er nur die drei Garantien liest.
- **Der `PATH` im Befund folgt der Regel der Umgebungstabelle (4.17).** `sandbox_path_of` liest denselben Wert wie `env_of` und zeigt ihn nur, wenn auch die Tabelle ihn zeigt; einen von Hand geschriebenen (`sandbox.env`, eigenes Profil) ersetzt `<withheld>`. `AGENT_004` aus der Vorprüfung (HUM-139) nennt den `PATH` dagegen ohne diese Prüfung; beide Befunde reden über dieselbe Zeile und sollten es auf dieselbe Weise tun.
- **Der Vorschlag fragt die Sandbox selbst.** `fix` ist `CopyCommand` mit `humanitl sandbox run -- /bin/sh -c 'command -v <kommando> || echo …'`, beide Ebenen mit `shell_quote` zitiert. Was eingehängt wird, entscheidet das Profil; den Pfad eines Programms auf dem Host vorzuschlagen, wäre die Aufgabe der Vorprüfung (HUM-129), nicht die eines Befunds über einen Lauf, der schon vorbei ist.
- **Der Test gegen den echten Daemon setzt `agent.command` auf ein Kommando, das es nirgends gibt.** `app/test/features/sandbox/daemon_live_test.dart` verließ sich bis dahin darauf, dass `opencode` in der Sandbox fehlt; auf einem Rechner, auf dem es unter `/usr/local/bin` liegt, wäre der Strom des Starts erst mit dem Agenten zu Ende gegangen.

### 4.40 Aus der Umsetzung von `audit.retention_days` (HUM-157, 2026-09-23)

**Entscheidung: löschen, nicht streichen.** Die Spezifikation stellt beides zur
Wahl. Gebaut ist das Löschen, aus drei Gründen: Das Log trägt Hosts im
Klartext und Sitzungen, für die dieselbe Speicherbegrenzung gilt wie für die
Aufzeichnung (`recorder.retention_days`); ohne Löschung wächst es ohne Grenze;
und ein Schnitt lässt sich so belegen, dass `verify` ihn von einem Bruch
unterscheidet, ohne die Aussage über die übrigen Records zu schwächen. Die
Vorgabe bleibt `0` (für immer), die Obergrenze 3650 wie bei der Aufzeichnung.
Solange `audit.retention_days` und `audit.max_bytes` (HUM-194, Nachtrag unten)
beide `0` sind, bleibt die Datei append-only wie bisher; sonst löscht der Lauf
den Anfang nach Alter oder Größe. Begründung und
Beweisumfang stehen in `docs/SECURITY.md` Abschnitt 8, „Aufbewahrung der Kette".

- **Der Beleg ist ein Record, kein Anker.** `audit.pruned` (`through_seq`,
  `through_hash`, `records`, `cutoff`) steht hinter dem Schnitt am Ende der
  Kette, versiegelt wie jeder Record und gleich danach verankert. Die Prüfung
  nimmt einen Anfang hinter Nummer 1 nur an, wenn ein solcher Record genau
  diesen Schnitt nennt; sonst `SeqGap` am ersten Record mit `records = 0`,
  derselbe Befund wie vor HUM-157. Ein Anker auf der Nummer des Schnitts muss
  den Hash nennen, den der erste Record als `prev` trägt
  (`AnchorMismatch`). Das Handle nimmt `audit.pruned` von außen nicht an, wie
  `audit.anchor`.
- **Umschreiben, nicht rotieren.** Der Rest geht in eine gesperrte Nebendatei
  mit dem festen Namen `audit.jsonl.prune`, die über `audit.jsonl` umbenannt
  wird; der Schreiber hängt danach an sie an. Ein Rest dieses Namens aus einem
  abgebrochenen Lauf wird vorher entfernt. Die Sperre steht vor dem Umbenennen,
  damit ein zweiter Daemon im Augenblick dazwischen `AUDIT_004` bekommt. Das
  Umbenennen ist der Punkt, ab dem es gilt: Scheitert danach das `fsync` des
  Verzeichnisses, gilt trotzdem die neue Datei, und bis ein späterer Anker das
  Verzeichnis synchronisieren kann, geht kein Anker in `audit_anchors`.
- **Reihenfolge: prüfen, belegen, schneiden.** Eine Kette, die nicht hält, wird
  nicht gekürzt (`AUDIT_001`, der Befund ist die Auskunft über die Kette; der
  Bereich `AUDIT` ist mit 009 voll, ein eigener Code hätte `AREAS` erweitern
  müssen). Der Beleg steht vor dem Schnitt auf der Platte; ein Absturz
  dazwischen lässt einen Beleg ohne Schnitt zurück, und das ist kein Bruch.
- **`audit_anchors` bleibt ganz.** Anker unter dem Schnitt prüft `verify` nicht
  mehr, weil ihre Records fehlen, und zählt sie nicht als Verankerung für das
  unverankerte Ende.
- **Prüfen über das gemeldete Ende hinaus.** `verify_until` liest weiter, bis es
  den Beleg eines gekürzten Anfangs gefunden hat: Ein Lauf kann zwischen dem
  Melden des Endes und dem Lesen die Datei ersetzt haben. Eine halbe Zeile
  hinter dem gemeldeten Ende ist dabei kein Bruch.
- **Warnung `pruned` auf der Leitung.** `AuditWarning.kind = "pruned"`, und
  `records` trägt die Nummer des letzten gelöschten Records; der Vertrag hat
  für Warnungen nur diese eine Zahl, und sein Kommentar folgt mit HUM-195.
  Kommandozeile: `pruned: records 1 to <n> deleted by audit.retention_days,
  unproven`; Oberfläche: `auditWarningPruned`.
- **Takt.** Der Lauf hängt am täglichen Aufräumen der Aufzeichnung
  (`purge_daily`), nach ihm, damit `recorder.retention_applied` schon in der
  Kette steht. Verdrahtung in `daemon/bin/humanitld/src/audit_retention.rs`,
  weil nur der Daemon Audit-Schreiber und Anker-Tabelle zugleich kennt.

**Nachtrag HUM-194 (2026-10-16): die Grenze in Bytes, `audit.max_bytes`.**
Vorgabe `0` (keine Grenze), sonst 2 MiB bis 1 TiB (`CONFIG_003` dazwischen
und darüber; 2 MiB ist `humanitl_audit::MIN_MAX_BYTES`, doppelt
`MAX_LINE_BYTES`, damit der neueste Record samt Beleg immer darunter passt),
Tier `expert`, im Projekt-Profil gesperrt wie die ganze Gruppe `audit`.

- **Derselbe Lauf.** `AuditRetention` reicht beide Grenzen als
  `humanitl_audit::PruneLimits` an `AuditHandle::prune_to`; `prune(before, …)`
  bleibt als Kurzform für die Zeit allein. Sind beide `0`, gibt es keinen Lauf.
  Eine Kette, die nicht hält, wird auch nach Größe nicht gekürzt (`AUDIT_001`,
  derselbe Befund, kein neuer Code).
- **Reihenfolge des Löschens.** Das Älteste zuerst, nur ganze Records, nur am
  Anfang (`find_byte_cut`). Zeit und Größe ergeben je einen Anfang; es gilt der
  weitere, belegt von einem einzigen `audit.pruned`.
- **Unter der Grenze heißt samt Beleg.** Der Schnitt hält Platz für
  `audit.pruned` und dessen Anker frei, berechnet mit den längsten Zahlen, die
  beide tragen können. Nach dem Lauf ist die Datei höchstens `audit.max_bytes`
  groß; `PruneOutcome::size` nennt die Größe, auch wenn nichts geschnitten
  wurde (`AuditHandle::prune_to` gibt `PruneOutcome { cut, size }` zurück).
- **Der neueste Record geht nie nach Größe.** Bis `MAX_LINE_BYTES` passt er
  samt Beleg unter jede zulässige Grenze. Das Anhängen begrenzt die Zeile aber
  nicht; ist er länger, bleiben er, `audit.pruned` und der Anker, das Log liegt
  darüber (`PruneOutcome::over`), und der Daemon schreibt eine Warnung ins
  Protokoll, mit Schnitt oder ohne. Eine Datei genau auf der Grenze ist nicht
  darüber und bleibt unberührt.
- **`audit.pruned` trägt die Grenzen des Laufs.** `cutoff` nur bei einer
  Grenze in der Zeit, `max_bytes` nur bei einer in Bytes. Ein Lauf nach Zeit
  allein schreibt denselben Record wie vor HUM-194; `verify` liest weiter nur
  `through_seq` und `through_hash`.
- **Fast volle Platte.** Das Umschreiben braucht kurz Platz für den Rest neben
  der alten Datei. Scheitert es, geht die Nebendatei wieder, das Log bleibt mit
  seinem `audit.pruned` stehen (`AUDIT_006`), und der nächste Lauf schneidet
  erneut.
- **Takt.** Die Grenze wirkt beim Start und dann täglich, nicht bei jedem
  Record; dazwischen wächst die Datei.

### 4.42 Aus der Umsetzung der verweigerten Versuche (HUM-138, 2026-09-23)

- **Entscheidung (ADR-Teil des Issues): `SECCOMP_RET_USER_NOTIF` für die Socket-Sperre, zusammengefasst im Shim.** Die Spezifikation stellte zwei Wege gegeneinander: Rückfrage je Aufruf oder ein Zähler im Shim. Der zweite Weg allein geht nicht: Ein Filter, der `EPERM` selbst antwortet, sagt niemandem etwas, und `SECCOMP_RET_LOG` landet im Audit-Log des Kernels, das die Sandbox nicht liest; `SECCOMP_RET_TRACE` bräuchte `ptrace`. Gebaut ist deshalb die Verbindung beider: Nur die beiden Verweigerungen der Socket-Sperre im Präludium (`Gate::Reported`) antworten `USER_NOTIF`, alles andere im Programm bleibt beim Kernel (x32, Sperrliste, Architektur). Der Elternprozess des Shims hält den Zuhörer, zählt in einer `Tally` je Paar aus Familie und Typ und antwortet `EPERM`; er antwortet nie „weiter". Erlaubte Aufrufe berührt der Zuhörer nicht. Gemessen: rund 5 bis 30 µs je verweigertem Aufruf.
- **Der Zuhörer reist über ein `SOCK_SEQPACKET`-Paar aus dem Kind in den Elternprozess** (`SCM_RIGHTS`), das vor dem `fork` entsteht. Auf demselben Paar sagt das Kind nach seinen `families`-Proben „jetzt kommt der Agent" (`X`); erst danach wird gezählt. Die Prüfung liegt hinter dem Empfang jeder Meldung, und der erste Aufruf des Agenten folgt auf das Senden des Zeichens, also kann kein Aufruf des Agenten als Probe durchgehen. Das Kind lädt den Filter mit Zuhörer **ohne** `TSYNC` (vor Linux 5.7 schließen sich beide aus, und das Kind hat nach dem `fork` einen Thread); die Beschreibung des Shims in 3.1 („TSYNC") gilt für den Rückfall und den Brückenfilter weiter.
- **Rückfall statt Abbruch.** Verweigert der Kernel den Zuhörer (`EBUSY`, wenn schon ein Filter weiter oben einen hat, oder eine Struktur, die größer ist als die dieses Binaries), lädt das Kind denselben Filter mit `Gate::Silent` und sagt es über das Paar; der Elternprozess schreibt `REFUSALS off errno<N>`, der Wirt macht daraus `SANDBOX_019` (Warning). Verweigert wird in beiden Fällen dasselbe.
- **Berichtszeilen neben den `CHECK`-Zeilen:** `REFUSALS on`, `REFUSALS off <grund>`, `REFUSED socket <familie> <typ> <family|type|overflow> <anzahl> <erste-ms> <letzte-ms>`. Jede `REFUSED`-Zeile trägt den laufenden Stand; der Wirt (`humanitl_sandbox::refusals`) behält je Paar das Größte, prüft jedes Feld und nimmt höchstens 17 Paare (16 plus Sammelposten `* *`). Der Shim schreibt höchstens alle zwei Sekunden und einmal nach dem Ende des Agenten; deshalb hält der Elternprozess seine Schreibseite des Berichts jetzt, bis der Agent gegangen ist.
- **Der Elternprozess des Shims ist nicht „dumpable"** (`PR_SET_DUMPABLE` 0 nach dem `fork`). Er hält den Zuhörer und die Schreibseite des Berichts; `/proc/<pid>/fd`, `/proc/<pid>/mem` und `pidfd_getfd(2)` bleiben dem Agenten damit verschlossen, auch bei `kernel.yama.ptrace_scope = 0`. `docs/THREAT-MODEL.md` K-04 ist nachgezogen. Das ersetzt das Argument von 4.39 (HUM-137), der Eltern-Shim halte beim Start des Agenten keinen Schreiber mehr: Er hält ihn, und das Tor vor dem `exec` geht auf, sobald er nicht mehr „dumpable" ist und seinen Filter trägt, nicht mehr, wenn er den Bericht schließt. Das `socketpair` entsteht nach dem `close_inherited` in `launch`, unmittelbar vor dem `fork`; das Kind behält sein Ende in seinem eigenen `close_inherited`.
- **Kein eigener Zuhörer für den Agenten** (Review zu HUM-138, blockierend). Beide Gates beantworten `seccomp()` mit `SECCOMP_FILTER_FLAG_NEW_LISTENER` in `arg1` mit `EPERM` (Präludium, Zeile in der Regeltabelle). Ohne diese Zeile hätte der Agent, sobald der Zuhörer des Elternprozesses zu ist, einen neueren Filter mit eigenem Zuhörer laden und seine verweigerten Sockets selbst mit „weiter" beantworten können; `has_duplicate_listener` greift nur, solange ein Zuhörer lebt. Zweite Lage: `refusals::serve` kehrt nie zurück, auch nicht nach Fehlern von `RECV`, die der Agent auslösen kann (Threads in `socket()` parken und beenden, `ENOENT`); nach hundert Fehlern in Folge wartet es 10 ms je Versuch. Belegt von `a_dropped_listener_does_not_free_the_agent_to_take_one` und ESC-1 `seccomp_no_own_listener`.
- **Der Kanal steht in `channel.rs`**, getrennt vom Zählen in `refusals.rs`.
- **Proto 1.14:** `SandboxEvent.refusals` (Feld 9, der ganze Stand je Nachricht) und `SandboxEvent.Status.refusals` (Feld 14, für einen Client, der den Start nicht begleitet hat), mit `RefusalReporting` und `RefusalReason`. Der Dienst reicht den Stand aus einem eigenen Faden (`Inner::forward_refusals`) in den Strom des Starts und wartet vor dem Exit-Code höchstens drei Sekunden auf den letzten.
- **Nicht gemeldet und bewusst so:** ein `connect()`, der an der leeren Routing-Tabelle scheitert (Garantie 1 steht als Zustand daneben), die Aufrufe der Sperrliste und die x32-Aufrufe, und die Versuche eines Agenten, der vor ihnen einen eigenen Filter lädt, der selbst `EPERM` antwortet (der Kernel nimmt die strengere Antwort, der Zuhörer hört nichts). Die Sichtbarkeit ist ein Bericht und trägt keine der drei Garantien.
- **Code:** `SANDBOX_019` ist die dritte der freien Nummern 017 bis 019 (`backlog/sprint-3.md`, Nachtrag vom 2026-09-12); 017 und 018 bleiben für Watchdog und Cache.

### 4.43 Aus der Umsetzung der harten Sperre mit Halten (HUM-159, 2026-09-24)

Löst den ersten Punkt von 4.33 ab („Die harte Sperre bleibt eine sofortige Sperre").

- **Halten statt blocken.** Unter `hold.hard_block_checksum_secrets` setzt `FlowHandler::analyze` den Befund `HOLD_004` aus `findings::check_allow` als `Flow::send_refusal` an den Flow und veröffentlicht ihn als `FlowEvent::Diagnostic` mit Flusskennung, vor dem `Held`. Der Flow geht dann in die Pipeline wie jeder andere.
- **Jeder Weg hinaus prüft den Befund am Flow.** `RulesPipeline` macht aus einer Regel `allow` und aus der Durchreiche zum Sprachmodell `findings::hard_block_decision()` (`Block { Secret }`, Quelle `System`, Satz `findings::HARD_BLOCK_NOTE` an den Agenten); `PassthroughPipeline` ebenso. `HoldQueue::decide_acknowledging`, die eine Tür für jede Entscheidung über einen gehaltenen Flow, weist ein `Allow` mit `NotHeld::SendRefused { id, refusal }` zurück, gleich welche Herkunft und welche Bestätigung, und der Flow wartet weiter. Der Befund liegt dafür in `Pending` und nicht in der Registry: Die Registry darf einen Datensatz vergessen, und eine Prüfung, die dann nichts fände, ließe das Geheimnis hinaus. Als zweite Linie leitet `FlowHandler::carry_out` ein `Allow` mit gesetztem Befund nie weiter (`revise_to_hard_block`). `AllowEdited` kommt durch und wird wie bisher ein zweites Mal gescannt.
- **`decide_one` fragt die Warteschlange, nicht die Registry.** Die Spezifikation nannte `check_allow` mit den Funden aus der Registry. Gebaut ist die Prüfung in der Warteschlange, mit dem Befund, den der Handler mit dem Schalter dieses Flows gebaut hat: Die gRPC-Schicht kennt so weder Konfiguration noch Funde, die Sammelanfrage geht durch dieselbe Tür, und ein vergessener Datensatz öffnet nichts. `not_held` meldet `SendRefused` als den Befund selbst; `grpc_code` ordnet `HOLD_004` `FailedPrecondition` zu.
- **Die Ansage am Flow, in der Zeile und im Strom.** Die Oberfläche liest den Schalter nicht (ADR-018). `FlowRecord.send_refusal` trägt den Befund, `FlowSummary.send_refusal` (Feld 30, `PROTO_MINOR` 16) bringt ihn in jede Zeile eines Flows der laufenden Sitzung: aus der Registry in `record_to_summary`, und in `recorded_page` als Auflage auf die Zeile der Aufzeichnung wie `findings_truncated`, denn die Tabelle `flows` führt die Spalte nicht. Ein Client, der nach der Ansage startet, sieht die Sperre damit beim Nachladen über `ListFlows`. Dazu faltet die Oberfläche `HOLD_004` mit Flusskennung aus dem Strom und die Antwort auf ein zurückgewiesenes `Allow` in `Flow.sendRefusal`.
- **Gruppen.** Über eine Auswahl bleiben gesperrte Anfragen stehen, statt den Batch abzubrechen (`InterceptDecision._unlocked` in `allowMany`, `askAllowAll` und `confirmBatch`); das Modal nennt ihre Zahl (`BatchRequest.locked`, `interceptBatchLocked`) und wird dafür immer gezeigt. Ist jede Anfrage der Auswahl gesperrt, steht die Freigabe als „Cannot send" da.
- **Ohne Frist.** Bei `ask_mode = none` oder `hold.timeout_secs = 0` blockt `AskPipeline` einen gesperrten Flow sofort mit `hard_block_decision()`, damit Agent und Audit `secret` lesen und nicht `timeout`.
- **Oberfläche.** Die Freigabe heißt dann „Cannot send" / „Senden nicht möglich" (`interceptSendRefused`), ist abgeschaltet und trägt den Satz des Daemons als `HoverLabel` und Semantik-Tooltip; `InterceptDecision.allow` kehrt für einen solchen Flow ohne Wirkung zurück, also tun `Enter`, `A` und `S` nichts. `FindingsPause.onSendAnyway` ist nullbar und lässt „Send anyway" weg. Der Fake weist ein `Allow` mit `HOLD_004` zurück, wenn der Flow eine Ansage trägt oder sein Schalter `hardBlockChecksumSecrets` steht und das Detail einen prüfsummen-bestätigten Fund der vier Arten nennt.
- **Satz von `HOLD_004`.** „…, so it cannot leave this machine unchanged; nothing was sent" statt „so it was blocked": Der Satz steht jetzt auch an einer gehaltenen Anfrage, die noch nicht geblockt ist.

### 4.44 Aus der Umsetzung des Einstellungsformulars mit Modell und Zugangsschlüssel (HUM-069 mit HUM-140, 2026-10-06)

Gebaut im Umfang der zweiten Umfangsentscheidung vom 2026-09-18 (Kopf von `backlog/sprint-4.md`).

- **Ein Blatt, kein Abschnitt der Leiste.** Das Formular ist ein `HSheet` von rechts (`features/settings/settings_sheet.dart`), geöffnet mit `Ctrl+,` (`SettingsIntent`) und dem Palettenbefehl `open-settings`. Ein siebter Abschnitt der Leiste hätte die Zusage von `Section.setup` als letztem Eintrag gebrochen (`queue_pane.dart` rechnet damit) und jedes Golden der Shell geändert, an dem HUM-173 parallel arbeitet. Das Zahnrad in der Statusleiste aus der Spezifikation fehlt aus demselben Grund (Goldens); es ist ein offener Punkt.
- **`SetConfig` nimmt die acht Schlüssel des Formulars** (`config_rpc::FORM_KEYS`: `hold.timeout_secs`, `hold.ask_mode`, `ui.language`, `ui.theme`, `ui.notifications`, `sandbox.work_dir`, `llm.endpoint`, `llm.models`) und weiter die CA-Variable unter `sandbox.env`; alles andere bleibt `CONFIG_014`. Der Wert kommt als Text wie bei `humanitl config set KEY VALUE` (`-` entfernt den Schlüssel). Lesen und Prüfen nach dem Schema stehen jetzt in `humanitl_config::value` (`parse_value`, `check_value`, `to_toml`, `default_fix`, `scalar`) und nicht mehr in der Kommandozeile; beide Wege lesen denselben Text gleich. Die Gegenprobe des Daemons lädt die Nebendatei mit allen Ebenen und schreibt, wenn sie lädt oder wenn derselbe Befund schon vorher stand und den Schlüssel nicht nennt. Die feinere Zählung von 4.31 bleibt der Kommandozeile vorbehalten; für acht Schlüssel mit festen Typen genügt der erste Befund.
- **`GetConfig` antwortet** (bis HUM-069 `UNIMPLEMENTED`), frisch aus den Dateien wie der nächste Start sie lädt. `ConfigSnapshot.values_json` trägt die Werte als JSON, weil die Oberfläche keinen TOML-Leser hat, `config_path` die Datei für „Öffnen". Gelesen wird in `configProvider` (`core/ipc/config_providers.dart`), neu bei jeder Rückkehr der Verbindung. Daraus starten `themeModeProvider` (`ui.theme`), `notificationsEnabled` (`ui.notifications`) und `languageProvider` (`ui.language`, nur wenn die Herkunft nicht `default` ist); die beiden ersten Zeilen des Leser-Registers stehen damit auf `effective`. Was HUM-172 darüber hinaus will (Palettenwahl schreiben, erster Start schreibt die Sprache des Desktops), bleibt dort.
- **Eine Änderung wirkt nach dem Neustart des Daemons**, und das Formular sagt es oben. Die drei Schlüssel unter `ui.*` liest die Oberfläche sofort wieder, weil `configProvider` nach jedem Schreiben neu fragt.
- **`llm.models` aus dem Formular**: Das gewählte Modell wird der erste Eintrag, die übrigen bleiben dahinter stehen. Der erste Eintrag ist das voreingestellte Modell des Agenten (`render_config`).
- **Der Zugangsschlüssel hat eine eigene RPC `LlmKey`** (`Status`, `Set`, `Remove`; `Remove` und nicht `Clear`, weil der Dart-Generator ein Feld `clear` in `clear_3` umbenennt). Keine Antwort trägt den Schlüssel. CLI: `humanitl llm key status|set|remove`, `set` liest von `stdin`.
- **Kein Keyring-Crate.** Der Secret Service wird mit `secret-tool` aus `libsecret-tools` angesprochen (`humanitl_config::secret::KeyStore`), Schlüssel über `stdin` und `stdout`, Frist 20 s. Ein Crate wie `keyring` hätte `zbus` oder `libdbus` mit Kryptographie in den Baum gezogen, um dasselbe zu tun, was das Werkzeug der Bibliothek selbst tut. Rückfall: `$XDG_DATA_HOME/humanitl/keys/llm.key`, `0600` in `0700`, gemeldet als `CONFIG_019`. Der Verweis heißt `secret-service:humanitl/<name>` oder `file:<name>`, Name `[a-z0-9_-]{1,32}`, geprüft in `validate.rs`. Tests sprechen nie mit dem Schlüsselbund des Menschen: Sie setzen eine Attrappe von `secret-tool` ein, die in ein Testverzeichnis schreibt. Das Paket führt `Recommends: libsecret-tools` (`packaging/deb/control.in`).
- **macOS: `/usr/bin/security` statt Keychain-Crate (HUM-349).** Verweis `keychain:humanitl/<name>`, Dienst `humanitl`, Konto der Schlüsselname. Hinein über `security -i` auf `stdin`, nie mit `-w` in `argv`, danach Zurücklesen und Vergleich, weil der Ausgang von `security -i` nichts beweist; heraus mit `find-generic-password -w` über `stdout`. Nur druckbares ASCII und Zeilen bis 4000 Bytes, alles andere bleibt in der Datei (`CONFIG_019`). Die Auswahl fällt zur Laufzeit in `KeyStore::for_paths`, `with_secret_tool`/`with_keychain_tool` wählen in Tests auf beiden Systemen. Auf dem Draht bleibt `LLM_KEY_STORE_SECRET_SERVICE` der Wert für „Schlüsselbund des Systems"; den Unterschied trägt `key_ref`.
- **Abweichung von HUM-140: Datei statt Umgebungsvariable.** Die Spezifikation sagt „als Umgebungsvariable in die Sandbox, nicht in `argv`". Beides zugleich geht mit `bwrap` nicht: Die Umgebung des Agenten setzt `--setenv NAME WERT`, und das ist `argv` von `bwrap`. Gebaut ist eine Datei `/etc/humanitl/opencode/llm-api-key` aus einem memfd (`SandboxFile::secret`, `--ro-bind-data`), auf die `opencode.json` mit `{file:…}` als `options.apiKey` verweist. Ein Plan bekommt die Datei leer (`AgentKey::Withheld`) und liest kein Geheimnis. Fehlt der Schlüssel beim Start, bricht der Start mit `LLM_009` ab.
- **Maskiert, und kein Fund nur an seinem Ziel.** `humanitl_core::SecretMasks` ist eine geteilte Liste: Die Aufzeichnung ersetzt jedes bekannte Geheimnis in Kopfzeilen und im Pfad samt Query durch `••••` (Rümpfe nicht, ihre Prüfsumme ist die Adresse des Blobs). `SecretMasks::add_for(secret, authority)` merkt sich dazu das Ziel `host:port`, und `Tier1Scanner::with_masks` lässt einen Fund mit genau diesem Wert nur fallen, wenn er in der Kopfzeile `authorization` einer Anfrage an genau dieses Ziel steht (`SecretMasks::expected_at`); sonst stünde an jeder Anfrage an das Modell `LLM_005` (der Detektor `authorization-bearer` findet ihn). Anderswo ist derselbe Wert ein Fund, auch ohne bekanntes Format: `Tier1Scanner::with_masks` hängt den Detektor `known-secret` ein, der jeden bekannten Wert ab 8 Zeichen wörtlich und in URL-Kodierung (`SecretMasks::find_in`) in Kopfzeilen, Query und Rumpf sucht und als `api_key:llm` der Stufe `checksum` meldet; er hängt auch bei `findings.enabled = false`. `SecretMasks::add` ohne Ziel nimmt aus keinem Fund etwas heraus. `ApiKey::new` lehnt Schlüssel unter 16 Zeichen ab (`CONFIG_020`, `MIN_KEY_CHARS`). Das Ziel kommt aus `LlmConfig::endpoint_authority` (über `HostName::parse`), der einen Quelle auch für die Statuszeile des Meta-Endpunkts. Der Start trägt den Schlüssel mit Host und Port von `llm.endpoint` ein, bevor der Agent ihn sieht.
- **Die Probe** schickt `ProbeLlmRequest.api_key` (eben eingetippt, nur für diese Probe) an den genannten Endpunkt und den hinterlegten Schlüssel (`use_stored_key`) nur an die Herkunft von `llm.endpoint`. Die Kopfzeile ist für `hyper` empfindlich markiert. `LLM_002` schlägt jetzt `humanitl llm key set` vor.
- **Codes:** `LLM_009` (Schlüssel nicht verfügbar), `CONFIG_019` (Rückfall auf die Datei, Warnung), `CONFIG_020` (nicht gespeichert, auch eine `LlmKey`-Anfrage ohne Operation). Der Bereich `CONFIG` war mit 019 voll; `AREAS` reicht dafür jetzt bis 029 (4.6: wer einen Bereich braucht, trägt ihn dort ein). `CONFIG_014` und `LLM_002` haben ihren Text an den neuen Stand angepasst.
- **Maskiertes Eingabefeld.** `HTextField` kennt keinen verdeckten Modus, und `packages/ui` gehörte während dieses Issues HUM-173. `SecretField` steht deshalb im Feature auf Flutters `EditableText` mit `obscureText` und derselben Fläche; ein verdeckter Modus von `HTextField` ist ein offener Punkt.
- **Proto 1.17**, auf beiden Seiten nachgezogen.
- **Verschoben, wie entschieden** (BACKLOG.md Abschnitt 9, Punkt 17): Formular aus dem Schema, Suche, Stufen, Herkunft, Zurücksetzen je Feld, `ConfigChanged` und Dateiüberwachung, Audit je Änderung, Ladebefunde im Formular.

### 4.45 Aus der Umsetzung des Vertrauens in die Zertifikatsablage (HUM-257, 2026-10-20)

- **Vertrauensanker zum Ziel** kommen aus `humanitl_proxy::TrustAnchors`: per Vorgabe die Zertifikatsablage des Systems über `rustls-native-certs`, Rückfall `webpki-roots`, wenn sie keine brauchbare Wurzel liefert; mit `tls.trust_system_store = false` nur `webpki-roots`. Gelesen wird einmal je Prozess (`TrustAnchors::configured`), die Startzeile heißt `upstream trust anchors loaded` mit den Feldern `anchors`, `source` (`system_store`, `webpki_roots_fallback`, `webpki_roots`) und `skipped`.
- **`ClientTls::new(&TrustAnchors, extra_roots, h2)`** für Tests, **`ClientTls::configured(trust_system_store, extra_roots, h2)`** für den Daemon und `humanitl-ipc`. Tests nehmen `TrustAnchors::bundled()`, damit die Ablage der Maschine nichts an ihrem Ergebnis ändert.
- **`Upstream::forward` und `forward_to` liefern `ForwardError`** (`error: UpstreamError`, `untrusted_issuer: Option<TrustSource>`). Nur `CertificateError::UnknownIssuer` setzt `untrusted_issuer`. Die Probe macht daraus `LLM_001`, der Handler `PROXY_003` am Fluss; das `why` nennt die unbekannte Stelle, der Fix ist `sudo update-ca-certificates` oder bei ausgeschaltetem Schlüssel `ChangeSetting tls.trust_system_store = true`. Die `502` an den Agenten bleibt `reason: upstream_tls`.
- **Neue Gruppe `tls`** im Schema, `x-project-scope = denied`, Stufe `advanced`. `tls.trust_system_store` ist der neunte Schlüssel von `config_rpc::FORM_KEYS` (Ergänzung zu 4.44) und steht im Formular als Schalter in der Gruppe „Verbindungen".

### 4.46 Aus der Umsetzung des Updates ohne Befehl (HUM-284, 2026-10-23)

- **Maintainer-Skripte.** `postinst` und `postrm` entstehen aus `packaging/deb/postinst.in` und `postrm.in`; `packaging/deb/maintscripts.sh` setzt an die Stelle der Zeile `#HUMANITL_USERS#` den gemeinsamen Teil `maintscript-users.sh`, so wie debhelper `#DEBHELPER#` ersetzt (debhelper selbst baut das Paket nicht). `postinst configure` lädt in jeder laufenden Nutzerinstanz neu und startet den Daemon ohne Sitzung neu, `postrm remove|purge` lädt nur neu, `postrm upgrade` tut nichts. Ein `prerm` gibt es nicht: Vor dem Entfernen liegen die Units noch da, ein `daemon-reload` dort änderte nichts.
- **Wer eine Nutzerinstanz hat:** `loginctl list-users`, dann `systemctl is-active user@UID.service`; nicht ohne `/run/systemd/system`, nicht in einem chroot (`systemd-detect-virt --chroot`), und kein Neustart, wenn `policy-rc.d humanitld restart` 101 sagt. Ausgeführt wird als dieser Mensch mit `timeout -k 5 60 setsid setpriv --reuid --regid --init-groups env -i …`: Der `timeout` des root steht außerhalb von `setpriv`, der Mensch kann ihn weder anhalten noch beenden; `setsid` trennt vom Terminal des root, stdin ist `/dev/null`, stdout und stderr gehen in eine Datei aus `mktemp`, nie in eine Pipe, die ein Kind im Hintergrund offen halten könnte. Umgebung: `HOME`, `USER`, `LOGNAME`, `PATH=/usr/bin:/bin`, `XDG_RUNTIME_DIR=/run/user/UID`, `DBUS_SESSION_BUS_ADDRESS`. `systemctl` steht nie am Anfang einer Zeile (`humanitl_user_systemctl`), weil lintian das als `maintainer-script-calls-systemctl` liest.
- **Atomar statt Prüfen-dann-Neustarten.** Neue Operation `SandboxRequest.retire_if_idle` mit der Antwort `SandboxEvent.retire` (Vertrag 1.19): `SandboxService::retire_if_idle` prüft Anspruch und Handle und schiebt den Riegel unter dem Schloss `pending` vor, unter dem `claim_start` den Anspruch nimmt; danach endet der Daemon über `SandboxService::retired` mit dem gewöhnlichen Abschied (Grund `retired`). Die Kommandozeile fragt mit `humanitl daemon retire-if-idle` (`outcome`: `retired`, `busy`, `unsupported`, `none`, `unknown`, ohne einen Daemon hinter dem Socket zu wecken); nur nach `retired` folgt `systemctl --user restart humanitld.service`. Dazu meldet `Sandbox(Status)` während eines Starts mit Anspruch und ohne Handle `starting` statt `stopped`. Ein Daemon vor 1.19 (0.0.6) kennt die Operation nicht und liest sie als `status`; für ihn bleibt `humanitl daemon status` (Feld `agent_session`) mit `try-restart`. Weil dieser alte Daemon während eines ganzen Starts `stopped` meldet, ist das Fenster der ganze Start und nicht nur die Zeit zwischen Frage und Neustart; das gilt nur bei genau diesem Update. Die Zwischendateien legt `postinst` mit `mktemp -p /run` an, nicht im `TMPDIR` (mit `sudo -E` käme der eines Menschen herein), und räumt sie mit `trap … EXIT` auch nach einem Abbruch weg. `retire-if-idle` sagt `none` nur, wenn Token oder Socket fehlen; jeder andere Fehler beim Verbinden ist `unknown`. Die App startet bei `none` nicht neu (sie ist ja verbunden) und ohne Kommandozeile neben sich ab Minor 19 auch nicht, sondern sagt, welcher Befehl fehlt.
- **Abweichung: die Marke ist das ersetzte Programm, keine Datei.** Die Spezifikation sagt „set a marker". `dpkg` ersetzt `humanitld` durch Umbenennen, danach zeigt `/proc/self/exe` des laufenden Daemons auf `… (deleted)`, und unter dem Pfad liegt eine andere Datei (anderes Gerät oder anderer Inode). Der Wächter (`daemon/bin/humanitld/src/replaced.rs`, alle zehn Sekunden, nur mit einem von systemd übergebenen Socket) ruft dann `retire_if_idle`. Fehlt die Datei unter dem Pfad (`apt remove`), ist nichts ersetzt, und der Daemon bleibt. Eine Datei als Marke hätte einen zweiten Schreiber im Laufzeitverzeichnis gebraucht und wäre bei jedem Weg ohne `postinst` ausgeblieben.
- **Grenze:** Erst ein Daemon, der diese Fassung schon hat, endet nach der Sitzung von selbst. Beim Update von 0.0.6 mit laufender Sitzung bleibt der alte Daemon, bis jemand den Knopf „Restart daemon" der Statusleiste drückt oder `systemctl --user restart humanitld` tippt. Ein Ende-zu-Ende-Test mit laufender Sitzung (AK 2) fehlt noch; Folgeaufgabe.
- **Knopf in der App.** `features/shell/daemon_restart.dart`, ohne Shell, über `daemonRestartRunnerProvider` und `daemonCliProvider` (Tests ersetzen beide): `systemctl --user daemon-reload`, dann ab Minor 19 `humanitl --json daemon retire-if-idle` und nur nach `retired` (oder `none`) `systemctl --user restart humanitld.service`; vor Minor 19 fragt die App `Sandbox(Status)` selbst und startet nur bei einer Momentaufnahme ohne Sitzung neu. Er ruht, solange `agentSessionHolds` wahr ist (dieselbe Regel wie `AgentSession::of`, unbekannt zählt als Sitzung), und nach `busy`, bis eine frische Momentaufnahme kommt; bringt die Auffrischung keine, bleibt er aus.
- **CI:** `packaging/deb/check-upgrade.sh` im Job `e2e-m4-package` installiert v0.0.6 (Prüfsumme fest im Skript), startet über `linger` die Nutzerinstanz, dann das Paket aus Schritt 13 darüber und verlangt ohne weiteren Befehl `daemon_version` und `humanitl doctor` mit der neuen Fassung sowie `NeedDaemonReload=no`. `packaging/deb/maintscripts-test.sh` (in `make deps-lint`) prüft die Skripte gegen Attrappen und mit `shellcheck`.

### 4.47 Aus der Umsetzung der gespeicherten Modellserver (HUM-289, 2026-10-23)

- **Form in `config.toml`.** `[llm.servers.<name>]` mit `endpoint`, `models` und `api_key_ref`, dazu `llm.active = "<name>"`. Ein Eintrag trägt `models` (Liste, das voreingestellte zuerst) und nicht `model`: Er ist genau die Ansicht der flachen Schlüssel `llm.endpoint`, `llm.models` und `llm.api_key_ref`, und `llm.models` war schon eine Liste (4.44). `llm.servers` ist im Schema eine freie Tabelle mit Struktur-Werten (`LlmServer`); beim Mischen ist sie ein einziges Blatt wie `sandbox.env`. Das Register der Leser zieht seine Grenze dafür neu: `a_server_entry_carries_only_fields_that_have_a_flat_twin` verlangt, dass ein Eintrag nur Felder trägt, die unter `llm` ein eigenes, registriertes Blatt haben. Ein Name hat dieselbe Form wie der Name eines Schlüssels (`[a-z0-9_-]{1,32}`), weil ein neuer Server seinen Schlüssel unter seinem Namen ablegt; ein ungültiger Name aus der Datei bricht das Laden ab (`CONFIG_003`) wie ein ungültiger Verweis.
- **Die flachen Schlüssel sind die Ansicht des aktiven Servers, an einer Stelle.** `humanitl_config::servers::project` setzt nach dem Mischen aller Ebenen die drei Werte des Eintrags, den `llm.active` nennt, an die Stelle der flachen. Ein flacher Schlüssel aus einer höheren Ebene als `llm.active` (Umgebung, Kommandozeile) bleibt stehen, ein beiseitegelegter (HUM-283) zählt dabei als gesetzt, damit unter ihm kein Endpunkt durchscheint. Weil die Projektion in `load` liegt, folgen Start des Agenten (Schlüssel als Datei, Maske am Ziel), mitgelieferte Regel der Durchreiche, Probe und `GetConfig` dem aktiven Server ohne eigenes Wissen. Umgekehrt schreibt jeder Schreiber eines flachen Schlüssels (`SetConfig`, `config set`, `LlmKey` ohne Namen) den aktiven Eintrag mit (`servers::mirror_of`, in `edit::set_value`); ohne Einträge bleibt alles wie vor HUM-289.
- **Übernahme ohne Verlust.** Eine Datei mit flachen Werten und ohne Einträge zeigt `LlmServers(List)` als Server `default` (`implicit = true`) und schreibt nichts. Der erste schreibende Auftrag legt `[llm.servers.default]` mit genau den flachen Werten an, den Verweis eingeschlossen: `default` zeigt danach weiter auf `secret-service:humanitl/llm`, kein Schlüssel wird gelesen oder neu geschrieben.
- **Mehrere Werte in einem Zug.** `edit::edit_with` liest `config.toml` unter Mutex und `flock`, lässt einen Plan aus der alten Tabelle die Änderungen bestimmen und schreibt sie mit derselben Gegenprobe wie `set_value`; `set_value` ist jetzt ein Plan mit einer Änderung (und ihrem Spiegel). Aktivieren setzt so `llm.active` und die drei flachen Schlüssel zusammen, nie den Schlüssel des einen Servers neben dem Endpunkt des anderen. `edit::apply_edits` rechnet dieselben Änderungen ohne Datei; der Fake hält seine Server damit im Speicher.
- **Schlüssel je Server.** `LlmKeyRequest.server` nennt den Server; ohne Namen gilt der aktive, ohne Einträge `llm.api_key_ref` wie bisher. Ein Server ohne eigenen Verweis bekommt beim Setzen `secret-service:humanitl/<name>` (Rückfall `file:<name>`, `KeyStore::store_named`); einer mit Verweis behält dessen Namen. Benutzt ein anderer Server den Namen schon, wird es der erste freie mit `-2`, `-3` (`servers::key_name_for`), zwei Server teilen sich so nie einen Eintrag. Umbenennen lässt den Verweis stehen: Der Eintrag im Schlüsselbund behält seinen Namen, und kein Schlüssel muss dafür gelesen werden.
- **Nur die Herkunft des eigenen Servers bekommt einen Schlüssel.** `IpcServer::probe_key` schickt ohne `ProbeLlmRequest.server` den Schlüssel des aktiven Servers nur an dessen Herkunft (wie bisher an die von `llm.endpoint`), mit `server` den Schlüssel dieses Eintrags nur an dessen Herkunft; einen unbekannten Namen beantwortet es mit `CONFIG_021`. Ein Schlüssel geht so nie an die Herkunft eines anderen Servers. `docs/SECURITY.md` 5.1 und `docs/THREAT-MODEL.md` K-02 sagen es.
- **RPC `LlmServers`** (Vertrag 1.20) mit `List`, `Add`, `Rename`, `Remove`, `Activate`; jede Antwort ist die Liste danach (`LlmServerList`, nur Verweise). Der erste Server wird aktiv, weitere nur mit `activate`. Der aktive Server geht nur mit `replacement`, solange es andere gibt (`CONFIG_021`); der letzte nimmt `llm.active` und die flachen Schlüssel mit, danach geht kein Schlüssel irgendwohin. `Remove.delete_key` löscht den Eintrag im Schlüsselbund erst nach dem Schreiben der Datei und nur, wenn kein anderer Server ihn trägt; scheitert das Löschen, sagt die Antwort es als Warnung mit dem Befehl `secret-tool clear`. Neuer Code `CONFIG_021` (Auftrag ändert nichts; beim Laden Warnung, wenn `llm.active` keinen Eintrag nennt, dann ist kein Server aktiv). gRPC: `FailedPrecondition`.
- **Wechsel gilt ab der nächsten Sitzung.** Aktivieren schreibt nur `config.toml`. Jeder Start löst neu auf (HUM-277); eine laufende Sitzung und ihre Momentaufnahme (`Plan` bei gehaltenem Anspruch) behalten ihren Server. CLI und Oberfläche sagen das bei jedem Wechsel.
- **Endpunkte prüfen.** `Add` und `Activate` prüfen den Endpunkt wie `llm.endpoint` (`check_text`, `CONFIG_003`). Beim Laden wird jeder Endpunkt geprüft; ein abgelehnter des aktiven Servers gilt als nicht gesetzt und trägt die Marke von `set_aside` (Doctor und Setup zeigen ihn), einer eines anderen Servers ist nur eine Warnung mit Vorschlag `humanitl llm server rm`.
- **CLI.** `humanitl llm server ls|add|use|rename|rm` (`rm` löscht den Schlüssel, außer mit `--keep-key`; der aktive braucht `--use NEXT`), `humanitl llm key set|status|remove --server NAME`, `humanitl llm test URL --with-key --server NAME`. Die Tabelle zeigt den Endpunkt ohne Benutzer, Passwort und Query (`llm_endpoint::display_text`).
- **Oberfläche.** `features/settings/widgets/server_switcher.dart` unter den Feldern des Abschnitts Modell: Liste mit Marke „Aktiv", „Verwenden", „Prüfen" (eigener Schlüssel, eigene Adresse), „Umbenennen", „Entfernen" mit Rückfrage in der Zeile (Haken „Schlüssel löschen" vorbelegt, der Nachfolger genannt), „Server hinzufügen" mit Name, Endpunkt, Schlüssel und Prüfen (der eingetippte Schlüssel einmal an die eingetippte Adresse). Die Felder darüber folgen einem Wechsel (`didUpdateWidget`), solange niemand in ihnen tippt. Der Schnellwechsel der Statusleiste (`features/shell/widgets/llm_server_item.dart`) zeichnet erst ab zwei Servern etwas: Ein Eintrag, der nie eine Wahl bietet, läse sich wie eine. Setup nennt über dem Feld den aktiven gespeicherten Server, nicht den abgeleiteten `default`. Der Zustand liegt in `llmServersProvider` (`core/ipc/config_providers.dart`), der nach jeder Änderung Konfiguration und Schlüsselstand neu fragt. Die Methode der Schnittstelle heißt `listLlmServers`, weil der Fake schon ein Feld `llmServers` für die Netzsuche hat.
- **Nachtrag nach dem Review (Codex, Opus).** Eine Regel für den Schlüssel, an zwei Stellen: Ein Verweis wirkt nur mit dem Endpunkt desselben Eintrags. `servers::project` nimmt `llm.api_key_ref` heraus, wenn eine höhere Ebene `llm.endpoint` oder `llm.api_key_ref` über dem aktiven Server setzt, und ohne Einträge, wenn die beiden flachen Schlüssel aus verschiedenen Ebenen kommen (`CONFIG_021`, Warnung); `LlmConfig::key_goes_with_endpoint` prüft dasselbe beim Start (`agent_key`, damit auch die Maske) und in der Probe ohne Servernamen noch einmal. Ohne gültigen aktiven Server bei vorhandenen Einträgen, und bei `llm.active` ohne Einträge, fallen Endpunkt, Modelle und Verweis ganz weg. Ein Verweis, den zwei Einträge tragen, wirkt für keinen und wird nie beschrieben (`key_name_for`, `set_key_ref`). `LlmServer.endpoint` ist Text: Ein Endpunkt eines Eintrags wird beim Laden voll geprüft (HUM-283, Adresse, Schema, Host), ein abgelehnter macht einen anderen Eintrag nur unbrauchbar, beim aktiven gilt er samt Schlüssel als nicht gesetzt; `model = "x"` in einem Eintrag ist `CONFIG_002` mit Vorschlag `models = ["x"]`. `servers::lock` ordnet `LlmServers` und `LlmKey` über ihren ganzen Ablauf; beim Setzen für einen Server prüft `attach` unter der Sperre der Datei, ob der Eintrag noch derselbe ist (Name, Endpunkt, kein fremder Verweis), sonst wird der abgelegte Eintrag wieder gelöscht und von jedem Verweis gelöst. Den aktiven Server entfernt `LlmServers` nur über `SandboxService::while_idle`, also nie während einer Sitzung oder eines Starts mit Anspruch; ein Start wartet so lange. `LlmKey(Status)` ohne gültigen aktiven Server ist der leere Stand, und das Ziel ohne Namen ist der aktive Server der wirksamen Konfiguration (mit Umgebung). `SetConfigRequest.expected_server` (Vertrag 1.20): Das Formular nennt den Server, dessen Ansicht seine Felder zeigen; ist ein anderer aktiv, schreibt der Daemon nichts (`CONFIG_021`). Scheitert nach dem Anlegen eines Servers sein Schlüssel, sagt das Formular, dass der Server gespeichert ist, und bietet nur noch das Hinterlegen an. Die Fakes vergleichen in der Probe Herkünfte, und `GetConfig` des Rust-Fakes folgt einem Wechsel.
- **Zweiter Nachtrag (Codex, Delta).** `servers::lock(paths)` ist der Mutex des Prozesses und dazu eine `flock`-Sperre auf dem Verzeichnis der Schlüssel (`Paths::key_dir`, nicht das von `config.toml`, das `edit` je Schreibvorgang sperrt). Sie nehmen `LlmServers`, `LlmKey`, `SetConfig` auf `llm.endpoint` und `llm.models` und `humanitl config set` auf jeden Schlüssel der Server (`servers::is_server_setting`): Endpunkt und Verweis eines Eintrags ändern sich so nie, während ein Schlüssel abgelegt wird; `attach` prüft danach trotzdem noch einmal. Schranken von `LlmServers` (`llm_servers::Gates`), entschieden unter der Sperre: Entfernen des aktiven Servers nur über `SandboxService::while_idle` (keine Sitzung, kein Start), jedes Aktivieren und jedes Entfernen mit `delete_key` über `while_no_start` (kein Start mit Anspruch). Ein Wechsel während einer laufenden Sitzung bleibt erlaubt, wie die Spezifikation sagt; nur ein Start, der gerade auflöst, hält ihn auf. Gibt es gespeicherte Server, verlangt `SetConfig` auf `llm.endpoint` oder `llm.models` den Namen in `expected_server` (`CONFIG_021` ohne ihn). Die Felder Endpunkt und Modell nehmen erst Eingaben an, wenn die Liste der Server geantwortet hat (oder ein älterer Daemon sie nicht kennt), zeigen dann die Werte des aktiven Eintrags und tragen erst dann seinen Namen; Getipptes bleibt dem Server zugeordnet, für den es getippt wurde.
- **Dritter Nachtrag (Codex, Runde 3).** Gibt es gespeicherte Server, setzt und entfernt `LlmKey` nur mit `server` (`CONFIG_021` ohne ihn, wie `SetConfig` ohne `expected_server`); der Stand ohne Namen bleibt der des aktiven. „Schlüssel hinterlegen" und „Schlüssel entfernen" im Formular schicken den Server, an den das Formular gebunden ist, und sind gesperrt, solange es an keinen gebunden ist. `humanitl llm key set|remove` ohne `--server` fragt `LlmServers(List)` und schickt den aktiven Namen mit; ein Daemon ohne die RPC bekommt den Auftrag ohne Namen.

### 4.48 Aus der Umsetzung der Taste zum Abhängen (HUM-279, 2026-10-24)

- **Neue Gruppe `terminal`** im Schema, Stufe `advanced`, `x-project-scope = denied` (Ergänzung zu 4.11: ein Projekt-Profil darf die Taste zum Abhängen weder ändern noch abschalten; der Loader lehnt es mit `CONFIG_003` ab), mit dem einen Schlüssel `terminal.detach_prefix` (Vorgabe `ctrl-a`). Gelesen wird er nur von `humanitl sandbox attach`; Daemon und Oberfläche lesen ihn nicht, das Terminal der App bleibt, wie es ist. Die eine Lesart für Schlüssel und Schalter ist `humanitl_config::DetachKeys::parse`: `ctrl-a` bis `ctrl-z`, `ctrl-\`, `ctrl-]`, `ctrl-^`, `ctrl-_` oder `none`, ohne Rücksicht auf Groß- und Kleinschreibung. `ctrl-[` ist ausgenommen, weil jede Pfeiltaste mit `ESC` beginnt, `ctrl-h`, `ctrl-i`, `ctrl-j` und `ctrl-m`, weil Rücktaste, Tab und Enter dieselben Bytes schicken (Nachtrag aus dem Review). Ein unlesbarer Wert ist beim Laden `CONFIG_003` (Fix `ChangeSetting` mit der Vorgabe), ein unlesbares `--detach-keys` ist `CLI_004` (Fix `CopyCommand` mit `--detach-keys ctrl-a`); kein neuer Code. HUM-496 ergänzt in derselben Gruppe `terminal.splash` (bool, Vorgabe `true`, `advanced`, `denied`): die Ladeanimation von `humanitl go`; gelesen nur von der Kommandozeile. GitHub #10 benennt `terminal.detach_prefix` in `terminal.prefix` um (Vorgabe jetzt `ctrl-b`, der alte Name bleibt Alias in `alias.rs`), legt die feste Tabelle nach dem Präfix in `humanitl_config::prefix::TABLE` (`d`, `,`, `i`, `?`) und ergänzt `terminal.direct_keys` (bool, Vorgabe `true`, `advanced`, `denied`): `Ctrl+,` direkt, nur unter dem kitty-Tastaturprotokoll des Agenten. Der Schalter heißt `--prefix`, `--detach-keys` bleibt sein Alias; der Fix von `CLI_004` nennt `--prefix ctrl-b`.
- **CLI** (Ergänzung zu 3.8): `humanitl sandbox attach [--read-only] [--detach-keys SPEC]`. Nach dem Präfix hängt `d` ab: Der Befehl lässt den Weiterreicher abgeben, was vor der Taste getippt war, schickt `close` und wartet darauf, dass der Strom endet, alles zusammen höchstens zwei Sekunden; gibt das Terminal zurück und endet mit 0 und der Zeile „Detached; the session keeps running. Attach again: humanitl sandbox attach" auf `stderr`. Das Präfix zweimal oder sein Buchstabe schickt es einmal, jede andere Taste geht mit dem Präfix davor weiter, ein Präfix am Ende eines Lesevorgangs wartet ohne Frist auf das nächste Byte. `close` schickt der Befehl selbst und nicht der Tastenleser, damit das Ende des Stroms nie vor der Meldung des Abhängens ankommt.
- **`--read-only` liest die Tastatur jetzt an einem Terminal** und setzt dafür den Rohmodus, damit `Ctrl+A d` auch dort abhängt; nichts davon geht hinauf. `Ctrl+C` kommt im Rohmodus als Byte statt als Signal und hängt einen lesenden Anschluss deshalb ebenfalls ab (Exit 0 statt vorher 130). Mit `--detach-keys none` bleibt sein Terminal gewöhnlich wie vor HUM-279. An einer Pipe liest ein lesender Anschluss weiterhin nichts. `Ctrl+C` wird dort vor dem Filter geprüft, hängt also auch mit `--detach-keys ctrl-c` ab.
- **Lesen und Weiterreichen getrennt** (Nachtrag aus dem Review, Codex): Der Tastenleser wartet nie auf den Kanal zum Daemon. Er gibt die Bytes an eine Warteschlange mit höchstens 1 MiB (`BACKLOG_LIMIT`), die ein eigener Weiterreicher leert; was darüber hinausgeht, fällt weg. So sieht er `Ctrl+A d` auch dann, wenn die Sitzung ihre Eingabe nicht liest. Das Ende der Eingabe stellt `close` hinter die Bytes in dieselbe Warteschlange. Die Auswahl zwischen Abhängen, Signal und Ende des Stroms ist `biased` mit dem Abhängen zuerst.

### 4.49 Aus der Umsetzung des Servers je Projekt und Profil (HUM-400, 2026-10-31)

- **Neuer Schlüssel `llm.server`** (Stufe `advanced`, `x-project-scope = allowed`, als einziger unter `llm`; die Gruppe `llm` ist damit `allowed`, ihre übrigen Blätter bleiben `denied`, und `tests/project_scope.rs` zählt sie einzeln auf). Er nennt einen Eintrag aus `llm.servers` und geht `llm.active` vor. Die Rangfolge Lauf vor Projekt vor Profil vor `llm.active` ist die der Ebenen beim Laden (Kommandozeile und Umgebung, Projekt-Profil, Profile, `config.toml`); eine eigene Regel gibt es nicht. `llm.server` in `config.toml` ist erlaubt und zählt wie `llm.active` als Vorgabe.
- **Eine Stelle wählt, wie bei HUM-289.** `servers::project` setzt nach dem Mischen die Werte des Eintrags, den `llm.server` oder sonst `llm.active` nennt (der *Wähler*), an die Stelle der flachen Schlüssel; Vergleiche der Ebenen gelten der Ebene des Wählers. Das Ergebnis steht als `LlmConfig::choice` (`servers::ServerChoice` mit Name, `ServerSource` `Run`/`Project(Pfad)`/`Profile(Name)`/`Default` und `known`) an der Konfiguration, ohne Schlüssel der Datei zu sein (`serde(skip)`, `schemars(skip)`). Setzt eine höhere Ebene `llm.endpoint` selbst, fehlt die Wahl. `LlmConfig::key_goes_with_endpoint` vergleicht mit `selected_server()` (`llm.server` vor `llm.active`), nie mit dem global aktiven Server.
- **Unbekannter Name.** Beim Laden eine Warnung `CONFIG_021`, Endpunkt, Modelle und Verweis fallen weg, die Wahl steht mit `known = false` da. `SessionResolver::resolve` macht daraus die Ablehnung des Starts (`ServerChoice::refusal`, `CONFIG_021` als Fehler mit Quelle, gespeicherten Namen und `CopyCommand` `humanitl llm server add NAME URL`); `resolve_choice` löst ohne diese Ablehnung auf, für den Schnappschuss. Kein Rückfall auf `llm.active`. Ein Name aus einer Datei mit nur flachen Werten, der `default` heißt, wählt genau diese Werte (der abgeleitete Server aus HUM-289). Kein neuer Code.
- **Je Sitzung.** `Start.llm_server` (Vertrag 1.28) wird zum Paar `llm.server` auf der Ebene der Kommandozeile (`SessionRequest.llm_server`), nicht über `cli_overrides`: Ein Feld je Wunsch, `SESSION_OVERRIDE_KEYS` bleibt bei zwei Schlüsseln. Durchreiche, Schlüsseldatei, Maske und `SessionState.llm` entstehen aus der Auflösung genau dieses Starts (`apply_session`), nie aus dem Grundstand des Daemons. Der Schnappschuss ohne laufende Sitzung löst für Endpunkt und Wahl mit dem Projektverzeichnis des Plans und `Plan.llm_server` auf (`Inner::plan_llm`); ein Resolver aus `for_config` nimmt seine Konfiguration.
- **Wire.** `LlmServerChoice` mit `name`, `Source` (`RUN`, `PROJECT`, `PROFILE`, `DEFAULT`), `detail` (Pfad oder Profilname) und `refusal`; `SandboxEvent.Status.llm_server` (Feld 18), `Start.llm_server` (10), `Plan.llm_server` (5), `LlmServer.profiles` (6, die Profile der Sitzung, deren `llm.server` den Server nennt, aus `humanitl_config::profile_servers`; Projekte nicht, der Daemon kennt keine Liste). Der Fake nennt seinen aktiven Server als Vorgabe und kein Profil.
- **CLI.** `--llm` nimmt eine Adresse oder einen Namen: Ein Wert ohne `://` wird in `cli::config_pairs` zu `llm.server` (dasselbe wie das erzeugte `--llm-server`). `humanitl run` schickt ihn als `Start.llm_server`, gegen einen Daemon vor 1.28 `CLI_004`, und schreibt beim Zustand `starting` die Zeile `[humanitl] llm server: NAME (chosen by …)` auch ohne `-v`. Neu: `humanitl sandbox plan` (RPC `Sandbox`, Operation `Plan`) zeigt Profil, Ordner, Modus, Server mit Herkunft und Endpunkt; ein nicht gespeicherter Name endet mit Exit 1 und dem `CONFIG_021` des Starts.
- **Oberfläche.** `SandboxServerBadge` im Kopf der Sandbox neben dem Profil: „Modellserver NAME · Herkunft", Farbe der Durchreiche, die des Haltens, wenn das Projekt gewählt hat, Fehler, wenn der Name nicht gespeichert ist; der Hinweis nennt die Projektdatei. `SandboxStatus.startRefusal` (`blocking` oder die Ablehnung des Servers) sperrt den Start und sagt den Namen. Die Liste der Server in den Einstellungen nennt unter jedem Server die Profile, die ihn wählen. Eine Wahl je Lauf in der Oberfläche gibt es noch nicht (`Start.llm_server` bleibt leer).
- **Nachtrag aus dem Review (Codex, Opus).** `humanitl sandbox run` startet im eigenen Prozess und kann die Sitzung des Daemons nicht umstellen: Es lehnt einen nicht gespeicherten Server ab und jede Konfiguration, deren Durchreiche nicht die ist, die der Daemon hält: Gebaut wird sie mit derselben Funktion wie im Daemon (`session::session_passthrough`), verglichen als Bedingung (`Matcher`: Schema, Host, Port, Methoden, genaue Pfade) und Aktion gegen die Regel mit `passthrough_llm` aus `Rules(List)`, nie als Text; das gilt für jede Wahl und für einen Endpunkt ohne gespeicherten Server, beides `CONFIG_021` mit `CopyCommand` `humanitl run` (zweite Runde des Reviews); `sandbox argv` lehnt den nicht gespeicherten Server ab. `Plan.session_profile` (Feld 6, Vertrag 1.28): Ohne laufende Sitzung baut ein Plan den ganzen Schnappschuss (Vorschau, Umgebung, `opencode.json`, Endpunkt, Server) aus der einen Auflösung, die ein Start mit diesem Plan bekäme (`SessionResolver::resolve_plan`: Profil der Sitzung, Projekt-Profil des Ordners, `llm.server` des Laufs; der Ordner des Plans gilt für die Auflösung wie beim Start als `sandbox.work_dir`, danach steht dort wieder der Wert ohne Wunsch (nur dann; setzt ein Profil der Sitzung den Ordner, gilt er wie beim Start), sonst gälte ein ungeprüfter Ordner bei der Prüfung als eingetragen); `Inner::plan_llm` entfällt. Ein unbekanntes Profil der Sitzung ist im Plan `CONFIG_001`. `humanitl sandbox plan` nimmt die Flags von `run` (`--profile` ist dort das Profil der Sitzung, `--sandbox-profile` das bwrap-Profil). `server_line` kennt die Minor des Daemons: vor 1.28 „unknown (daemon 1.N)". `ServerSource::Config` für `llm.server` aus `config.toml` (auf der Leitung `SOURCE_DEFAULT` mit `detail = "config.toml"`); der Befund über einen fehlenden Eintrag nennt den Wähler, der ihn trägt.
- **Keine Rückfrage beim ersten Mal.** Die Wahl eines Projekts wird nicht bestätigt: Sie ist auf gespeicherte Server begrenzt und vor jedem Start sichtbar. Die Begründung steht in `docs/SECURITY.md` 5.1; eine Bestätigung beim ersten Mal wäre ein eigenes Issue.

### 4.50 Aus der Umsetzung des Hinweises auf Cloud-Inferenz (HUM-516, 2026-11-17)

- **Eine Lesart, ein Ort.** Ob die Inferenz eines Agenten an einen Anbieter außerhalb dieses Rechners geht, sagt `humanitl_sandbox::agent::cloud::cloud_inference(&Config)`: Der Adapter nennt den Endpunkt (`AgentAdapter::inference_endpoint`, Vorgabe `llm.endpoint`; ein Adapter mit eigenem Anbieter wie Claude Code überschreibt sie), `humanitl_config::inference::provider_outside` urteilt. Lokal ist, was `llm_endpoint::is_private_by_name` annimmt (Loopback, private Adresse, `localhost`, Namen unter `PRIVATE_SUFFIXES` = `.local`, `.lan`, `.home.arpa`, `.internal`; dieselbe Liste wie die Probe und `LLM_006`), und der gewählte gespeicherte Server mit `local = true`, nur für seine eigene Herkunft. Aufgelöst wird nichts (ADR-0006).
- **Neuer Schlüssel `llm.servers.NAME.local`** (bool, Vorgabe `false`): kein flacher Zwilling unter `llm`, die Markierung gehört dem Eintrag (`servers::LOCAL`); `servers::edit` nimmt sie bei einem Endpunkt mit anderer Herkunft heraus, Umbenennen behält sie.
- **Befund `LLM_010`** (Warnung, blockiert nichts), Bereich `LLM` dafür bis 019 erweitert. Text in `humanitl_config::inference::notice_text`, kurz `short_line`; in der App die ARB-Schlüssel `cloudInference*`.
- **Bestätigung je Agent und Anbieter** in `$XDG_DATA_HOME/humanitl/cloud-inference.toml` (`[agents.<id>] providers = [...]`, `Paths::cloud_inference_path`), nie im Projekt und nie in der App; Agent `[a-z0-9_-]{1,32}`, Anbieter kanonisch über `HostName::parse`.
- **Wire (Vertrag 1.43).** `CloudInference` (`agent`, `provider`, `acknowledged`, `notice`), `SandboxEvent.Status.cloud_inference` (Feld 24), `SandboxRequest.acknowledge_cloud_inference` (Feld 13) mit der Antwort `SandboxEvent.cloud_inference_acknowledged` (Feld 15). Keine neue RPC.
- **Doctor.** Zeile `inference` hinter `egress` (`humanitl_ipc::cloud::insert_doctor_line`), `OK` lokal, `WARN` mit `LLM_010` für einen Anbieter außerhalb.
- **CLI.** `humanitl run` und `go` fragen vor dem ersten Start einmal (`[y/N]`), `--yes` bestätigt ohne Frage, ohne Terminal oder mit `--json` steht eine Zeile auf stderr und niemand wartet; bei jedem Start die kurze Zeile in Orange (256-Farbe 208, nie Rot, ohne Farbe mit `NO_COLOR` oder ohne Terminal); `humanitl sessions` nennt sie in der Statuszeile; `config set agent.*` und `llm.*` zeigen den Hinweis einmal.
- **Oberfläche.** `CloudInferenceTag` (`core/ui/cloud_inference_tag.dart`) im Token `outflow` (siehe Nachtrag) gleich hinter dem Zustand im Kopf der Sandbox, außerhalb der Rolle der übrigen Abzeichen (Profil, Backend, Server nehmen seit HUM-516 höchstens 35 Prozent der Zeile und rollen darüber in sich); Tooltip und Klick zeigen den ganzen Text. `CloudConfirmDialog` vor dem ersten Start, `CloudInferenceNote` unter der Wahl des Agenten und im Abschnitt Modell (`plannedCloudInferenceProvider` fragt `Sandbox(Status)`, nie `Plan`: der trüge die Wahl des Sandbox-Bildschirms).
- **Nachtrag aus dem Review (Codex, Sonnet).** Das Tor sitzt im Daemon: `humanitl_ipc::cloud::gate` in `Inner::apply_session` entscheidet an der ganz aufgelösten Konfiguration des Starts (`cli_overrides` eingeschlossen) und lehnt eine unbestätigte Kombination mit `LLM_011` (Error) ab, außer `Start.acknowledge_cloud_inference` (Feld 11, wird gemerkt) oder `Start.cloud_notice_shown` (Feld 12, ohne Terminal, wird nicht gemerkt); der Schnappschuss des Befunds nennt dann `cloud_inference`. `SandboxRequest.check_cloud_inference` (Feld 14, ein `Start`) antwortet mit `SandboxEvent.cloud_inference_check` (Feld 16) für genau diesen Start; `humanitl run`/`go` fragen damit statt mit `Plan`. `humanitl sandbox run --yes` fragt selbst (`cmd::cloud::confirm_local`), die Einrichtung („Start agent") zeigt denselben `CloudConfirmDialog`, `humanitl llm server use|add --activate|edit` zeigen den Hinweis. Neues Token `outflow`/`outflowText` in `humanitl_ui` (dunkel `#FF9100`, hell `#B35400`), nur für diesen Hinweis; das Tag kürzt sich in einem `Flexible` mit Auslassung (`HBadge.overflow`).
- **Zweiter Nachtrag (Codex, Delta).** `Start.acknowledge_cloud_inference` und `Start.cloud_notice_shown` sind `CloudNoticeFor {agent, provider}`, nicht mehr Wahrheitswerte: Das Tor nimmt eine Antwort nur für genau den Agenten und Anbieter an, den die Auflösung des Starts ergibt; sonst `LLM_011` mit dem wirklichen Anbieter, und nichts wird gemerkt. Gegen einen Daemon vor 1.43 fragt `humanitl run`/`go` an der eigenen Konfiguration (`cmd::cloud::old_daemon_notice`, merkt nichts), und die App startet gar nicht (`DaemonInfo.knowsCloudInference`, `CLI_004` mit Neustart).

### 4.51 Aus der Umsetzung des Projektregisters (HUM-532, 2026-11-18)

**Acht Ebenen statt sieben.** Zwischen Projekt-Profil und Umgebung liegt die
Projektwahl (`humanitl_config::ProjectChoice`, Herkunft `project-choice`,
`Origin::ProjectChoice`). Sie liegt im Register des Daemons auf dem Host
(Tabelle `projects`, Spalte `choice`), nie im Projektordner, und wird nur über
`Projects.save_choice` geschrieben. Ihre Grenze ist die feste Erlaubnisliste
`humanitl_config::PROJECT_CHOICE_KEYS` (`agent.adapter`, `sandbox.mode`,
`sandbox.work_mode`, `sandbox.backend`, `sandbox.min_isolation`,
`hold.ask_mode`, `llm.server`, `sandbox.profile`, seit #15 dazu
`agents.<id>.source` je bekanntem Agenten, `humanitl_config::agents::SOURCE_KEYS`),
nicht `x-project-scope`.
Ein Schlüssel außerhalb der Liste, ein Wert unter der Untergrenze der Ebenen
darunter und ein Wert, den eine Firmenvorgabe sperrt (`PolicyLocks`), sind
`CONFIG_024`, beim Speichern und beim Laden. Die Herkunft heißt auf der
Leitung `project-choice` (mit Bindestrich, wie ADR-0024 sie nennt); die
übrigen Herkünfte bleiben in `snake_case`.

**Ein Projekt ist eine `ProjectId`, nicht ein Pfad.** Die Tabelle `projects`
(Migration V13) hält je Zeile Kennung, kanonischen Pfad, `dev`/`ino` des
ersten Starts, Ordnername, erstes Auftreten, letzten Start und Agenten, Läufe,
Wahl, `replaced_at` und `version`. Genau eine aktuelle Zeile je Pfad
(Teilindex `projects_current_path`); ein anderer Ordner am alten Pfad ersetzt
die Zeile, die als Verlauf bleibt. `sessions.project_id` ordnet jede Sitzung
einem Projekt zu; alles je Projekt wählt über diese Spalte, nie über
`sessions.work_dir`. Eine Sitzung des Daemons kann mehrere Starts tragen; ihre
Zeile nennt Ordner, Agent und Projekt des letzten, und bis zum ersten Start keinen Ordner
(`work_dir` leer, nie das Arbeitsverzeichnis des Daemons). Ein Start, der sich nicht
eintragen lässt oder dessen Ordner sich nach dem Laden der Wahl ändert, endet (`RECORDER_003`,
`SANDBOX_042`). `humanitl run` und `go` schicken `work_mode`, `ask_mode` und `sandbox_mode`
nur als Wunsch dieses Laufs (Schalter, `HUMANITL_*`, `--config`), sonst leer.

**Kein Start ohne Projekt.** Das Arbeitsverzeichnis des Daemons ist nie die
Vorgabe für den Projektordner (bis HUM-532 die Vorgabe aus HUM-262). Ohne
Ordner in der Anfrage und ohne `sandbox.work_dir` lehnt `Sandbox(Start)` mit
`SANDBOX_053` ab; ein Plan nennt dann den leeren Pfad, und das Setup verlangt
eine Auswahl (`CONFIG_013`).


### 4.52 Aus der Umsetzung des Aufräumens (HUM-533, 2026-11-18)

**Gelöscht wird nur ein Plan, nie am Plan vorbei.** `Projects.cleanup_plan`
nimmt eine `CleanupSelection` mit genau einem Ziel (Projekte über Kennung oder
Ordner, `all`, `unassigned`, `forget`) und antwortet mit `CleanupPlanView`:
Einträge je Art und Projekt, die Sätze, die Warnung bei wartenden Änderungen
(`humanitl_ipc::projects::WAITING_WARNING`), was in Gebrauch bleibt (`kept`),
die feste Zeile `humanitl_ipc::projects::NOT_DELETED`, die Arten des Daemons
(`humanitl_recorder::CleanupKind::ALL`) und die Auswahl in der Form, die
`Projects.cleanup` zurücknimmt (Kennungen statt Ordner, die Grenze als
Zeitpunkt statt in Tagen). `cleanup` berechnet den Plan im Schreib-Thread der
Aufzeichnung in **einer** Transaktion neu (`cleanup::execute` in `humanitl-recorder`),
vergleicht den Digest und löscht nur bei Gleichheit; sonst `SANDBOX_054`. Auch
der Plan selbst entsteht im Schreib-Thread, damit er dieselben Zeilen sieht wie
die Ausführung danach. Ein Projekt vergessen ist `forget` und plant genau
`project_choice` und `register_entry`; ein eigenes `forget` ohne Plan gibt es
nicht.

**Der Digest** ist SHA-256 über eine Fassungszeile, die Auswahl und je Eintrag
Art, Projekt und Identität: `project <id> version <n>`, `session <id>`,
`flow <id> state … decision … messages … findings … diagnostics …` (je
Nachricht Richtung, Größe, Blob-Hash oder SHA-256 des Bodys inline, SHA-256 der
Kopfzeilen, Kürzung; je Tabelle der Funde und Befunde Anzahl und höchster Index),
`blob <sha256> drop|keep`, `layer <sandbox-id> count … bytes … complete …`,
`choice <sha256 des Textes>`. Größen der Einträge stehen nicht darin. Wer eine
Art ergänzt, ergänzt ihre Identitätszeilen und erhöht die Fassungszeile.

**Eine unvollständige Schicht verwirft kein Aufräumen.** Ist die Liste der
wartenden Änderungen gekürzt, hat sie Stellen, die sich nicht lesen ließen,
oder lässt sich die Schicht gar nicht lesen (`complete = false`), ist ein
Plan oder eine Ausführung mit `include_waiting_changes` über dieses Projekt
`SANDBOX_054`; geprüft beim Plan und noch einmal unter der Sperre der Schicht.

**Blob-Anmeldungen liegen im `BlobStore`.** Wer eine Body-Datei schreibt
(`store_message`, `ResponseSink`), meldet sie vorher an: `reserve` gibt eine
`BlobReservation` zurück, die mit `MessageWrite.reservation` zum
Schreib-Thread reist und fällt, wenn der Auftrag nach dem Schreiben der Zeile
fallen gelassen wird, bei einem Fehler, bei einem verworfenen Auftrag oder
einer Panik (`Drop`). Eine Frist gibt es nicht mehr (`RESERVATION_GRACE`
entfiel): Eine Anfrage, die lange hängt, behält ihren Schutz. Aufräumen und
Aufbewahrung entfernen eine Datei nur über `BlobStore::remove_if_unused`, das
Anmeldung und Zeilen unter derselben Sperre prüft, unter der angemeldet wird.

**Audit nach dem Löschen.** `projects.cleaned` wird nach dem Commit geschrieben
und mit `AuditHandle::sync` bestätigt; nimmt der Schreiber ihn nicht mehr an,
trägt die Antwort `AUDIT_006` als Warnung in `ProjectsResponse.diagnostics`.

**Die Arten.** `recorded_flows` löscht Flüsse, Nachrichten, Funde und Befunde
der Sitzungen eines Projekts (mit Grenze nur Flüsse mit `ts` davor) und die
Blob-Dateien, auf die danach keine Zeile mehr zeigt; die Zeilen in `sessions`
und `session_summaries` bleiben. `register_entry` setzt `sessions.project_id`
seines Projekts auf `NULL` (die Sitzungen gelten danach als nicht zugeordnet)
und löscht die Zeile in `projects`. `project_choice` leert die Wahl und zählt
`version` hoch. `waiting_changes` liegt nicht in der Datenbank: Der Dienst der
Sandbox nennt die Schicht in `LiveState`, hält ihre Sperre während der ganzen
Ausführung (`SandboxService::with_cleanup_lock`) und verwirft sie nach dem
Commit, nur wenn der ausgeführte Plan sie nannte. Wahl und Eintrag eines
Projekts fallen mit `clean` nur, wenn sein letzter Start vor der Grenze liegt
(ohne Grenze immer) und es nicht in Gebrauch ist.

**In Gebrauch** ist die laufende Sitzung (ihre Flüsse nie im Plan) und ein
Projekt, dessen Sitzung läuft oder dessen Änderungen ohne
`include_waiting_changes` warten (Wahl und Eintrag bleiben). `forget` eines
Projekts in Gebrauch ist schon beim Plan `SANDBOX_054`. `VACUUM` läuft nicht im
Pfad der Antwort; die Antwort nennt die Bytes der Zeilen und der entfernten
Blob-Dateien, nicht die Dateigröße der Datenbank.

**Audit.** Jede Ausführung schreibt einen Record `projects.cleaned` mit der Art
der Auswahl und je Art Menge und Bytes, ohne Pfade, Hosts und Kennungen.

**CLI.** `humanitl projects clean [PATH...] [--older-than DAYS]
[--include-waiting-changes] [--unassigned] [--yes]` und `humanitl projects
forget PATH [--yes]` zeigen den Plan des Daemons als Tabelle, die Warnungen,
was bleibt, und die Zeile `NOT_DELETED`, und fragen. Ohne Terminal (oder mit
`--json`) und ohne `--yes` löscht nichts, der Plan steht auf stdout, Exit 1.
Ohne `PATH` und ohne `--unassigned` gilt `all`.

### 4.53 Aus der Umsetzung des Einstellungskatalogs (HUM-534, 2026-11-18)

**Ein Katalog, im Crate `humanitl-config`.** `humanitl_config::catalog` trägt
die Struktur (`CATEGORIES`, `DEFS`: Kennung, Kategorie, Bedienart
`switch|choice|text|number|secret_ref|path|special`, `next_session`,
`client`), die Texte stehen je Sprache in `daemon/crates/config/catalog/en.toml`
(Quelle) und `de.toml` (Übersetzung, Rückfall auf Englisch), beim Bau
eingebettet. `catalog/hidden.toml` nennt jedes Blatt des Schemas ohne Zeile
einzeln mit Grund, auch die Felder der Backends: als Daten, damit kein
Rust-Code ein Backend nennt (`tools/check_coupling.py`). Aus demselben Grund
nennen die Stichwörter keine Backend-Namen; die erzeugte Vorlage des Fakes ist
Dart und wird gezählt. `tests/catalog.rs` hält Schema, Einträge
und Gründe gegeneinander, und ein neues Feld ohne beides färbt ihn rot. Wer eine Einstellung in App und TUI
bringt, ergänzt `DEFS` und beide Sprachdateien; die ARB-Dateien tragen nur
noch die Texte der App selbst. Auswahlwerte kommen aus der Aufzählung des
Schemas, für `agent.adapter` aus `catalog::AGENT_ADAPTERS`, das ein Test der
IPC-Crate gegen das Register der Adapter hält. Ein Text, der nur auf macOS
anders lautet, steht als `help_macos`.

**Auf der Leitung.** `GetConfigRequest.include_catalog` füllt
`ConfigSnapshot.catalog` (`SettingsCatalog`); die Sprache aus
`GetConfigRequest.language`, sonst `ui.language`. Je Eintrag kommen im Daemon
`origin` (aus `ConfigSnapshot.origins`), `lock` (`SettingLock`, gesetzt nur
bei einer Sperre) und `in_project_choice` dazu
(`humanitl_ipc::config_rpc::catalog_for`). Einträge, die der Daemon nicht
anbietet, fehlen (heute `sandbox.mode` ohne `sandbox.disposable`); ein Client
blendet nichts selbst aus. `client = "app"` markiert Einstellungen des
App-Fensters (`ui.scale`, `shortcuts`), die die TUI nicht zeigt.
`GetConfigRequest.project_id` nimmt eine Kennung des Registers oder einen
absoluten Ordner; Unbekanntes löst ohne Projektwahl auf, ohne Fehler. Die
Vorlage des Fakes der App, `app/lib/core/ipc/fake/generated/settings_catalog.dart`,
erzeugt `cargo xtask docs` aus demselben Katalog.

**Sperren sind eine Ebene.** `humanitl_config::PolicyLocks` (jetzt in
`policy.rs`) legt beliebige Schlüssel auf einen Wert fest und liegt als
oberste Ebene in `Sources.policy` (Herkunft `Origin::Policy`, auf der Leitung
`policy`). `PolicyLocks::of_policy` ist bis zur Vorgabedatei leer; Tests und
`IpcServer::with_policy_locks` setzen Sperren. `SetConfig` und `humanitl
config set` lehnen einen gesperrten Schlüssel mit `AGENT_010` ab
(`humanitl_config::policy::refuse_locked_write`); `LlmServers`, `LlmKey`,
`Egress` und `Agents` fragen vor jedem Schreiben
`humanitl_ipc::policy_guard`, das die berührten Schlüssel nennt
(`refuse_locked_keys`). Eine Sperre gilt auch für jeden Schlüssel unter dem
gesperrten Pfad (`PolicyLocks::covering`: `sandbox.env` deckt
`sandbox.env.NAME`); `SetConfig` prüft jeden Schlüssel, den es berührt,
also für Endpunkt und Modelle auch `llm.servers`. Die Einträge `llm.servers`
und `llm.server` tragen im Katalog die Sperre jedes Schlüssels aus
`policy_guard::SERVER_KEYS`, auch der ohne Zeile wie `llm.active`. Die Projektwahl trägt keinen gesperrten Schlüssel,
auch nicht mit dem Wert der Vorgabe (`CONFIG_024`). Eine Sperre auf
`sandbox.min_isolation` senkt die Untergrenze nie: Gleich ist sie die
Herkunft, darunter ein `CONFIG_003` (Warning).

**`FlowEvent.config_changed`** reist im Strom `Subscribe` (wie
`RulesChanged`: ein Abonnement je Client, auch ohne Sitzung) mit den
Schlüsseln und, für eine Projektwahl, der Projekt-Kennung. Gesendet von
`SetConfig`, `Projects.save_choice`, `Projects.cleanup` (je Projekt, dessen
Wahl oder Registereintrag fiel), den ändernden Operationen von `LlmServers`,
`LlmKey`, `Egress` und `Agents`, und von `IpcServer::watch_config_file`, das
`config.toml` alle zwei Sekunden an Zeitpunkt und Größe misst (leere
Schlüsselliste: alles kann sich geändert haben). Der Daemon selbst lädt
dadurch nichts neu.

### 4.54 Aus der Umsetzung des Startvorschlags (HUM-536, 2026-11-18)

**Ein Vorschlag, aus der Auflösung des Starts.** `Projects.proposal` nimmt
einen absoluten Ordner oder eine Projekt-Kennung und eine Teilwahl
(`ChoiceValue`, Schlüssel für Schlüssel über der gespeicherten Wahl, ein
leerer Wert nimmt den Schlüssel heraus) und antwortet mit `StartProposal`.
Aufgelöst wird mit `humanitl_ipc::projects::check_for`, denselben Schritten
wie `save_choice` und der Start: Eine Teilwahl, die nicht gälte, ist
`CONFIG_024`. Modus, Backend, Profil und Schreibmodus kommen aus der
Vorbereitung eines `Plan` (`SandboxService::proposal_plan`), mit Profil und
Schreibmodus der Auflösung statt der Wahl eines anderen Clients (`pending`)
oder der laufenden Sitzung. Gespeichert wird nichts.

**Felder** in der Reihenfolge des Bildschirms: `agent` (`agent.adapter`),
`folder_mode` (`sandbox.mode` und `sandbox.work_mode`: `disposable` =
`disposable`+`rw`, `rw` = `direct`+`rw`, `ro` = `direct`+`ro`), `isolation`
(`sandbox.backend` und `sandbox.min_isolation`, seit GitHub #156 je Stufe eine
Option mit ihrem Namen als Wert, `policy`, `namespaces`, `kernel`, von schwach
nach stark: die Stufe des Systems behält ein Backend über dem geteilten Kern
oder nimmt `auto`, `kernel` nennt das VM-Backend, und jede schreibt ihre Stufe
als `sandbox.min_isolation`; die Stufe, die es auf dieser Art System nicht
gibt, steht ohne Paare mit `SANDBOX_034` da; eine gesperrte Untergrenze fällt
aus den Paaren und sperrt das Feld nicht), `ask_mode`
(`hold.ask_mode`), `llm_server` (`llm.server`, die gespeicherten Server),
`profile` (`sandbox.profile`, die Sandbox-Profile, die ein Start fände). Jede
Option trägt die Paare, die `save_choice` nimmt; ein Schlüssel des Felds, der
in den Paaren fehlt, fällt aus der Wahl. `StartProposal.choice` sind die Paare
der Vorgaben. Ein gesperrter Schlüssel steht in keinem Paar, das Feld trägt
die Sperre (`SettingLock`), und jede Option mit anderem Wert ist nicht
wählbar.

**Vorgabe ist die Auflösung, auch wenn sie nicht wählbar ist.** Erreicht die
Vorgabe die Untergrenze nicht oder fehlt ihr etwas, bleibt sie die Vorgabe,
die Option nennt den Grund, und `StartProposal.diagnostics` trägt ihn wie der
Start. Kein Rückfall auf eine andere Option.

**Verfügbarkeit.** Die Stufen aus der Liste der Backends über das Gedächtnis
der Suche (HUM-502) bis zur Frist des Aufrufers (`grpc-timeout`); jeder Befund
eines Backends, auch `DOCTOR_012`, macht seine Stufe unwählbar, eine Stufe, die
die Liste auf diesem System nicht kennt, ist `SANDBOX_045`. Gestartet wird
nichts. Die Wegwerf-Schicht fragt das Backend an einem Plan mit schreibbarem
Ordner (`SANDBOX_030`). Der Agent: die wirksame Quelle (`agents.<id>.source`,
Sperre) bestimmt Vorgabe und Verfügbarkeit, beide Quellen stehen mit Grund da
(Host: `AGENT_001`, Depot: `AGENT_015` ohne Rezept, `AGENT_008` nicht
installiert, `AGENT_009` als Hinweis). Seit #15 ist die Quelle Teil der
Projektwahl (Abschnitt 4.62); ein Start nimmt nie die andere. `upstream`
braucht `egress.proxy`.

**Cloud-Inferenz** je Agent (Konfiguration mit diesem Adapter) und je Server
(neu aufgelöst mit `llm.server` in der Wahl) und für die Vorgabe, über
`humanitl_ipc::cloud::status`.

**CLI.** `humanitl projects proposal [PATH] [--json]`, ohne `PATH` der
aktuelle Ordner; Zeile der Paritätstabelle. Der Fake baut die Felder mit
derselben Funktion (`proposal::build`), jeder Agent vom Host verfügbar, ohne
Depot.

### 4.55 Aus der Umsetzung der Sandbox-Ereignisse im Audit-Log (HUM-477, 2026-11-18)

**Ein Kanal vom Backend in den Ereignisstrom.** `humanitl_core::SandboxNoticeSink`
ist der Kanal, über den ein Sandbox-Backend während einer Sitzung meldet, was
ins Audit-Log gehört; die Meldung ist `humanitl_core::SandboxNotice`. Der Sink
reicht jede Meldung als `FlowEvent::Sandbox { at, notice }` weiter. Der Daemon
baut ihn in `sandbox_notices` (`humanitld`), gibt ihn dem Sandbox-Dienst mit
`SandboxPorts::with_sandbox_notices`, und jeder Plan trägt ihn in
`LaunchOptions::notices` zum Backend. Ohne Sink
meldet das Backend nichts. Die Typen liegen im Kern wie `InterceptPause`, damit
gRPC-Dienst und Daemon sie halten, ohne von einem Adapter abzuhängen.

**Die Meldungen.** `DoorCapped { cap }`: die erste Verbindung über der
Obergrenze der Tür je Start der Sandbox (HUM-467; die `Admission` und ihr
`OnceLock` entstehen mit jedem Plan, ein zweiter Start unter derselben
Sitzungskennung des Audit-Logs meldet wieder); `Admission::note_door` entscheidet
über „die erste", die Meldung geht nur, wenn es diese war. `IsolationChecked {
results }`: jede Prüfung der Kernel-Stufe nach der Host-Prüfung, je Garantie nur
Name (`IsolationCheck::as_str`) und Ergebnis, nie Beleg oder Befund, die Pfade
und Text aus dem Gast tragen können (`launcher::isolation_notice`). Die übrigen
Backends melden heute nichts; ihre Prüfung geht weiter nur an den Client, der
gefragt hat.

**Audit, direkt beim Schreiber.** `sandbox_notices` schreibt jede Meldung
zuerst mit `AuditHandle::record` (Warteschlange des Schreibers, seit HUM-556
begrenzt mit Gegendruck: ist sie voll, wartet der Absender) ins
Log und legt sie erst danach über die Halte-Warteschlange in den Strom. Der Sink
des Audit-Logs (`audit_sink.rs`) übergeht `FlowEvent::Sandbox`: Sein Empfänger
am begrenzten Rundfunk kann zurückfallen (`Lagged`), und der Vermerk der Tür
kommt je Start nur einmal. `DoorCapped` wird die neue Art
`sandbox.door_capped` mit `{ "cap": 64 }`, `IsolationChecked` die bestehende
Art `isolation.check` mit `results` (`check`, `passed`), beides mit der Sitzung
des Daemons (`audit_sink::sandbox_record`).

**Nicht auf der Leitung.** `Subscribe` lässt `FlowEvent::Sandbox` aus; die
Übersetzungen ins Protokoll (`convert::flow_event_to_proto`,
`fake::state::event_to_proto`) geben für sie ein `FlowEvent` ohne `event`
zurück. Kein Feld im Protokoll, keine neue Fassung.

### 4.56 Aus der Umsetzung der Fixe, die `config set` annimmt (HUM-507, 2026-11-19)

**`ChangeSetting` trägt nur Werte, die `humanitl config set` annimmt.** Die
Prüfung ist `humanitl_config::value::check_setting(key, value)`: ein Blatt des
Schemas unter heutigem Namen, `parse_value`, `check_value` und die
Vorgabe-Konfiguration mit genau diesem Wert durch `Config::validate`. Werte,
die erst zur Laufzeit feststehen, baut ein Erzeuger über
`value::change_setting` (kein Fix, wenn die Prüfung ablehnt), `value::reset_fix`
(Vorgabe oder `-`) oder `value::raised` (das Doppelte, höchstens bis zur
Obergrenze der Prüfung). Eine Anleitung („remove NAME", „an absolute path, for
example …") ist kein Wert; sie steht im `why`, und der Befund hat keinen Fix.
Eine Firmenvorgabe, die den Schlüssel sperrt (HUM-534), unterdrückt den Fix
nicht: `config set` lehnt dann mit eigenem Befund ab, der die Vorgabe nennt.

**`EditSetting { key }` öffnet ein Feld, dessen Wert nur der Mensch kennt**
(Zugangsschlüssel, Projektordner, Entscheidungs-Proxy, dessen CA und
Zugangsdaten, Adresse des Modells). Auf der Leitung `FixAction.edit_setting`
(Protokoll 1.50), in Dart `FixAction.editSetting`. Die App öffnet damit
dieselbe Ordnerauswahl oder dasselbe Feld wie zuvor bei einem leeren
`ChangeSetting` (HUM-262, HUM-275, HUM-511); die Kommandozeile druckt
`humanitl llm key set`, `humanitl egress auth set`, die Wahl des
Projektordners oder `humanitl config set KEY <value>`. Ein leeres
`ChangeSetting` eines Daemons vor 1.50 lesen App (`convert.dart`),
Kommandozeile (`cmd::fix_from_proto`) und Aufnahme (`DiagnosticRecord::fix`)
als `EditSetting`.

**Der Test hält beides fest.** `daemon/crates/config/tests/change_setting_fixes.rs`
liest jeden Bau eines `ChangeSetting` im Rust-Quelltext unter `daemon/`
(außerhalb von Testcode) und von `FixAction.changeSetting` unter `app/lib/`.
Literale laufen durch `check_setting`; jede andere Stelle steht mit ihrem
Quelltext und ihren möglichen Werten im Register `SITES` beziehungsweise
`DART_SITES`. Wer einen neuen Fix mit Laufzeitwert baut, nimmt den Seam oder
trägt die Stelle ein. Der Fake (`fake/player.rs`) prüft die Vorschläge einer
Sitzungsdatei beim Lesen genauso.

### 4.57 Aus der Umsetzung des Schließens hinter dem Entscheidungs-Proxy (HUM-555, 2026-11-19)

**`UpstreamError::ProxyClosed` ergänzt 3.2.** Die Liste lautet jetzt
`UpstreamError { Dns, Connect, Tls, PrivateAddress(IpAddr), Timeout,
ProxyClosed }`, auf der Leitung `UPSTREAM_ERROR_PROXY_CLOSED = 6`
(Protokoll 1.51), in Dart `UpstreamError.proxyClosed`, in der Aufzeichnung
und in der `reason:`-Zeile `upstream_proxy_closed`. Gemeint ist genau ein
Fall: Der Weg über einen Entscheidungs-Proxy (`egress.proxy`) stand, die
Anfrage ging hinaus, und die Verbindung endete, bevor ein Kopf der Antwort
kam (`Failed::Closed` in `Upstream::send`: `is_incomplete_message`,
`is_closed`, `is_canceled` oder darunter ein Dateiende oder Abbruch der
Leitung; nie `is_user`, `is_parse`, `is_timeout`). Direkt bleibt derselbe
Abbruch `Connect`, ein unlesbarer Kopf ebenfalls; ein Proxy, der nicht
erreichbar ist, `CONNECT` ablehnt oder `407` sagt, bleibt `Connect` mit
seinem Befund (`PROXY_012` bis `PROXY_014`).

**Der Grund sagt, wo geschlossen wurde, nicht wer genau und nicht warum.**
Ein abfangender Proxy (Burp Suite, mitmproxy) schließt selbst; durch einen
Tunnel, den der Proxy nicht abfängt, kann das Ziel geschlossen haben, und
Humanitl unterscheidet das nicht. Darum nennt die erste Zeile der `502`
beide: `Closed without an answer by the decision proxy or the target behind
it.` (`humanitl_core::block::PROXY_CLOSED_BANNER`), nicht `Blocked by
Humanitl.`; `reason:`, `flow:` und `host:` folgen wie in 3.5. „Drop" und ein
eigener Fehler des Proxys ohne Fehlerseite sehen gleich aus. Der Skill sagt
es nur in der Variante `upstream`.

**Die Aufzeichnung behält den Grund.** `recorded_summary_to_proto` liest
`FlowSummary.upstream_error` aus der Spalte `error` zurück (Teil vor dem
ersten `:`), für jeden `upstream_*`-Grund; vorher war das Feld an einer
geladenen Zeile immer `0`. Im HMAC-Audit-Log steht für einen gescheiterten
Flow weiterhin kein Eintrag.

**Eine Antwort, die der Proxy selbst schreibt, erkennt Humanitl nicht.** Im
Tunnel kommen eigene und weitergereichte Antworten über dieselbe
TLS-Verbindung des Proxys, und kein Merkmal, das alle Proxys teilen,
unterscheidet sie. Seitentexte eines Herstellers („Request was dropped by
user.") werden nicht geraten. Ein „Drop" mit Fehlerseite bleibt deshalb ein
weitergeleiteter Flow mit dem Status der Seite; die Grenze steht in
`docs/SECURITY.md` beim Nachfragemodus `upstream` und in der Anleitung zu
Burp Suite.

### 4.58 Aus der Umsetzung der Lücke im Audit-Log (HUM-564, 2026-11-20)

**Neue Art `audit.events_dropped`.** `data` ist `{ "dropped": u64,
"open_flows": u64 }` (`humanitl_audit::kinds::AuditEventsDropped`): wie viele
Flow-Ereignisse der Sink des Audit-Logs (`audit_sink.rs`) mit
`RecvError::Lagged(n)` verloren hat und wie viele Flows er in diesem Moment
offen hielt. Kein Flow, kein Host, kein Pfad; der Rundfunk sagt nicht, welche
Flows betroffen sind. Der Record steht unter der Sitzung des Sinks ungefähr
dort in der Kette, wo die Lücke entstand (ein `flow.received` eines schon
offenen Flows kann ihm folgen), einer je `Lagged`, auch beim Leeren des Stroms in `AuditSink::finish`. Das synthetische
`FlowEvent::Lagged` der Clients (4.18) ist etwas anderes und bleibt ohne Record.
`RecordKind::NAMES` hat damit 28 Namen.

**Nach einer Lücke fällt nur, wer schweigt.** Bis HUM-564 schloss der Sink bei
jedem `Lagged` alle offenen Flows ab. Jetzt trägt jeder offene Eintrag ein
Zeichen `stale`: Ein `Lagged` schließt die Einträge ab, die es schon trugen
(ein ausstehendes `flow.received` wird noch geschrieben), und setzt es bei
allen übrigen; jedes Ereignis eines Flows (`FlowEvent::flow_id`) löscht es.
Die Tabelle hält so höchstens die offenen Flows zweier Lücken. Die Grenze, die
bleibt, steht in `docs/THREAT-MODEL.md` K-38: Ein Flow ohne Ereignis über zwei
Lücken gilt als verloren; endet er doch, fehlt sein `flow.responded`.

### 4.59 Aus der Umsetzung des gescheiterten Flows im Audit-Log (HUM-565, 2026-11-20)

**Neue Art `flow.failed`.** `data` ist `{ "flow": string, "reason": string }`
(`humanitl_audit::kinds::FlowFailed::of`), der Grund ist
`UpstreamError::reason`, also immer `upstream_*` und derselbe Text wie in der
Zeile `reason:` des `502` an den Agenten (`upstream_dns`, `upstream_connect`,
`upstream_tls`, `upstream_private_address`, `upstream_timeout`,
`upstream_proxy_closed`). Die Sitzung steht im Feld `session` des Records,
nicht in `data`. Nichts von der Anfrage, auch nicht die Adresse hinter
`upstream_private_address`; die bleibt in der Aufzeichnung. Der Audit-Sink
schreibt den Record sofort bei `FlowEvent::Failed`, nicht erst mit
`Recorded`, auch für einen Flow, den seine Tabelle nicht mehr kennt; ein
ausstehendes `flow.received` geht ihm voraus. `FlowEvent::Failed` ist heute
der einzige Weg, auf dem ein Flow scheitert: Ein abgelehnter Übergang
(`PROXY_005`) und ein abgebrochener Handschlag enden als Block des Systems
und stehen schon als `flow.decided` mit `flow.blocked_reason` im Log; ein
Befund am Flow, etwa ein Fehler der Aufzeichnung, lässt den Flow weiterlaufen.
`RecordKind::NAMES` hat damit 29 Namen. Fällt `Failed` selbst in eine Lücke
des Sinks, fehlt der Record: `Recorded` nennt nur den Flow, und das Ereignis
wird dafür nicht erweitert (`docs/THREAT-MODEL.md` K-38).

Seit #145 zählt `session.ended` gescheiterte Flows im Feld `failed`: die
`flow.failed`-Records, die der Sink für die Sitzung geschrieben hat, nicht
die Flows, die der Proxy scheitern sah. Ein `Failed` in einer Lücke
(`audit.events_dropped`) fehlt im Log und in der Zahl; `failed` ist also eine
untere Grenze. Ein `session.ended` von vor #145 trägt das Feld nicht, bleibt
gültig und geht unverändert in den Export; kein Leser setzt `0` ein. Die
Arten der Records und ihre Felder beschreibt diese Datei und
`daemon/crates/audit/src/kinds.rs`, nicht `docs/PROTOCOL.md`, das nur den
gRPC-Vertrag beschreibt.

### 4.60 Aus der Umsetzung von `humanitl go [AGENT]` (#8, vormals HUM-542, 2026-11-22)

**Der Agent ist ein Wort, alles andere sind Schalter.** `humanitl go claude`
startet Claude Code im aktuellen Ordner. Das Wort ist immer eine Kennung aus
`AdapterRegistry::builtin` (`opencode`, `pi`, `claude`, `codex`, `agy`); ein
Ordner gleichen Namens ist kein Agent, den Ordner nennt nur `--dir PATH`.
Eine unbekannte Kennung ist `CLI_004` mit der Liste und Exit 1, bevor
irgendetwas verbindet. Mit einem Wort und ohne `--` bleibt `Start.command`
leer, und der Daemon startet den Agenten mit dem eigenen Start seines
Adapters (Schlüssel, Loopback). Kommt `agent.adapter` aus einer höheren
Ebene als `agent.command` (Band nach `Origin::rank`: Vorgabe, `config.toml`,
Profile, Projekt-Profil, Projektwahl, Umgebung, Kommandozeile), lässt die
Auflösung des Daemons diesen Befehl fallen und nimmt das Vorgabeprogramm des
Adapters (`session::command_follows_the_agent`, Start und Vorschau), mit
Wort im Start wie ohne, etwa unter der Projektwahl `pi` über
`agent.command = ["claude"]` in `config.toml`. Aus derselben Ebene bleiben
beide zusammen; eine Firmenvorgabe auf `agent.command` bleibt immer; das
ausdrückliche `Start.command` berührt die Regel nicht (Nachtrag aus dem
Review). Mit Wörtern nach `--` sind sie Argumente des Agenten
(`humanitl go claude -- --resume` startet `claude --resume`). Ohne Wort
ersetzen die Wörter den Agenten wie bei `humanitl run`. Ein globaler Schalter, der dem Wort oder
einem Ordnerschalter widerspricht (`--agent-adapter`, `--sandbox-mode`,
`--sandbox-work-mode`), ist `CLI_004`; derselbe Wert ist kein Widerspruch.
Eine Firmenvorgabe, die `agent.adapter` sperrt, gewinnt als oberste Ebene
über das Wort.

**Was reist.** Das Wort reist als `agent.adapter` in `Start.cli_overrides`,
seit Vertrag 1.61 ein Schlüssel der Sitzung (`SESSION_OVERRIDE_KEYS`, jetzt
sechs). Er vergrößert nichts, was ein Client auf dem Socket nicht schon
bestimmt: Dieselbe Wahl schreibt `Projects.save_choice` als Projektwahl
dauerhaft (HUM-532), ein Adapter bringt nur mit, was im Binary steht, und
eine unbekannte Kennung lehnt der Start mit `CONFIG_003` ab. `agent.command`
bleibt gesperrt. Ein Daemon vor 1.61 lehnte den Schlüssel mit `CONFIG_003`
ab; der Client sagt dann `CLI_004` mit dem Neustart des Daemons, vor dem
Senden, in jedem Weg mit Werten der Sitzung: Start, `sandbox plan`,
`sandbox image pull` und `projects proposal`
(`cmd::run::agent_reaches_the_daemon`). Damit
erreicht auch der globale Schalter `--agent-adapter` von `humanitl run`
den Daemon, den `run` bis dahin still fallen ließ. `--disposable`, `--rw`
und `--ro` (je höchstens einer, sonst Fehler von `clap`) setzen
`Start.sandbox_mode` und `Start.work_mode` wie die Optionen des Vorschlags
(`disposable`/`rw`, `direct`/`rw`, `direct`/`ro`); `--ro` mit
Wegwerf-Schicht gibt es nicht. `--kernel` setzt `sandbox.min_isolation =
"kernel"` wie `--sandbox-min-isolation kernel` (HUM-489); wo die Stufe
fehlt, steht ihr Befund da (`SANDBOX_045` und andere), nie ein Start auf der
geteilten Stufe.

**Was nicht reist.** Ohne Wort und ohne Schalter bleiben diese Felder leer,
und der Daemon löst mit der Projektwahl auf; für ein neues Projekt ist das
der Vorschlag (HUM-536). `go` ruft `Projects.save_choice` nie: Kein Schalter
ändert die gespeicherte Wahl. Ein Ordner, den `Projects.get` nicht kennt
(`CONFIG_003`), bekommt bis zum Erststart-Bildschirm (#9) eine Zeile
`[humanitl] new project …: starting with the defaults`.

**Der Ordner.** `--dir` gegen das aktuelle Verzeichnis gelesen und
kanonisiert; kein Ordner ist `SANDBOX_006`, neben `--work` `CLI_004`. Ohne
`--dir` gilt ein Wunsch dieses Aufrufs (`--work`, die Variable, eine Datei
aus `--config`), sonst das aktuelle Verzeichnis, nicht der in `config.toml`
gespeicherte Ordner: Für `go` ist der Ordner das Projekt. Der gewählte Ordner
steht als `sandbox.work_dir` unter den Werten der Kommandozeile, damit auch
die Auflösung des Clients sein Projekt-Profil liest und nicht das des
gespeicherten Ordners (Nachtrag aus dem Review).

### 4.61 Aus der Umsetzung von „Schließen hängt ab" (#13, vormals HUM-547, 2026-11-23)

**`terminal.on_close`** (`detach`, Vorgabe, oder `stop`; Typ `OnClose`,
Stufe `advanced`, für Projekt-Profile gesperrt wie jeder Schlüssel unter
`terminal`): Was `SIGHUP` mit der Sitzung von `humanitl go` tut. Gelesen
nur in `go` (`cmd::run::OnSignal::stops`); `humanitl run` stoppt auf
`SIGHUP` immer, `SIGTERM` stoppt auch unter `go`. Gestoppt wird nur, was
dieser Befehl besitzt: die Sitzung, die er gestartet hat, auch wenn er sie
nach `TERM_001` nur noch lesend sieht (Nachtrag aus dem Review, die Regel
von HUM-280 galt bis dahin für jeden Zuschauer); ein reiner Zuschauer
(`sandbox attach --read-only`) und ein zweites `go` stoppen nie, auch nicht
auf `SIGTERM` und gleich was `terminal.on_close` sagt: Sie haben die Sitzung
nicht gestartet (Entscheidung des Besitzers aus dem Review: eine Sitzung der
Oberfläche endet nur mit der bestätigten Handlung). Nach
`SIGHUP` schreibt der Befehl nichts mehr: keine Zeile, kein Aufräumen des
Schirms (`attach`, `TerminalGuard::abandon` des Erststart-Bildschirms), kein
`RESTORE` und kein Bild der Ladeanimation (`Splash::abandon`), kein JSON,
keine Frage und kein Hinweis zu den Änderungen; der Rohmodus geht mit
`tcsetattr` zurück. Ein Terminal, das weg ist (`tcgetattr` antwortet `EIO`),
gilt als `SIGHUP`, auch wenn das Ende der Eingabe oder ein gescheitertes
Schreiben vor dem Signal ankommt (`Ending::or_hung_up`); `sandbox attach`
endet dann weiter mit 0, schreibt aber nichts. Das gilt auch für `run`, das
seine Sitzung stoppt: Ein `eprintln!` auf ein geschlossenes Terminal ist
`EIO` und eine Panik vor `Sandbox(Stop)`.

**Ein zweites `go` im selben Ordner hängt sich an** (`cmd/go/rejoin.rs`).
Ob die Sitzung dort läuft, sagt der Daemon (`Projects.get`,
`ProjectEntry.running`); der Befehl vergleicht keine Pfade. Er hängt sich an
genau die Sandbox, die der Daemon genannt hat (`ProjectEntry.sandbox_id` in
`TerminalInput.Open.sandbox_id`); ist sie inzwischen eine andere, lehnt der
Daemon mit `IPC_006` ab. Nur ab Vertrag 1.62 und nur mit einer genannten
Kennung (`go::rejoin::rejoinable`); davor startet `go` wie vor #13, und der
Daemon antwortet `CLI_005`. Seine Signale stehen vor der
ersten Anfrage (`attach::Signals`) und gehen an den Lauf weiter, wenn er
startet (`Launch::early_signals`). Wörter, Agent und Schalter eines Starts
gelten für die laufende Sitzung nicht; eine Zeile sagt es. Nur an einem
Terminal und ohne `--json`; sonst startet er, und der Daemon antwortet
`CLI_005`. Warten in dem Ordner Änderungen (`ProjectEntry.changes_waiting`),
fragt `go` vor dem Start (`changes::review`).

**`CLI_005` nennt den Weg zur laufenden Sitzung**
(`sandbox::second_start_refused`, öffentlich, damit ein Fake denselben
Befund schickt): Ordner im Text, Fix `humanitl go --dir ORDNER`, wenn sich
der Ordner als ein wörtliches Wort kopieren lässt
(`humanitl_sandbox::summary::literal_word`, dieselben vier Bedingungen wie
`copy_command`), sonst `humanitl sandbox attach`. Die Regel von 4.26 („kein
Anhänge-Befehl, weil es keinen gibt") gilt damit nicht mehr.

**Vertrag 1.62**: `SandboxEvent.Status.terminal_clients` (Feld 25) und
`ProjectEntry.terminal_clients` (Feld 16) zählen die Clients am Terminal des
Agenten, schreibend und lesend, die Terminals weiterer Shells nicht;
`ProjectEntry.sandbox_id` (Feld 17) nennt die laufende Sandbox. Gezählt
wird im `TerminalHub` von `attach` bis zum Fallenlassen der `Attachment`
(`ClientSlot`). Ein Client liest die Felder erst ab 1.62
(`humanitl sessions`, `DaemonInfo.countsTerminalClients`); davor hieße eine
0 nichts. Die Oberfläche (Spiegel-Minor 62) zeigt unter „Running" ein
Abzeichen „No terminal attached"; Schließen von Fenster und Terminalbereich
schickt dort weiter nie `Sandbox(Stop)`.

### 4.62 Aus der Umsetzung der Quelle in der Projektwahl (#15, vormals HUM-554, 2026-11-23)

**Die Quelle ist ein Schlüssel der Projektwahl.** `PROJECT_CHOICE_KEYS` trägt
nach den acht Schlüsseln des Bildschirms `agents.<id>.source` je bekanntem
Agenten (`humanitl_config::agents::SOURCE_KEYS`, aus derselben Zeile von
`known_agents!`). Das Projekt-Profil bleibt für beide Quellen-Schlüssel
gesperrt. Eine Sperre der Quelle (`SourceLock`) hält den Schlüssel aus der
Wahl, mit jedem Wert (`humanitl_config::check_source_lock`, `CONFIG_024`),
beim Speichern und beim Laden für den Start; `projects::check_for` und
`resolve_for` nehmen die Sperre dafür mit.

**Feld `agent_source`** direkt nach `agent`, Schlüssel
`agents.<adapter>.source` des gewählten Agenten, Optionen `host` und `depot`
mit Paaren, Verfügbarkeit und Grund. Das Feld `agent` schreibt zusätzlich zu
`agent.adapter` jeden Quellen-Schlüssel (`ProposalField.keys`), und jede
Option eines Agenten trägt `agents.<id>.source` mit der vorgewählten Quelle in
ihren Paaren: Wer einen anderen Agenten wählt, nimmt die Quelle des bisherigen
aus der Wahl. `StartProposal.choice` nennt jeden Schlüssel einmal. Die Zeile
der Vorgaben nennt die Quelle beim Agenten, nicht als eigenes Feld.

**Vorwahl** (`proposal::preselected`): unter einer Sperre `depot`; sonst
steht eine Quelle fest (`AgentFacts::fixed`), wenn sie in irgendeiner Ebene
gesetzt ist (`agents.<id>.source` oder `agents.source` aus `config.toml`,
Umgebung, Wahl, Firmenvorgabe; für `agents.source` entscheidet die Herkunft
`Resolved::origin`, nicht der Wert, ein ausdrückliches `host` steht also
fest) oder das
Projekt schon eine gespeicherte Wahl hat (auch eine vor #15 ohne Quelle);
dann gilt die wirksame Quelle, wie der Start sie nähme. Nur eine ungesetzte
Quelle eines Projekts ohne gespeicherte Wahl wird umgestellt: `host`, wo der
Agent dort bereitliegt, sonst das Depot, wo er dort bereitliegt. Die
Vorgabe ist also immer der Start, den die gespeicherte Wahl ergäbe.
**Bedeutungswechsel ohne neue Minor:** `AgentSourceOption.selected` und
`ProposalOption.source` nennen seit #15 die für den Bildschirm vorgewählte
Quelle, nicht mehr die wirksame ohne Wahl.

**Agent eines Starts.** Mit `Proposal.cli_overrides` (`humanitl go claude`)
zeigen Felder und Zeile den Agenten des Starts; die Wahl zum Speichern kommt
ohne die Werte der Sitzung, behält aber das Paar `agents.<id>.source` des
gezeigten Agenten, damit der nächste `go claude` aus der gezeigten Quelle
startet.

**Befund mit Ausweg.** `CONFIG_024` einer gesperrten Quelle trägt als `fix`
`humanitl settings`; der Text nennt den Wert der Sperre aus
`agents::Locked::SOURCE`.

**Sperre.** Unter `SourceLock` ist `agent_source` nur lesbar
(`SettingLock`, Herkunft `policy`), `host` nicht wählbar mit `AGENT_010`, und
kein Paar trägt den Schlüssel.

**Kein neuer Vertrag.** Feld und Paare sind Werte der vorhandenen Nachrichten;
der Vertrag bleibt 1.62. CLI-Bildschirm und App zeigen das Feld wie jedes
andere (Name „Source"/„Quelle"); die Hinweise zu den Quellen unter dem
Agenten stehen nur noch bei einem Daemon ohne das Feld.

### 4.63 Aus der Umsetzung des ersten Laufs als RPC (#231, O.2 in #86, 2026-12-17)

**RPC `Onboarding(OnboardingRequest) returns (OnboardingStatus)`**, Minor 70,
mit genau einer Operation je Auftrag, jede antwortet mit dem Stand danach:

- `status` (`OnboardingRequest.Status`, optional mit `level`): die Stufen als
  `SandboxBackendList` ohne Plan, wie `SandboxBackends` sie nennt (dieselbe
  Nachricht, keine Kopie), dazu `recommended`; je Agent aus
  `AdapterRegistry::builtin` ein `OnboardingAgent` mit `presence`
  (`NONE`, `HOST`, `DEPOT`; `DEPOT` geht vor `HOST`), `about`,
  `isolation_unavailable` (`AGENT_023`, ein Hinweis, Fix der
  Installationsbefehl des Adapters) samt `isolation_unavailable_reason` (`NO_RECIPE`, `MACOS`,
  `OWN_KERNEL`, in dieser Reihenfolge geprüft), `login_flow`, `signed_in`
  und `maintenance`; dazu `finished`. `level` ist die Stufe, an der
  `OWN_KERNEL` misst; ohne sie die von `finished`, vorher `recommended`.
- `finish` (`OnboardingRequest.Finish.level`), entschieden von
  `onboarding::plan`: `SANDBOX_056`, wenn kein Backend die Stufe hier startet
  (verfügbar, oder nur `SANDBOX_035` dagegen); dann wird nichts geschrieben.
  Liegt die Stufe unter der, mit der ein Start heute läuft (Stufe des
  gewählten Backends, mindestens die Untergrenze), wird nichts geschrieben,
  und der Vermerk nennt die Stufe von heute. Sonst schreibt `finish` in
  `config.toml` des Nutzers in einem Schreibvorgang, beide Schlüssel über
  denselben Probelauf wie `SetConfig`: `sandbox.backend`, wenn das gewählte
  Backend die Stufe nicht hat oder nicht startet (das erste startbare der
  Stufe in der Reihenfolge der Liste, als `auto`, wenn es das Backend des
  Systems ist), und `sandbox.min_isolation`, wenn die Stufe stärker ist als
  die Untergrenze. Eine Firmensperre eines dieser Schlüssel lehnt ab
  (`AGENT_010`), nichts geschrieben. Das weicht vom Text von #231 ab, der
  nur `sandbox.min_isolation` nennt: `auto` wählt nie das Backend einer
  stärkeren Stufe, und eine gehobene Untergrenze allein ließe jeden Start an
  `SANDBOX_035` scheitern; die Karten aus #156 schreiben im Projekt dieselben
  zwei Schlüssel. Der Vermerk wird nach den Einstellungen geschrieben;
  scheitert er, bleiben sie, und der nächste `finish` schreibt nur noch ihn.
- `reset`: entfernt nur den Vermerk; `config.toml` bleibt Byte für Byte.

**`recommended`**: die stärkste Stufe, mit der ein Start nach `finish`
wirklich läuft (`plan` nimmt sie an und bleibt nicht darunter), nicht unter
`sandbox.min_isolation` der aufgelösten Konfiguration ohne Projekt. Unter
einer Firmensperre der Untergrenze nur deren Wert, unter einer Sperre von
`sandbox.backend` nur die Stufe dieses Backends. `UNSPECIFIED`, wenn keine
startet (`onboarding::recommended`).

**Vermerk** `$XDG_DATA_HOME/humanitl/onboarding.toml`
(`Paths::onboarding_path`) mit `finished_at` (RFC 3339) und `level`
(`policy`, `namespaces`, `kernel`); nie in `config.toml`. Eine Datei, die
sich nicht lesen lässt, zählt als nicht gelaufen.

**`presence`** sucht wie der Start: `locate::search` mit
`Trust::of_this_process()` im `PATH` des Hintergrunddienstes und in den
Programmordnern des Nutzers, nur native Programme in Ordnern, die nur dem
Nutzer gehören; ein absoluter Pfad wird mit `locate::check_program` geprüft.
Gesucht wird das erste Wort von `agent.command`, wenn `agent.adapter` diesen
Agenten nennt, sonst das Programm des Adapters. `DEPOT`, sobald `AgentDepot.version`
gesetzt ist. `status` fragt keinen Anbieter (`Agents.status` ohne
`check_versions`).

**`AgentDescriptor.about`**: ein englischer Satz je Adapter, nur dort; der
Dienst hält keine Übersetzung, der Client zeigt ihn, wie er kommt.

**`AgentMaintenance.progress`**: die letzte abgeschlossene (mit `\n` oder
`\r` beendete), nicht leere Zeile eines laufenden Installations- oder
Updatelaufs (`RunTail::last_line`), bereinigt und maskiert wie `AGENT_011`;
nie die Zeile, die noch geschrieben wird. Leer für Anmeldung und
Konfiguration.

**Älterer Dienst.** `UNIMPLEMENTED` gibt im Client `null`
(`DaemonClient.onboarding`), `CONFIG_003` und `IPC_006` (Dienst ohne
Sandbox) auf `status` liest `onboardingStatusProvider` ebenso als „kein
Stand": Die App zeigt die
Strecke dann nicht und nichts Rotes. Die Kommandozeile bekommt den Aufruf mit
`humanitl setup` (O.5); bis dahin steht er in `daemon/xtask/parity_exempt.toml`.

**App.** `onboardingViewOf` (`features/onboarding/onboarding_status_view.dart`)
wandelt nur um; `onboardingViewProvider` liefert die Ansicht, `null` ohne
Stand. Verdrahtet wird in O.4.

### 4.64 Aus der Umsetzung von Gerätecode und Abbruch einer Anmeldung (#236, Folge von #234, 2026-12-18)

**Minor 71.** Zwei additive Teile am Agent-Depot, kein neuer Befundcode.

**`AgentMaintenance.device_code`** (`AgentDeviceCode { code, address }`,
`address` ein `AgentLoginUrl`): der einmalige Code einer laufenden Anmeldung
mit Gerätecode. Wo er steht, sagt nur der Adapter:
`LoginRecipe.device_code: Option<DeviceCodeForm>` mit `after` (die Wörter
der Zeile davor, ohne Rücksicht auf Groß- und Kleinschreibung), `min_len`,
`max_len` und `evidence`. Gesetzt genau für `LoginFlow::DeviceCode`
(Invariante in `every_registered_agent_keeps_the_invariants`). Gelesen wird
er in `login_url::device_code`: das erste Wort der ersten abgeschlossenen
Zeile nach der letzten Zeile mit `after`, nur Buchstaben, Ziffern und `-`;
die Adresse ist die letzte URL davor. Der Leser der URLs
(`Inner::read_login_urls`) trägt ihn in den laufenden Lauf ein;
`SandboxService::maintenance_runs` bereinigt und maskiert ihn beim Lesen wie
jede Ausgabe eines Laufs (`mask_device_code`) und nennt ihn nur, solange der
Lauf `running` ist. Er steht in keinem Befund und in keiner Log-Zeile.

**`AgentsRequest.cancel`** (Feld 14, `Agent`): bricht den laufenden
Wartungslauf eines Agenten ab (`SandboxService::cancel_maintenance`). Der
Dienst merkt sich den Abbruch je Agent (`Inner::cancelled`), beendet die
Sandbox nur, wenn sie die dieses Laufs ist, und wartet höchstens 30 s
(`CANCEL_WAIT`) auf das Ende. `Inner::accompany_run` prüft den Vermerk nach
dem Ende der Sandbox vor jeder Übernahme: Der Lauf geht samt Arbeitsordner,
nichts wird übernommen, und der Eintrag steht auf
`AgentMaintenance.state = "cancelled"` ohne Befund. Ein neuer Lauf des
Agenten löscht einen alten Vermerk. Ohne laufenden Lauf dieses Agenten,
auch beim zweiten Abbruch und in einem Dienst ohne Sandbox, ändert sich
nichts, und die Antwort ist der Stand ohne Befund; ein unbekannter Agent
ist `AGENT_015`. Den Lauf eines anderen Agenten berührt der Abbruch nie.
Ein Dienst vor Minor 71 antwortet mit `CONFIG_003`.

**CLI.** `humanitl agents cancel <agent>` (Paritätszeile `agents cancel`),
nur gegen 1.71 (`CANCEL_MINOR`, sonst `CLI_004`), Exit 0 auch ohne Lauf. Ein
Terminal, das an einem abgebrochenen Lauf hängt, sagt es in einer Zeile und
endet mit 0. `humanitl agents status` nennt den Code eines laufenden Laufs
in der Zeile des Laufs und in `--json` unter `maintenance.device_code`.
`humanitl setup` und `go` melden an, indem sie das Terminal des Laufs
zeigen; dort steht der Code, wie der Agent ihn ausgab, ohne eigene Zeile.

**App.** `AgentMaintenance.deviceCode` (`AgentDeviceCode`),
`AgentRunState.cancelled`, `AgentsOp.cancel`. Die Zeile einer Anmeldung mit
Gerätecode zeigt `deviceCode.code`, die Adresse des Codes, wenn sie sich
öffnen lässt, sonst die erste offene URL des Laufs. „Später" ruft `cancel`
für einen laufenden Anmeldelauf; eine Ablehnung (älterer Dienst, keine
Verbindung) ändert nichts, die Zeile bleibt zurückgestellt.

### 4.65 Aus der Umsetzung der leichten Form des Stands der ersten Einrichtung (#237, Folge von #234, 2026-12-18)

**Minor 72.** Ein additives Feld, kein neuer Befundcode.

**`OnboardingRequest.Status.light`** (Feld 2, `bool`): die leichte Form von
`Onboarding.status` für das Nachfragen, solange ein Lauf geht. Sie sucht
kein Sandbox-Backend: `backends` und `recommended` kommen aus der letzten
Messung dieses Daemons (`onboarding::LastLevels`, ein Feld des `IpcServer`,
geteilt von allen Antworten). Frisch wie in der vollen Form liest sie alles,
was ein Lauf ändert: die Agenten samt Ort, Anmeldung und Wartungslauf,
`config.toml` und den Vermerk `finished`. Jede volle Antwort (`status` ohne
`light`, `finish`, `reset`) misst neu und ersetzt die gemerkten Stufen; eine
gescheiterte Messung lässt die vorige stehen. **Entschieden:** Ohne gemerkte
Messung, etwa nach einem Neustart des Daemons, misst die leichte Form einmal
und merkt sie sich. Eine Antwort ohne Stufen sähe aus wie „hier startet keine
Stufe", und ein Client, der sich mitten in einer Installation neu verbindet,
fragt in der leichten Form, bevor er die volle liest. Die Stufen der leichten
Form können älter sein als eine Änderung an `sandbox.*` seit der letzten
vollen Antwort; deshalb liest jeder Client die volle Form beim Betreten des
Bildschirms und einmal, nachdem ein Lauf endete. Ein Daemon vor Minor 72
kennt das Feld nicht und misst jedes Mal; kein Client braucht deshalb eine
Versionsschranke. Der Fake misst nichts und antwortet beide Formen gleich.

**Zähler.** `LastLevels::measurements` zählt die Messungen; der Test
`server::tests::the_light_onboarding_status_measures_no_backend` zählt nach
einer vollen und zwei leichten Antworten genau eine.

**CLI.** `setup::status_op` ist die volle Form (Eintritt, Messen an der
Stufe, `go`). Der Bildschirm von `humanitl setup` fragt während einer
Installation einmal je Sekunde in der leichten Form (Zeile `poll`) und,
sobald ein Lauf endet, einmal in der vollen (Zeile `refresh`). Das Ende
erkennt `take_reply` an jeder Antwort, nach der ein anderer oder kein Lauf
mehr läuft, auch an der Antwort auf `install` (fertig oder abgelehnt). Die
Antwort `refresh` erneuert Zeilen und Stufen des Bildschirms.

**App.** `OnboardingOp.poll([level])` ist die leichte Form
(`OnboardingOp.light`). Der Taktgeber des vierten Bildschirms
(`_schedule`) liest mit ihr; jede andere Lesung (Betreten, „Erneut
versuchen", eine Anmeldung, Wiederverbinden) liest die volle. Findet eine
leichte Lesung keinen laufenden Lauf mehr, folgt sofort eine volle, und
deren Antwort gilt; scheitert die volle, gilt die leichte. Kommen während einer Lesung mehrere Bitten um eine
weitere, ist sie nur dann leicht, wenn alle vom Taktgeber kamen.

### 4.66 Aus der Umsetzung der Frage nach Updates der Agenten in der ersten Einrichtung (#223, Folge von #203, 2026-12-18)

**Minor 73.** Zwei additive Felder, kein neuer Befundcode.

**`OnboardingStatus.agent_updates`** (Feld 5, `OnboardingAgentUpdates`):
`mode` ist der wirksame Wert von `agents.auto_update` (`off`, `notify`,
`install`), unter einer Sperre der Firma der gesperrte Wert; `lock` ist die
Sperre als `SettingLock`, wie der Katalog sie nennt
(`onboarding::agent_updates`, über `PolicyLocks::covering`). Je Agent
überschriebene Werte (`agents.<id>.auto_update`) nennt die Frage nicht: Sie
fragt den globalen Schlüssel, den auch die Zeile der Einstellungen schreibt.

**`OnboardingAgent.version_check_hosts`** (Feld 10, `repeated string`):
jeder Host, den die Prüfung der Version erreichen kann, zuerst der von
`LatestVersion::url` (`LatestVersion::host`), dann jeder, zu dem der Dienst
einer Weiterleitung folgt, also die Hosts der Rezepte
(`DepotRecipe::download_hosts`, dieselbe Liste wie in
`AgentUpdates::address`), jeder einmal; leer ohne Versionsquelle. Nur den
ersten Host zu nennen wäre unehrlich gewesen, weil eine Weiterleitung die
Anfrage zu einem anderen Host trägt. **`OnboardingAgent.update_hosts`**
(Feld 11, `repeated string`): die Hosts, die ein Update im Wartungslauf
erreichen kann, aus denselben Rezepten. Der Daemon leitet beide aus dem
Deskriptor ab (`onboarding::version_check_hosts`,
`onboarding::update_hosts`); weder Daemon noch App nennen dafür einen
Agenten. Die App nennt die Hosts der Prüfung immer und die eines Updates,
solange „Zwischen Sessions installieren" gewählt oder gesperrt ist; das
Terminal nennt beide in einer Zeile je Agent.

**Wo gefragt wird. Entschieden:** auf dem Fertig-Bildschirm, nach `finish`,
nicht als eigener sechster Schritt. Erst die Antwort nach `finish` sagt,
welche Agenten eine Kopie in Isolation haben, und die Frage braucht kein
„Überspringen": Wer nichts wählt, behält den Wert, der steht (`off` auf
einem frischen Rechner). Gefragt wird nach jedem Agenten mit Kopie in
Isolation (`presence` `DEPOT`, in der App `installedInIsolation`), egal ob
dieser Lauf ihn gewählt, ausgelassen oder vom Rechner gestartet hat, denn
genau diese Kopien prüft `AgentUpdates::check` in seinen Runden
(`OnboardingView.updateAgents`, im Terminal `update_agents`). Ein
gescheiterter Lauf ohne Kopie steht nicht in der Liste; das Programm auf dem
Rechner hält Humanitl nie aktuell. Ein Daemon vor Minor 73 sendet das Feld
nicht, dann fragt die Strecke nicht.

**Schreiben.** Eine Wahl schreibt sofort `SetConfig agents.auto_update`
(derselbe Weg wie die Zeile der Einstellungen), nur wenn sie vom stehenden
Wert abweicht; `finish` berührt den Schlüssel nie. Eine Ablehnung steht als
ruhige Zeile unter der Frage, der Wert davor bleibt. Keine Wahl schickt eine
Anfrage an einen Anbieter: Der Dienst fragt nur in seinen eigenen Runden
(erste nach zehn Minuten, dann stündlich, je Agent höchstens einmal am Tag).
Unter einer Sperre zeigt der Bildschirm statt der Frage eine Zeile mit dem
gesperrten Wert und der Vorgabe, auch wenn dieser Build den Wert nicht
kennt (dann roh); die Hosts nennt er dann nur, wenn der gesperrte Wert nicht
`off` ist. Ohne Sperre fragt die Strecke nach einem unbekannten Wert nicht.
Die letzte Zeile des Bildschirms sagt unter einer Sperre nicht mehr, dass
sich alles in den Einstellungen ändern lässt, sondern nur der Rest
(`onboardingReadySettingsLocked`).

**App.** `FormKeys.agentsAutoUpdate` steht nicht in `FormKeys.all`: Der
Einstellungsbogen hat kein eigenes Feld dafür, die Zeile kommt aus dem
Katalog. Der Fake nimmt den Schlüssel trotzdem an (`off`, `notify`,
`install`) und antwortet `agent_updates` aus seiner Konfiguration und
`policyLocks`.

**CLI.** `humanitl setup` stellt dieselbe Frage nach „Finish" als eine Zeile
am Terminal (`[o/n/i]`, leer lässt den Wert) und schreibt mit `SetConfig`;
unter einer Sperre nennt es den Wert. Der Weg ohne Bildschirm (`--level`,
`--agent`) fragt nicht und lässt den Wert.

### 4.67 Aus der Umsetzung von „keine eigene Anfrage, Teil 2" (#206, Folge von #204, 2026-12-18)

**Neuer Schlüssel `llm.check_on_setup`** (bool, Vorgabe `false`, Stufe
`basic`, `x-project-scope = denied`, Kategorie `models`, Steuerung
`Switch`, nur in der App (`client = app`, die Einstellungen am Terminal
zeigen ihn nicht), in `config_rpc::FORM_KEYS`): Ob die Einrichtung der App den
gespeicherten Modellserver beim Öffnen von selbst anspricht (die Regel aus
HUM-287). Aus wartet sie auf einen Klick („Contact it", „Check again");
der Schalter ersetzt `llm.endpoint` als Schalter dieser Zeile in der
Tabelle „Requests Humanitl makes on its own" (`docs/SECURITY.md`) und in
`INVENTORY` von `tests/own_requests.rs`. Gelesen nur in der App
(`ConfigValues.llmCheckOnSetup`, `SetupHost._contactNow`); der Daemon liest
ihn nicht. Wie `FormKeys.agentsAutoUpdate` steht `FormKeys.llmCheckOnSetup`
nicht in `FormKeys.all`: Die Zeile kommt aus dem Katalog, der Fake nimmt den
Schlüssel trotzdem an.

**Takt der eigenen Zeitgeber** (`humanitld`, `pace.rs`): Jeder Zeitgeber,
den der Dienst ohne Anfrage startet (Runde der Agent-Updates, täglicher
Aufräumlauf, Wächter über ein ersetztes Programm), nimmt seine Spanne aus
`pace::current().of(..)` und schreibt bei jedem Auslösen eine Zeile
`own timer fired` mit dem `tracing`-Ziel `humanitl::timer` auf Stufe `debug`
und dem Feld `timer` (`agent_updates`, `purge`, `replaced`). Nur ein Bau mit
`debug_assertions` liest `HUMANITL_TEST_PACE` (ein Teiler größer als 1, jede
Spanne höchstens bis `FLOOR` = 10 ms verkürzt); ein Release-Bau läuft immer im
echten Takt. `IpcServer::agent_update_loop` nimmt deshalb erste Runde und
Abstand als Argumente. Ein neuer eigener Zeitgeber folgt demselben Muster,
sonst sieht ihn der End-to-End-Test `no_request_on_its_own` nicht.

**Der Test im Namensraum.** `no_request_on_its_own` startet den Dienst unter
Linux in einem Benutzer- und Netz-Namensraum ohne Privileg, nur mit
Loopback, die Standardroute auf `lo` (IPv4 gewöhnlich, IPv6 lokal); eine
Abhörstelle (`AF_PACKET` auf `lo`) zählt jedes gesendete Paket an eine
Adresse außerhalb von Loopback und jede Frage an Port 53. Der Namensdienst
des Tests lauscht im Namensraum an `127.0.0.1:1053`. Der Test übergibt dem
Dienst `daemon.sock` wie systemd (Deskriptor 3, `LISTEN_FDS=1`, `LISTEN_PID`
über `sh -c 'LISTEN_PID=$$ ... exec'`), damit der Wächter über ein ersetztes
Programm läuft, und zählt dessen Blicke in `TIMERS`. Ohne Namensraum prüft
der Test nur Namen und sagt das; mit gesetztem `CI` scheitert er dann. Er
läuft im Job `rust-test` (`cargo test --workspace`), der
`kernel.apparmor_restrict_unprivileged_userns` vorher auf 0 setzt.

### 4.68 Aus der Umsetzung der Fortschrittszeilen in der Sprache der App (#247, Folge von #238, 2026-12-18)

**Minor 74.** Ein additives Feld mit zwei Nachrichten, kein neuer
Befundcode.

**`AgentMaintenance.step`** (Feld 12, `AgentRunStep`): der Schritt eines
laufenden Installations- oder Updatelaufs als `key` mit `values`
(`repeated AgentRunStepValue`, je `name` und `value`), neben der englischen
Zeile `progress`. Er fehlt, sobald der Lauf nicht mehr geht, und für
Anmeldung und Konfiguration. Die Schlüssel heute: `run_installer` (das
Installationsprogramm läuft in seiner Sandbox, Wert `agent`), `check_files`
(der Dienst prüft Ergebnis, Signatur oder Prüfsummen und Baum, Wert
`agent`) und `store_version` (er legt die Version ab und schaltet auf sie
um, Werte `agent` und `version`). `agent` ist der Name zur Anzeige aus dem
Deskriptor, nie die Ausgabe des Laufs; `version` ist die geprüfte Version
(`version_name_ok`).

**Eine Quelle.** Jeder Schritt ist eine Variante von
`humanitl_sandbox::agent::depot::RunStep`; Schlüssel (`key`), Werte
(`values`) und englischer Satz (`english`) kommen aus demselben `match`.
Die englische Zeile ist im Schritt `run_installer` die letzte abgeschlossene
Zeile des Installationsprogramms, sobald es eine gab (wie seit #231), sonst
und in jedem anderen Schritt der Satz des Schritts (`RunStep::line`).
**Entschieden:** Die Zeile des Anbieters bleibt im Terminal, die App zeigt
für einen bekannten Schritt nur den eigenen Satz. Die Ausgabe eines
Anbieters ist fremder Text in fremder Sprache; sie zu übersetzen ist
unmöglich, sie neben dem deutschen Satz zu zeigen hieße, dass die Zeile
doch Englisch trägt.

**Wo gemeldet wird.** Der Dienst setzt `run_installer` beim Start eines
Laufs (`Inner::remember_first_step`; ein Lauf ohne Schritte nimmt einen
alten heraus), und `MaintenanceRun::commit_reporting` meldet jeden Schritt
der Übernahme, bevor er beginnt: `check_files` vor dem Lesen des Ergebnisses,
`store_version` vor dem Ablegen oder dem Umschalten auf eine behaltene
Version. Eine Version, die schon gilt, meldet kein `store_version`. Ein Lauf,
der scheiterte, meldet keinen Schritt der Übernahme.

**Ein Schritt ohne Schlüssel fällt auf.** Der Test
`run_step::tests::every_step_has_a_key_and_both_texts` geht über ein
Beispiel je Variante (ein erschöpfendes `match` ohne `_` hält die Liste
vollständig) und verlangt einen eigenen Schlüssel aus Kleinbuchstaben und
`_`, einen englischen Satz mit jedem Wert und je eine Zeile
`agentRunStep<Schlüssel in CamelCase>` in `app_en.arb` und `app_de.arb`
mit genau den Platzhaltern der Werte. Auf der Seite der App verlangt
`test/core/ui/agent_run_step_test.dart` für jede solche Zeile einen Zweig in
`agentRunStepText`.

**App.** `agentRunStepText` (`core/ui/agents/agent_run_step.dart`) setzt
einen bekannten Schlüssel aus ARB zusammen; ein unbekannter Schlüssel und
ein Schritt ohne die Werte seines Satzes geben `null`, und
`AgentRunProgressLine` zeigt dann `progress` wie bisher, in Festbreite, weil
er die Ausgabe eines Programms sein kann; einen bekannten Schritt zeigt sie
in der Schrift der Oberfläche. Der vierte Bildschirm der ersten Einrichtung
trägt den Schritt als `OnboardingAgent.progressStep` (nur solange der Lauf
geht), die Karte eines Agenten in den Einstellungen zeigt die Zeile unter
der Zustandszeile eines laufenden Installations- oder Updatelaufs
(Schlüssel `agent-run-progress-<agent>`). Ein Dienst vor Minor 74 sendet
keinen Schritt; dann steht `progress` da.

**Terminal.** `humanitl setup` und jede andere Ausgabe am Terminal drucken
weiter `progress`; den Schritt liest das Terminal nicht.

### 4.69 Aus der Umsetzung von „Vorgabe des Agenten in Vorschau und Cloud-Frage" (#214, Folge von #200, 2026-12-18)

**Kein neuer Minor, kein neuer Befundcode.** Die Leitung bleibt, wie sie
ist; neu ist eine Spalte im Projektregister.

**`projects.last_agent_started`** (Migration
`V14__last_agent_started.sql`, Unix-Millisekunden UTC): der Zeitpunkt des
letzten Starts mit Agent in diesem Projekt. `last_started` bleibt der
letzte Start überhaupt, auch einer mit eigenem Befehl
(`humanitl run -- make test`); `last_agent` und `last_agent_started`
rücken nur bei einem Start mit Agent vor. Der zuletzt benutzte Agent auf
diesem Rechner (`last_started_agent`) ist `last_agent` der Zeile mit dem
spätesten `last_agent_started`, aktuell oder ersetzt. Bis #214 sortierte er
nach `last_started`, und ein eigener Befehl in einem Ordner, der zuletzt pi
startete, machte pi wieder zum zuletzt benutzten, obwohl danach anderswo
Codex lief. Die Migration gibt jeder Zeile mit Agent ihr `last_started`;
ob deren letzter Start ein eigener Befehl war, ist nicht mehr zu erfahren.

**Eine Stelle für die Vorgabe des Agenten.** Start
(`Inner::resolve_start`), Vorschau eines `Plan` (`Inner::plan_config_with`)
und `SandboxRequest.check_cloud_inference` setzen den Agenten, wenn keine
Ebene `agent.adapter` setzt, über `Inner::pick_default_agent`, also
`default_agent::pick` mit dem zuletzt benutzten Agenten. Der Plan lädt ihn
mit der Projektwahl seines Ordners (`plan_project_choice` liefert beides
als `PlanProject`), die Frage nach der Cloud-Inferenz liest ihn vor der
Auflösung aus dem Register (`Inner::last_used_agent`). Ein Register, das
sich nicht lesen lässt, ist dort der Befund wie beim Start. Die
gespeicherte Projektwahl lädt die Frage nach der Cloud-Inferenz weiterhin
nicht; sie prüft den Start, wie die Anfrage ihn nennt.

### 4.70 Aus der Umsetzung der abgelehnten Codes einer Anmeldung (#268, Folge von #264, 2026-12-21)

**Erklärt im Adapter.** `LoginRecipe.rejections` nennt je Agent die Zeilen,
mit denen er einen eingefügten Code ablehnt (`SignInRejection`: ein Stück
der Zeile, Grund, nächster Schritt, Beleg mit Version und Datum), so wie
`hosts` die Anmeldehosts nennt. Claude Code hat zwei, in der VM mit 2.1.352
und 2.1.353 gemessen: „doesn't look like the full code" (`incomplete`,
`paste_again`; die Eingabe bleibt offen) und „code wasn't accepted"
(`not_accepted`, `new_sign_in`; die Eingabe wartet auf Enter). Ohne
Erklärung erkennt der Dienst nichts; unbekannte Ausgabe bleibt verborgen.

**Erkannt im Leser der Anmeldung.** `login_url::RejectionScan` liest jedes
Stück der Ausgabe ganz, zusammen mit dem Ende der Stücke davor (höchstens
4 KiB), und kürzt erst danach; so geht weder eine Zeile verloren, die über
zwei Stücke reicht, noch ein Treffer vorn in einem Stück über 4 KiB. Gelesen
wird ohne
Escape-Folgen, ohne Leerraum, ohne Unterschied der Groß- und
Kleinschreibung und mit typografischem Apostroph als `'`. Eine gefundene
Ablehnung ist verbraucht: Erst eine neue Zeile des Agenten zählt wieder.
Der Leser sieht die Ausgabe nach dem Fänger eines Tokens, also maskiert.

**Vertrag (Minor 75).** `AgentMaintenance.sign_in_rejection` mit
`AgentSignInRejection { reason, next, count }`: `reason` ist `incomplete`
oder `not_accepted`, `next` ist `paste_again` oder `new_sign_in`, `count`
zählt die Ablehnungen des Laufs ab 1. Weder die Zeile noch der Code gehen
in den Stand, in kein Log und in keinen Befund. Die Ablehnung bleibt nach
dem Ende eines gescheiterten und eines abgebrochenen Laufs stehen und fehlt
nach einer gelungenen Anmeldung. Ein Client nimmt einen unbekannten Grund
als „nicht genommen" und einen unbekannten Schritt als `new_sign_in`, denn
ein neuer Lauf nimmt immer einen Code.

**Erste Einrichtung.** Unmittelbar vor der Übergabe liest der Gang den Lauf
leicht neu (`OnboardingOp.poll`) und merkt sich dessen Zähler
(`OnboardingSession.rejectionCounts`), damit eine Ablehnung des vorigen
Codes, die die letzte Lesung noch nicht kannte, nicht diesem gilt; scheitert
die Lesung, gilt der Zähler der letzten. Steigt der Zähler danach, ist das
die Antwort auf diesen Code (`OnboardingHandOver.rejected`), sofort und
nicht erst nach der Frist von #264, auch wenn der Lauf vor der nächsten
Lesung schon endete. Läuft er noch, steht die Zeile wieder als offene
Anmeldung mit Grund und Schritt in der Sprache der Oberfläche
(`agentSignInRejected*`); ist er vorbei, nennt die beendete oder
gescheiterte Zeile denselben Grund (Schlüssel `…-rejected`), mit einer
neuen Anmeldung als Schritt, denn in den beendeten Lauf geht kein Code
mehr. Bei `paste_again` bleibt das Feld mit dem
abgelehnten Code zur Berichtigung, und der berichtigte geht in denselben
Lauf. Bei `new_sign_in` gibt es kein Feld, das in eine Eingabe schriebe, die
nur noch auf Enter wartet, sondern „Erneut anmelden" und „Später":
„Erneut anmelden" bricht den Lauf ab (`Agents(cancel)`) und startet einen
neuen mit neuer Seite. Entschieden gegen Enter: Die Meldung verlangt einen
neuen Code („Sign in again to get a new code"), der alte Code gehört zur
Seite des alten Laufs, und nach Enter war der Lauf in der Messung zu Ende;
ein neuer Lauf ist der Weg, der unabhängig davon trägt, was Enter in einer
Version tut. Scheitert der Abbruch, steht die Zeile wieder mit der
Ablehnung und dem Befund darunter, nie wartend ohne Weg; ein Fehler ohne
Befund gibt die Knöpfe ebenso frei (`finally`).

**Das Feld behält den Code.** Seit #268 vergisst das Feld einen übergebenen
Code nicht mehr; während der Prüfung bleibt die offene Anmeldung verborgen
im Baum (`Visibility` mit `maintainState`), damit Feld und Code bleiben. Es
geht erst mit der offenen Anmeldung, also wenn der Agent angemeldet ist oder
die Zeile die Anmeldung verlässt.

**Einstellungen und Terminal.** Die Karte eines Agenten zeigt Grund und
Schritt unter einer laufenden Anmeldung (Schlüssel
`agent-run-rejected-<agent>`), bis der Lauf endet oder eine spätere
Ablehnung sie ersetzt. Anders als die erste Einrichtung blendet sie sie nach
einem berichtigten Code nicht aus: Der Code geht dort durch das Terminal der
Sitzung, nicht durch die Karte, die Karte sieht also keine Übergabe, nach
der die Ablehnung einem älteren Code gälte. `humanitl agents status` nennt
sie in der Zeile des Laufs und als `sign_in_rejection` in `--json`. Endet
eine Anmeldung nach einer Ablehnung, gescheitert oder abgebrochen, sagt
`humanitl agents login` nach den Zeilen des Agenten in einer eigenen Zeile
den Grund mit dem Befehl für eine neue. `humanitl setup` zeigt das
Terminal des Laufs auf eigenem Bildschirm, dessen Zeilen beim Zurückkehren
verschwinden; deshalb liest es danach den beendeten Lauf und setzt Grund und
Weg (Enter für eine neue Anmeldung, den ganzen neuen Code kopieren) in die
Zeile des Agenten, statt der allgemeinen Ablehnung `AGENT_009`. Eine neue
Anmeldung nimmt die Zeile wieder weg.

**Exit-Code eines Abbruchs.** Ein Terminal an einer abgebrochenen Anmeldung
endet weiter mit 0, auch nach einer Ablehnung: So legt es 4.64 (#236) fest
und `docs/cli.md` beschreibt es; geändert wird das nur mit einem eigenen
Issue.

### 4.71 Aus dem Entfernen der Isolationsstufe mit Podman (#297, ADR-0031, 2026-12-22)

**Zwei Stufen unter Linux.** `sandbox.backend` kennt `auto`, `bwrap`, `qemu`
und unter macOS `seatbelt`. Der Adapter, `sandbox.podman.*`, das Ziehen von
Abbildern samt `humanitl sandbox image`, `--podman-runtime` und die
Diagnosen `SANDBOX_037` bis `SANDBOX_040`, `SANDBOX_043` und `SANDBOX_044`
sind entfallen; ihre Nummern werden nicht wieder vergeben.

**Lesen ja, starten nie, schreiben nie.** `podman` ist
`SandboxBackendName::Removed`: Es lädt aus jeder Ebene, damit Einstellungen,
App und Doctor aufgehen. Jeder Start und jede Vorschau endet mit
`SANDBOX_057`, bevor etwas entsteht (`humanitl_sandbox::refuse_removed_level`,
im Daemon und in den Befehlen, die selbst planen); `config set`, `SetConfig`
und die Projektwahl lehnen den Wert ab. Die Liste der Backends antwortet
weiter und wählt keines, der Vorschlag eines Starts lässt das Feld Isolation
leer, und der Doctor trägt die rote Zeile `isolation_level`.

**Der Fix rät nie.** Er schreibt den Namen eines Backends, nie `auto`: das
Backend des Systems, oder `qemu`, sobald `sandbox.min_isolation = "kernel"`
gilt oder ein Rest `runtime = "krun"` eine Kernel-Grenze verlangte. Hält eine
Umgebungsvariable den Wert, ist er ein `SetEnv`, hält ihn die Projektwahl, der
Befehl `humanitl settings --project ORDNER`. Verlangt etwas einen eigenen Kern,
den es auf dem System nicht gibt, nennt er keinen Wert. `CONFIG_023` folgt
derselben Regel (`value::fix_above_minimum`).

**Ersetzt wird nur durch eine Wahl.** `Projects.proposal` löst eine Projektwahl
mit der entfallenen Stufe ohne `sandbox.backend` auf, lässt das Feld Isolation
leer, behält `sandbox.min_isolation` der Wahl und trägt `SANDBOX_057`;
`save_choice` lehnt mit demselben Befund ab, solange die gespeicherte Wahl die
Stufe nennt und die neue kein Backend. `Onboarding.finish` lehnt ohne
`level_chosen` ab, vor jeder anderen Prüfung, und schreibt mit einer Wahl das
Backend beim Namen (`onboarding::plan_finish`). Clients raten nicht:
„Überspringen", `setup --skip` und das Bereitmachen vor `humanitl <agent>`
schicken das Feld nicht.

**Reste unter `sandbox.podman`** sind abgelöste Schlüssel (`alias::RETIRED`,
`CONFIG_005`). Nur die Laufzeit konnte eine Stufe verlangen: `krun` aus jeder
Ebene des Menschen und jeder Wert aus der Umgebung ist `SANDBOX_057`, solange
`sandbox.backend` auf `auto` steht. `krun` aus Umgebung oder Kommandozeile
gilt für genau diesen Start und wird auch neben einem genannten Backend ohne
eigenen Kern abgelehnt. Als Schlüssel eines Starts ist sie
`CONFIG_003`.

**`sandbox.min_isolation` ist unverändert.** Seine Werte nennen eine Grenze,
kein Programm. Podman erfüllte `policy` und `namespaces`, nie `kernel`; kein
gespeichertes Minimum erfüllt jetzt etwas Schwächeres als vorher.

**Protokoll 1.80.** `AgentConfigChange.unchecked` (6) nennt, warum eine Datei
eines Konfigurationslaufs nicht nach Schlüsseln durchsucht ist, die Befehle
ausführen: `unknown_format`, `not_parsed` oder `not_read`. Ein Client sagt es
bei der Datei und behauptet über sie nichts anderes. `AgentMaintenance.config_proposal`
(14) steht für genau die wartenden Änderungen; `config_accept` schickt es in
`AgentsRequest.Agent.config_proposal` (2) zurück, und ohne es oder für andere
Änderungen antwortet der Daemon `AGENT_019`. `AgentMaintenance.config_dir` (15)
nennt den Ordner der wartenden Dateien. `AgentConfigChange.command_keys_omitted`
(7), `AgentMaintenance.config_changes_omitted` (16) und
`AgentDepot.config_files_omitted` (29) zählen als `AgentConfigOmitted`, was
eine zu lange Liste auslässt: Dateien, davon solche mit Schlüsseln, die Befehle
ausführen, diese Schlüssel und ungeprüfte Dateien. Fehlt eine Datei mit solchen
Schlüsseln oder in einer gezeigten Datei ein solcher Schlüssel, antwortet der
Daemon auf `config_accept` mit `AGENT_019`. Ohne `config_proposal` kommen die
Änderungen von einem Daemon vor 1.80: Ein Client bietet keine Übernahme an, sagt,
wie der Hintergrunddienst neu startet, und lässt das Verwerfen offen.

**Protokoll 1.79 (GitHub #320).** `AgentDepot.uses_model_server` (28) und
`OnboardingAgent.uses_model_server` (14): Eine Sitzung des Agenten nutzt den
eingerichteten Modellserver. `AgentDepot.uses_stored_key` (30) und
`OnboardingAgent.uses_stored_key` (15): Sie nutzt beim eigenen Anbieter einen
hinterlegten Zugangsschlüssel. In beiden Fällen fehlt keine Anmeldung, und nie
gelten beide zugleich. Die Regel steht nur in
`humanitl_sandbox::agent::inference::sign_in_need`: Sie urteilt nach dem Ziel
der Inferenz und dem Schlüssel, den die Sitzung bekommt. Die Adresse des
Anbieters selbst ist kein eigener Modellserver; ohne Schlüssel braucht sie eine
Anmeldung. `agents.<id>.inference = "own"` geht vor. Gefragt wird die
Einstellung, nie das Netz. `logged_in` und `signed_in` bleiben die gespeicherte
Anmeldung; ein Client fragt „fehlt eine Anmeldung?" immer mit allen drei Feldern.

**Protokoll 1.78 (GitHub #321).** `OnboardingAgent.starts` (13) nennt je
Quelle, `host` und `depot`, die Stufen, auf denen der Agent hier startet, ob er
da ist und warum ihn „Eigener Kernel" nicht trägt. Die eine Regel dazu steht in
`humanitl_sandbox::agent::depot::own_kernel`; Startauswahl, Vorauswahl, erster
Lauf und die Ablehnung eines Starts (`AGENT_015`) fragen sie, und den Schritt
am Ort des Werts nennt `humanitl_ipc::own_kernel`. Welche Distribution ein
Paket der Stufe hat, steht in `Package::offered`
(`crates/sandbox/src/qemu/prerequisites.rs`).

**Protokoll 1.77 (GitHub #312).** `Header.hidden_length` (3) und
`Header.hidden_unusual` (4) sagen, wie viel hinter den Punkten einer Kopfzeile
mit Zugangsdaten steht und ob das ungewöhnlich viel ist. Der Dienst rechnet
beides, ein Client zeigt es nur und schickt es nie zurück. Der Bericht des
Doctors trägt die Zeile `recording`, solange `RECORDER_006` gilt.

**Protokoll 1.76.** `SandboxRequest` 11 und 12, `SandboxEvent` 13 und 14,
`SandboxBackend` 6 und `MountMode` 9 sind `reserved`; neu sind
`OnboardingRequest.Finish.level_chosen` (2) und `OnboardingStatus.removed_level`
(6). Das ist die zweite
Ausnahme der Regel 2 in `docs/PROTOCOL.md` 4. Eine ältere App bekommt auf das
Ziehen eine Momentaufnahme und auf die Wahl der Stufe `SANDBOX_057`; eine
neue App an einem älteren Dienst zeigt den fremden Namen ohne eigene Karte.

**Kopplung.** Die Regel `podman` in `tools/check_coupling.py` bleibt: Sie
zählt den Namen jetzt außerhalb der Stellen, die eine alte Wahl ablehnen.

### 4.72 Aus dem Node.js, das für einen Agenten zu alt ist (#307, 2026-12-22)

**Die Regel kommt aus dem Paket.** `humanitl_sandbox::agent::node` vergleicht
`engines.node` des npm-Pakets mit dem `node`, das eine Sitzung findet. Eine
Tabelle mit Versionen gibt es nicht. `Range::parse` liest höchstens 256
ASCII-Zeichen und nur Zahlen und die Zeichen der npm-Bereiche; was es nicht
ganz liest, ist unbekannt und hält nichts auf. Aus dem Text des Anbieters
kommt nichts in einen Befund außer geparsten Zahlen. Zu alt heißt: außerhalb
des Bereichs, und eine neuere Version läge darin. Ein Node.js über dem Bereich
hält nichts auf.

**Das Node.js ist gemessen.** `HostSearch::of_session` sucht im `PATH` der
Sitzung (`sandbox.env.PATH` vor dem Profil) über den Ordnern ihres Profils;
`SessionNode::measure` startet genau dieses Programm mit `--version`, leerer
Umgebung, fünf Sekunden Frist und höchstens 4 KiB Antwort und merkt sich die
Antwort, auch eine ausgebliebene, eine Minute lang für die unveränderte Datei.
Vom installierten Agenten läuft dabei nichts auf dem Host.

**Auf dem Host startet nur, was allein root ändern kann** (4.73, `node/host.rs`):
`HostNode` ist der einzige Wert, den die Frage annimmt, und er entsteht nur für
eine Datei, die samt jedem Ordner darüber root gehört und in die weder Gruppe
noch andere schreiben dürfen; unter macOS auch für Homebrew, nie im
Projektordner oder in `mounts.extra_rw`. In der gehärteten Unit ist root nicht
abgebildet und erscheint als Überlaufkonto; dort gilt die Regel nur unter
`/usr`. Ein leerer, relativer oder nach `/work` führender Eintrag, ein Ordner
des Nutzers mit einem `node` und einer ohne Einhängung vor dem ersten Treffer
machen die Antwort
`Unknown`, auch statt `Missing`. Ein lesbarer Ordner ohne `node` zählt nicht,
wer auch immer hineinschreiben darf (`/usr/local/bin` älterer Debian). `Unknown` startet nichts und hält nichts auf.
Tests sagen eine Version mit `tell_version`; ein Release-Bau hat die Funktion
nicht, und `tests/node_tell_version.rs` hält sie in Tests.

**Vor einer Installation** und nur bei gemessenem Node.js
(`HUMANITL_VENDOR_NODE=known`; sonst wählt npm wie bisher selbst) fragt `VENDOR_RUN_SCRIPT` in der Sandbox des Laufs
die Registry (`npm view`, dieselbe Adresse wie die Installation, ohne
Wiederholung, nach einem Fehlschlag kein zweites Mal) und legt
`npm-releases.json` und danach `npm-release.json` in den Arbeitsordner. npm 12
antwortet auch für eine einzelne Version mit einer Liste; eine Liste mit genau
einem Eintrag gilt. Installiert wird die genannte Version ausdrücklich
(`paket@version`), denn npm nähme sonst womöglich eine ältere, die passt. Der
Dienst liest sie während des Laufs (`NodeGate::look`) und beendet ihn;
`commit_reporting_at` entscheidet noch einmal, vor dem Exit-Status, und zuletzt
am `package.json` des Baums. Keine Antwort ist kein Fehler. Verworfen wird nur,
was die Sandbox meldet, nachdem der Dienst sie beendet hat.

**Codes.** `AGENT_024` für ein zu altes Node.js, `AGENT_006` auch für eine
isoliert installierte Kopie ohne jedes Node.js. Gibt es keine behaltene
Fassung, die läuft, nennt der Befund `humanitl agents update <id>`, das in der
Registry nach einer sucht. Den Satz schreibt
`node::finding` an einer Stelle; die App liest daraus nur die beiden Zahlen
(`nodeVersions`), weil der Satz selbst Englisch hinter „Details" steht.

**Erste Einrichtung.** `OnboardingAgent.cannot_start` (Feld 12, additiv in
Minor 76) trägt `AGENT_024` oder `AGENT_006` der isoliert installierten
Fassung aus `Agents.status`. App und `humanitl setup` zeigen die Zeile dann als
gescheitert, auch mit gespeicherter Anmeldung. In der App führen beide Codes in
den Schritt „Installieren" (`installCodes`); für ein Programm dieses Rechners
stehen sie über den Schritten.

### 4.73 Welche Programme dieses Rechners Humanitl selbst startet (2026-12-22)

**Eine Regel an einer Stelle.** `humanitl_config::host_program` hält sie für den
Hintergrunddienst und die Kommandozeile. `HostProgram` entsteht nur für eine
Datei, die samt jedem Ordner darüber root gehört und in die weder Gruppe noch
andere schreiben dürfen, Verweise aufgelöst; die beiden Ausnahmen (Homebrew,
gehärtete Unit) stehen im Modul. `Writable::Unknown` sagt, wer die Ordner einer
Sandbox nicht kennt; dann zählt Homebrew nicht. `HostProgram::command` ist der
Aufruf: leere Umgebung, Ordner `/`.

**Die Fassung eines Agenten** (`AgentFacts::Found.version`, `AgentVersion`)
kommt aus Dateien (`node::version_in_files`: `package.json` des npm-Pakets oder
der Name der Programmdatei), sonst von einem nativen `HostProgram`, sonst ist
sie `NotChecked`. Das ist grün und hat keinen Befund. Ein Skript des Systems
wird nicht gefragt, weil es weitere Programme startet.

**Werkzeuge des Systems** (`humanitl_config::system_tool`) sind, was Humanitl
startet, ohne dass ein Mensch es nennt. `find_tool` (oder `first_tool` über
ganze Pfade) geht den Suchpfad der Reihe nach durch und nimmt das erste
Programm, das das Konto dieses Prozesses nicht ändern kann: weder der Ordner
des Namens noch die Datei noch etwas auf dem Weg gehört ihm, ist für alle oder
für eine seiner Gruppen schreibbar (Rechte und `getgroups`, nicht `access`).
Eine POSIX-Zugriffsliste zählt als schreibbar, sobald das Gruppenbit (ihre Maske)
es erlaubt; in einem Ordner mit Sticky-Bit zählt die Gruppe nicht, aber der
Eintrag muss dem Besitzer des Ordners gehören. Einen Rückfall gibt es nicht;
`NoTool::note` nennt das übergangene Programm für den Befund, als root sagt es
stattdessen `AS_ROOT`, und der Befund schlägt kein Paket vor. Der Treffer ist ein
`SystemTool`, kein `PathBuf`, und trägt den Ort des Namens, nicht das Ziel des
Verweises; `SystemTool::passed_over` nennt ein früheres, das nicht zählt.
Der Rückfall eines Backends (`Backend::fallback`) hat keine Fassung; was von ihr
abhinge, beantwortet der Befund der Suche (`Backend::because`).

**Aufrufe.** `SystemTool::command` hat eine leere Umgebung; was ein Werkzeug
braucht, kommt einzeln dazu (in der Kommandozeile `cmd::hand_on`). Startet ein
Werkzeug ein weiteres über den Namen, bekommt es dessen ganzen Pfad aus
`find_tool`, oder Humanitl erledigt den Schritt selbst (das gzip eines Archivs).
Neuer Code nimmt diese Suche; `sandbox/tests/node_tell_version.rs` lehnt jeden
Start ab, der weder einen ganzen Pfad als Literal nennt noch in einer Datei der
kurzen Liste dort steht. Editor und App kommen aus dem Suchpfad des Menschen.

**Attrappen in Tests** gehen nie über den Suchpfad allein:
`SystemTool::stand_in(pfad)` für ein einzelnes Programm, `stand_ins_in(ordner)`
für eine Suche in diesem Prozess, `HUMANITL_TEST_TOOLS` für einen gestarteten.
Ein Release-Build hat keines davon.
