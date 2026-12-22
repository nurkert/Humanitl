# Humanitl — Backlog: von Null zum MVP

> Stand: 2026-09-02. Ergebnis aus Recherche (Isolation, Proxy-Engines, Flutter-Stack, Agent-Runtime, UX-Referenzen) und einer internen Review-Runde mit sechs Perspektiven (Security-Skeptiker, Pragmatischer Staff Engineer, Flutter/UX-Lead, Visual Designer, Usability-Kritiker, plus die Recherche-Synthese). Quellen am Ende.

---

## 0. Kurzfassung

**Was Humanitl ist.** Eine Linux-Desktop-Anwendung (Flutter), die einen KI-Coding-Agenten (zuerst OpenCode) in einer Sandbox startet, in der der Agent nur mit einem lokalen LLM im LAN und mit einem moderierenden Proxy sprechen kann. Jede andere Anfrage ins Netz wird angehalten, im UI angezeigt (Header, Parameter, Body, Domain-Kontext), kann editiert oder pseudonymisiert werden, und geht erst nach Freigabe raus. Regeln (allow / block / ask) reduzieren den Lärm. Alles wird aufgezeichnet.

**Der Sicherheitssatz.** Die Sandbox hat kein Netzwerk-Interface, es gibt keinen Weg nach draußen, und der Kernel verweigert jede Socket-Familie außer Loopback-TCP. Ihre einzigen Ein- und Ausgänge sind das Projektverzeichnis `/work` und genau ein Unix-Socket zum Proxy. Jedes Byte auf diesem Socket ist entweder eine von dir freigegebene HTTP-Anfrage oder ein Aufruf an den deklarierten LLM-Host, und beides wird aufgezeichnet.

**Getroffene Grundentscheidungen.**

| Thema | Entscheidung |
|---|---|
| UI | Flutter 3.47.2 (Pin `app/.fvmrc`, folgt dem neuesten stabilen Stand), Widget-Vokabular in `packages/ui` auf `shadcn_flutter`, riverpod 3, feature-first |
| Daemon | Rust, ein statisches Binary `humanitld`, systemd user service |
| Proxy-Engine | hudsucker (hyper 1 + rustls + rcgen), MITM mit eigener CA pro Installation |
| Sandbox MVP | bubblewrap `--unshare-all` + Unix-Socket-Bridge + seccomp (Muster von Claude Code `sandbox-runtime` und OpenAI Codex CLI) |
| IPC | gRPC über Unix Domain Socket, Proto ist der versionierte Vertrag |
| Default-Policy | `ask`. Timeout konfigurierbar, bei Ablauf `block`, nie `allow` |
| MVP-Scope Moderation | Nur Requests werden angehalten. Responses werden aufgezeichnet |
| Sprache | Englisch + Deutsch ab Tag eins (ARB) |
| Lizenz | GPL-3.0 (bereits im Repo) |

**Aufwandsschätzung MVP.** Solo, stark KI-unterstützt: 50 Arbeitstage netto als Untergrenze (38 aus der Review plus CLI, Profile, Settings-Screen, Diagnostics, Agent-Briefing, Meta-Endpoint, Doctor, LLM-Discovery, Ein-Klick-Installation, Pseudonym-Rücktausch), realistisch 50 bis 80 Tage, weil neun Teilsysteme in zwei Sprachen mit Low-Level-Anteil (Namespaces, seccomp, PTY, TLS-MITM) zusammenkommen. Geplant als 6 Sprints à 2 Wochen; wenn ein Sprint sein Demo-Skript nicht schafft, rutscht er, nicht der Inhalt. Sprint 5 ist Puffer.

---

## 1. Vision und Prinzipien

### 1.1 Problem

Lokale LLMs werden stark genug für echte Arbeit, wissen aber immer weniger selbst und müssen nachschlagen. Ein Agent mit Internetzugriff kann sensible Daten aus dem Projekt in eine Anfrage packen und nach außen schicken, sei es durch Prompt Injection, ein bösartiges Paket oder ein manipuliertes Modell. Heute bleibt nur: kein Internet. Humanitl macht Internet möglich, aber unter menschlicher Kontrolle, nachvollziehbar und aufgezeichnet.

### 1.2 Zielnutzer

Professionelle (Designer, Entwickler, Berater), die Kundendaten verarbeiten und DSGVO-Pflichten haben. Nicht zwingend Security-Experten. Sitzen live daneben, sind aber auch mal fünf Minuten weg.

### 1.3 Prinzipien

1. **Physik statt Vertrauen.** Der Agent kann nicht raus, weil kein Weg existiert, nicht weil er sich an `HTTP_PROXY` hält. Tools, die den Proxy ignorieren, scheitern (fail-closed).
2. **Etablierte Bausteine.** bubblewrap, seccomp, hyper/rustls, SQLite, systemd. Nichts Eigenes, wo Bewährtes existiert. Die Sicherheitsargumentation muss in drei Sätzen erklärbar und per Klick prüfbar sein.
3. **Ehrlich über Grenzen.** Der LLM-Kanal und `/work` sind deklarierte Seitenkanäle, werden im UI gezeigt, nicht versteckt.
4. **Schön und intuitiv.** Ruhiger Kontrollraum, nicht Hacker-Tool. Farbe bedeutet Zustand, nie Dekoration. Entscheidungen inline, nie modal.
5. **Saubere Codebasis.** Klare Modulgrenzen, typisierte IDs, Zustandsautomat für den Request-Lebenszyklus, Tests auf jeder Ebene, Erweiterungspunkte von Anfang an als Traits/Interfaces.
6. **Erweiterbar, aber später.** Plugins werden nicht im MVP gebaut, die Architektur lässt sie aber ohne Umbau zu (siehe Abschnitt 6).
7. **Das Tool leitet an.** Jeder Zustand, der nicht grün ist, trägt einen Grund in Klartext und eine Aktion, die ihn behebt. Kein Fehler ohne „Warum" und „Was jetzt". Das gilt für Sandbox-Start, TLS-Ablehnung, Timeouts, fehlenden Daemon, unerreichbaren LLM-Server, ungelöste Findings und Regel-Konflikte gleichermaßen.
8. **Wenig tun müssen, viel tun können.** Progressive Disclosure. Der Standardweg braucht drei Entscheidungen (LLM-Server, Projektordner, Start). Dahinter ist alles konfigurierbar: Agent, Sandbox-Profil, Mounts, Env, Netzwerkpfad zum LLM-Server, gespeicherte und temporäre Regeln, Timeouts, Detektoren, Katalog. Eine Konfigurationsquelle (TOML plus YAML-Regeln) speist UI und CLI gleichermaßen, das UI ist nie der einzige Weg.
9. **It just works.** Der Standardweg ohne Flags funktioniert: `humanitl run` nimmt das aktuelle Verzeichnis, den gefundenen LLM-Server und OpenCode aus dem PATH. Ein Paket installiert alles, der Erststart aktiviert den Hintergrunddienst mit einem Klick, `humanitl doctor` prüft die Maschine und liefert pro Zeile einen Fix. Fehlendes wird angeboten, nie nur gemeldet.
10. **CLI ist erstklassig.** `humanitl run` in einem Verzeichnis startet eine isolierte Agent-Instanz auch ohne UI. Das UI ist ein Client des Daemons, kein Gatekeeper.

---

## 2. Entscheidungen (ADR-Kurzform)

Jede Entscheidung hat eine eigene, ausformulierte Datei unter [`docs/adr/`](docs/adr/README.md) (Index dort). Hier die Zusammenfassung mit Begründung. Das Architektur-Leitbild (Schichten, Ports, Code-Sparsamkeit, Agent-Bewusstsein) steht in `docs/ARCHITECTURE.md`. Die ausgearbeiteten Issue-Spezifikationen liegen unter `backlog/sprint-N.md`, die gemeinsamen Namen in `backlog/CONVENTIONS.md`.

### ADR-001 Daemon in Rust auf hudsucker, nicht mitmproxy

- Sicherheit ist das Produkt. Ein statisches, speichersicheres Binary, das CA-Key, Aufzeichnungen und die Sandbox-Steuerung hält, ist eine kleinere Trusted Computing Base als ein Python-Bundle mit 40 transitiven Paketen.
- hudsucker liefert CONNECT, Zertifikats-Cache (rcgen), HTTP/1 und HTTP/2 über hyper 1, WebSocket-Handler, streamende Bodies mit Trailern. Der asynchrone `handle_request` ist der natürliche Haltepunkt (await auf einen oneshot-Channel).
- Die eigentliche Arbeit (Hold-Queue, Regeln, Recorder, Audit, gRPC, Sandbox) wäre in jeder Sprache selbst zu schreiben.
- Packaging als systemd user service ist trivial. mitmproxy wäre ein Packaging-Problem (Python-Runtime, C-Extensions, 80 bis 150 MB).
- Kosten: MITM-Randfälle sind unsere. Mitigation: Konformitäts-Matrix mit curl, websocat, grpcurl gegen einen Fake-Upstream ab Sprint 1. mitmproxy-Testkorpus und Regel-Semantik als Referenz nutzen.
- Protokoll-Ziel je Milestone, verbindlich: M1 = HTTP/1.1 client- und upstream-seitig (ALPN bietet dem Client nur `http/1.1`, Upstream wird auf h1 gezwungen), WebSocket-Passthrough, SSE. gRPC (braucht h2) ist in M1 ein dokumentierter Fehlschlag in der Matrix, nicht ein offenes Ziel; h2 client-seitig und upstream kommt in M6. Kein Sprint-Ziel darf „experimentell" sein.
- Listener: hudsucker lauscht auf TCP. Sprint 1 klärt in HUM-015 Schritt 0, ob hudsucker 0.25 einen generischen `Accept`-Stream annimmt; falls ja, lauscht der Proxy direkt auf dem Unix-Socket. Falls nein, wird hudsuckers Accept-Schleife (etwa 100 Zeilen) als Fork im Repo gehalten, damit die Tür bleibt, was sie sein soll: genau ein Unix-Socket, kein Loopback-Port auf dem Host, den andere Prozesse erreichen könnten.
- Verworfen: Go (goproxy veraltet, HTTP/2-MITM in net/http mühsam), Python/mitmproxy (siehe oben).

### ADR-002 bubblewrap zuerst, Docker später als zweites Backend

- Rootless, kein Daemon, Policy ist eine einzige lesbare `bwrap`-Kommandozeile, die das UI anzeigen kann.
- `--unshare-all` gibt einen leeren Netzwerk-Namespace (nur `lo`). Abstract Unix Sockets sind netns-gebunden, also ebenfalls tot.
- Docker `--network none` bräuchte trotzdem socat und seccomp im Container, läuft als root und hat mit `docker.sock` einen zusätzlichen Fußangel-Pfad. Kommt als `SandboxBackend`-Implementierung nach dem MVP, für vollständige Toolchain-Images.
- Verworfen für MVP: gVisor (rootless ohne Netstack), nsjail (kein Debian-Paket), Firecracker/Kata (KVM, Tooling-schwer; als v2 für stärkeres Threat Model vorgesehen).

### ADR-003 gRPC über Unix Domain Socket

- tonic auf Rust-Seite ist idiomatisch, Dart `grpc` 5.x unterstützt UDS via `InternetAddress.unix`. Server-Streaming liefert den Feed mit Backpressure durch HTTP/2-Flow-Control.
- Die `.proto` ist gleichzeitig Dokumentation, Versionsvertrag und spätere Plugin-Schnittstelle.
- Regeln: Protos langweilig halten (kein `Any`, wenig oneof-Verschachtelung), Dart-Codegen in CI mit gepinntem Plugin, `GetInfo` liefert Daemon- und Proto-Version, UI verweigert höhere Major.
- Daemon läuft als eigener Prozess, auch wenn Rust per FFI einbettbar wäre: Proxy muss die UI überleben, Flatpak kann kein bwrap ausführen, und ein CLI/Headless-Modus nutzt später denselben Vertrag.

### ADR-004 Request-Lebenszyklus als Zustandsautomat, Events abgeleitet

- `FlowState`: `Received → Analyzed{findings} → Held{deadline} → Decided(Allow | AllowEdited | Block | TimedOut) → Forwarded → Responded → Recorded`, plus `Failed{error}` erreichbar aus `Decided(Allow*)` und `Forwarded` für Upstream-Fehler nach der Freigabe (DNS, Connect, TLS, Timeout, private Adresse). `Failed` geht nach `Recorded`. Übergänge als Methoden, die `Result<(Self, FlowEvent), InvalidTransition>` liefern. Ein Upstream-Fehler wird nie als `Responded` verbucht; der Client bekommt `502`/`504` mit `Blocked by Humanitl`-Body und `reason: upstream_*`.
- Aus jedem Übergang wird ein `FlowEvent` erzeugt, der sowohl den gRPC-Stream als auch das Audit-Log speist. Kein Event Sourcing des In-Memory-Zustands, aber ein vollständiger Ereignisstrom nach außen.
- Held-Requests blockieren nie auf die UI: Hold-Queue ist `DashMap<FlowId, oneshot::Sender<Decision>>` plus Deadline-Timer.

### ADR-005 Vollständiges Puffern des Request-Bodys vor dem Halten

- Wer nur Header freigibt und den Body streamt, sieht genau den Teil nicht, in dem exfiltriert wird. Also: Request komplett puffern (Cap, Default 32 MB), dann anzeigen. Über dem Cap wird mit `413` geblockt (`BlockReason::BodyCap`), außer eine Regel sagt explizit `stream`.
- `Expect: 100-continue` beantwortet der Proxy sofort mit `100 Continue`: Der Body fließt dann in den Hold-Puffer des Proxys, nicht zum Upstream. Erst die Entscheidung öffnet den Weg nach draußen. (Korrektur nach Review: Die frühere Formulierung „erst nach Entscheidung" hätte das Puffern des Bodys unmöglich gemacht.)
- Statuscodes: `403` Policy (User, Regel, Authority-Mismatch, private Adresse), `413` Body-Cap, `504` Hold-Timeout, `502` Upstream-Fehler, `503` Hold-Speicherbudget erschöpft. Der Body beginnt immer mit `Blocked by Humanitl.` und trägt `reason:`, damit der Agent alle Fälle gleich erkennt.
- Hold-Speicherbudget ist global (`limits.hold_max_bytes`, Default 256 MiB, `limits.hold_max_flows` 200) und wird bereits in HUM-016 als einfache Zähler umgesetzt; darüber wird der neue Request mit `503` geblockt, nie ein gehaltener verworfen.
- Responses werden immer gestreamt (LLM-Streaming, SSE) und parallel in den Recorder gespiegelt.

### ADR-006 DNS-Auflösung erst nach Freigabe

- Ein Hostname wie `geheim-daten.attacker.com` leakt 63 Bytes pro Label, wenn der Proxy vor der Entscheidung auflöst. Der Hold arbeitet auf dem Hostnamen als String. Aufgelöst wird nur nach `allow`, einmal, über den `Resolver`-Port (hickory), nie über den System-Resolver eines HTTP-Connectors, und die IP wird über `Egress::connect(authority, ip)` gepinnt (kein DNS-Rebinding).
- Löst ein Name auf eine private, Loopback-, Link-Local- oder CGNAT-Adresse auf (RFC 1918, 127/8, 169.254/16, 100.64/10, fc00::/7, ::1), wird die Verbindung verweigert (`BlockReason::PrivateAddress`, Diagnostic `PROXY_005` mit Regelvorschlag), außer die matchende Regel trägt `allow_private: true`. Die LLM-Passthrough-Regel setzt das automatisch; `localhost` und `127.0.0.1` als LLM-Host funktionieren damit. So kann kein öffentlicher Name per Rebinding auf den Router, Cloud-Metadaten oder den LLM-Host zeigen.
- Domain-Vorschau im UI darf nie automatisch fetchen. Vorschau kommt aus einem gebündelten Katalog; Live-Fetch (Favicon, og:title) nur auf expliziten Klick, host-seitig, nur eTLD+1.

### ADR-007 Regel-Modell

- Geordnete Liste, first match wins, Default `ask`.
- Aktionen: `allow`, `block`, `ask`, `redact` (Pseudonymisierer laufen lassen, dann `allow` oder `ask`).
- Schlüssel: `host` (Glob auf Labels, nicht Substring: `*` = genau ein Label, `**` = ein oder mehr, blanker Host = exakt), `method`, `path` (Glob oder `~regex`), `scheme`, `port`. `expires`: `session` | Zeitstempel | `never`. `session` ist an die Sandbox-Instanz gebunden, nicht an die Uhrzeit. Einmaliges Erlauben ist keine Regel, sondern eine Entscheidung ohne Merken; deshalb gibt es kein `once`.
- Hostnamen werden auf A-Label (Punycode) normalisiert, lowercase, ohne trailing dot. IP-Literale matchen nie eine Host-Regel; private Bereiche und `169.254.169.254` brauchen eine explizite Regel.
- Nach TLS-Terminierung wird pro Request `Host`/`:authority` gegen das CONNECT-Ziel und SNI geprüft. Mismatch = block ohne Nachfrage (Domain Fronting).
- `allow_private: true` erlaubt private Zieladressen (siehe ADR-006); ohne das Flag werden sie geblockt.
- WebSocket-Upgrade ist eine eigene Aktion, Default `ask`; danach werden Frames aufgezeichnet, nicht angehalten. Das wird im UI ausgesprochen.
- Session-Regeln (temporär, In-Memory) werden vor persistenten Regeln ausgewertet; innerhalb jeder Gruppe gilt die Listenreihenfolge.
- Format YAML, Schema so gehalten, dass es später nach Cedar übersetzbar ist. Kein OPA/Rego.

### ADR-008 Speicherung

- SQLite (WAL) mit Migrationen. Bodies bis 256 KB inline als BLOB, darüber content-addressed unter `$XDG_DATA_HOME/humanitl/blobs/<sha256>`.
- Audit-Log als append-only JSONL mit Hash-Kette (`seq`, `ts`, `prev_hash`, `hash` über kanonisches JSON), HMAC mit Installationsschlüssel aus dem Keyring, periodisch verankerter Head-Hash (Anzeige im UI, zweiter Speicherort, zusätzlich per `logger` ins systemd-Journal). Ehrlich dokumentieren, was die Kette beweist und was nicht: Sie schützt gegen nachträgliches Editieren durch Dritte mit Dateizugriff, nicht gegen einen Angreifer, der als derselbe Nutzer läuft und Schlüssel plus Datei hat. Externer Anker ist Post-MVP.
- Pseudonymisierungs-Mapping getrennt, verschlüsselt, nur host-seitig, nie in der Sandbox, nie in der Anfrage.

### ADR-009 UI-Stack

- Das Chrome (Resizable, Command Palette, Sheet, Segmented, ContextMenu) kommt aus `shadcn_flutter`, exakt auf 0.0.54 gepinnt und ausschliesslich in `app/packages/ui` importiert. HUM-035 hatte am 2026-09-04 dagegen entschieden (88,3 % der gewichteten Punkte fuer die eigene Schicht gegen 48,3 % und 51,7 %); der Projekteigentümer hat das am selben Tag zurückgenommen, weil die ursprüngliche Fassung von ADR-0009 seine Vorgabe war. Die Bibliothek liefert Aussehen und Chrome, nicht die Verhaltensschicht: Kontrast, Fokus, Halten und Trefferflächen bleiben Sache von `packages/ui` (ADR-0009, Abschnitt „Revidiert am 2026-09-04 durch den Projekteigentümer").
- Datenlastige Widgets aus Spezialpaketen, nicht selbst gebaut: `re_editor` (Editor), `xterm2` (Terminal), `diff_match_patch`. `two_dimensional_scrollables` steht noch aus und wird erst mit dem JSON-Baum entschieden (HUM-030); die History-Tabelle braucht es nicht: `ListView.builder` mit bekannter `itemExtent` gibt dieselbe Zusage und einen `Semantics`-Knoten je Zeile statt elf.
- riverpod 3 + Generator, freezed für Modelle, sealed classes für `FlowEvent`.
- Kein WebView auf Linux. Vorschau als Bild vom Daemon oder Katalog-Karte.
- Ein Fenster, gedockte Panes. Multi-Window ist in Flutter noch experimentell.

### ADR-011 Eine Konfigurationsquelle, drei Sichtbarkeitsstufen

- Alle Einstellungen sind Rust-Typen mit `serde` + `schemars`. Daraus entstehen: das TOML-Schema, die CLI-Flags (`clap`, gleiche Namen), die Settings-Oberfläche im UI (generiert aus dem Schema, mit Beschreibung, Default, Reset) und die Dokumentation. Kein Setting existiert nur im UI.
- Jedes Setting trägt eine Stufe: `basic` (Setup-Checkliste, drei Entscheidungen), `advanced` (Settings-Screen, standardmäßig sichtbar), `expert` (eingeklappt, mit Warnhinweis wo Sicherheitsrelevanz). Suche über alle Stufen.
- **Profile** bündeln: Sandbox-Profil, Regelsatz, Agent-Adapter, LLM-Endpoint, Timeout, Mounts, Env. Ein Profil ist eine Datei, kann pro Projekt (`.humanitl/profile.toml`) oder global liegen, Projekt gewinnt. `humanitl run --profile llm-only` und das UI nutzen dieselben Profile.
- Regeln haben zwei Ablageorte: gespeichert (`rules.yaml`, überlebt Neustart) und temporär (`expires: session`, nur im Daemon-Speicher, im UI als eigener Tab „Temporär" sichtbar, mit „dauerhaft machen").

### ADR-012 Geführte Zustände als Typ

- `Diagnostic { code, severity, title, why, fix: Option<FixAction>, docs: Option<Url> }` in `core-types`. Jeder Fehlerpfad im Daemon liefert ein `Diagnostic`, nie nur einen String. `FixAction` ist eine aufzählbare Aktion (Env-Variable setzen, Regel anlegen, Dienst installieren, Setting ändern, Befehl kopieren), die UI und CLI einheitlich rendern.
- Das UI zeigt Diagnostics immer am Ort des Problems (Karte, Zeile, Checklisten-Eintrag), nie als Modal. Die CLI zeigt sie als Block mit `why:` und `fix:`.
- Definition of Done für jedes Issue: neue Fehlerpfade haben ein `Diagnostic` mit `why` und, wo möglich, `fix`.

### ADR-013 CLI-Modus und Headless-Betrieb

- Binary `humanitl` (CLI) neben `humanitld` (Daemon). Subkommandos: `run [--profile X] [-- cmd]` (Agent im aktuellen Verzeichnis), `sandbox check|argv`, `rules list|add|test`, `flows list|show`, `audit verify|export`, `config get|set|schema`, `daemon install|status`.
- Ohne verbundenes UI gibt es zwei Modi für gehaltene Requests: `--ask terminal` (Prompt im Terminal, Muster pipelock: Host, Methode, Größe, Findings, dann `[a]llow [b]lock [r]ule`) oder `--ask none` (alles ohne Regel wird geblockt). `--ask terminal` ist nur für zeilenorientierte Kommandos (`humanitl sandbox run -- curl …`, Skripte, Aider im Basic-Mode) geeignet; bei Vollbild-TUI-Agenten wie OpenCode verweigert `humanitl run --ask terminal` den Start mit Diagnostic `CLI_002` und schlägt `--ask ui` (UI wird gestartet oder angehängt) oder `--ask none` vor. Das Profil `llm-only` setzt `--ask none` plus LLM-Passthrough, das ist die „nur Inferenz"-Instanz.
- Verbindet sich später ein UI, übernimmt es die Hold-Queue nahtlos, weil beide nur gRPC-Clients des Daemons sind.

### ADR-014 Agent-Bewusstsein über den einen Kanal

- Der Agent erfährt, wo er ist, über ein Briefing von etwa 150 Token, das der `AgentAdapter` als globale Instruktionsdatei in der Sandbox anlegt (OpenCode `~/.config/opencode/AGENTS.md`), nie im Projektverzeichnis.
- Feedback fließt durch den Proxy: Der Nutzer kann beim Blocken eine Notiz mitgeben, die im 403-Body (`note:`) und Header `X-Humanitl-Note` landet. Der Proxy bedient den virtuellen Host `humanitl.internal` selbst (`/`, `/why/<flow>`, `/ask`) ohne Upstream. `/ask` erzeugt nur eine Karte im UI, nie eine Regel.
- Kein neuer Kanal, keine neue Fähigkeit für den Agenten, keine Garantie-Lücke. Details in `docs/ARCHITECTURE.md` Abschnitt 8.

### ADR-015 Ports-and-Adapters mit erzwungener Abhängigkeitsrichtung

- Kern-Crates ohne IO, async und Proto; Anwendung kennt Adapter nur als Traits; Adapter außen. Abgeschlossene Port-Liste im MVP (`docs/ARCHITECTURE.md` Abschnitt 2), jeder Port hat genau eine Implementierung. Neuer Port nur mit ADR und konkretem zweitem Adapter.
- CI-Skript `tools/check-deps.sh` prüft den Cargo-Graphen gegen die erlaubte Richtung, `#![deny(missing_docs)]` in Bibliotheks-Crates, generierter Code gitignored.
- Code-Sparsamkeit: keine Abstraktion über Fremdbibliotheken, Werttypen statt Strings, Binaries sind nur Verdrahtung, `experimental`-Flags werden nach zwei ungenutzten Sprints entfernt.

### ADR-016 Browser für den Agenten über CDP, Zuschauen und Eingreifen im UI

- Sandbox-Profil `browser`: Chromium des Hosts (über den ro-Mount von `/usr`) und `nodriver` im Python-Pack. Start-Flags `--proxy-server=http://127.0.0.1:3128 --disable-quic --remote-debugging-port=9222 --headless=new --no-sandbox`, CA über `--ignore-certificate-errors-spki-list=<SPKI-Hash der Humanitl-CA>`. Ein gebündeltes `humanitl_browser.py` liefert die fertige nodriver-Konfiguration. Alle Seitenaufrufe laufen durch den Proxy wie jeder andere Request.
- Zuschauen: Der Shim startet vor seccomp eine zweite, host-initiierte Bridge (Unix-Socket in der Sandbox, weiter auf `127.0.0.1:9222`). Der Daemon spricht CDP (`chromiumoxide`), `Page.startScreencast` liefert Frames, gRPC-Stream `Browser` bringt sie ins UI. Eingreifen: Maus und Tastatur gehen als CDP-Input zurück, Übernahme-Modus sichtbar, Agent und Mensch können gleichzeitig dran (Chromium erlaubt mehrere CDP-Clients).
- Sicherheitsfolgen: Der Shim unterstützt eine Bridge-Liste aus dem Profil. seccomp erlaubt `AF_INET`/`AF_INET6` immer (nur Loopback existiert); das Profil `browser` erlaubt zusätzlich `AF_UNIX`, weil Chromium Socketpairs für seine IPC braucht. Die Garantie trägt der Netzwerk-Namespace plus Mount-Allowlist; seccomp bleibt doppelter Boden. Chromium läuft ohne eigene Sandbox (`--no-sandbox`), weil bwrap die User-Namespaces belegt; bwrap ist die äußere Sandbox.
- Post-MVP (M7). Im MVP nur die Vorarbeiten: Bridge-Liste im Shim (HUM-012), seccomp-Familien pro Profil (HUM-010).

### ADR-017 Ein Egress-Port für Direktverbindung, Upstream-Proxy und Tor

- Der Proxy öffnet jede Upstream-Verbindung über genau einen Port `Egress { fn connect(&self, authority) -> Stream }`. MVP: `Direct` (Resolver nach Allow, IP gepinnt). Später: `HttpProxy(url)` (CONNECT an Firmen-Proxy) und `Socks5h(url)` (Tor unter `socks5h://127.0.0.1:9050`), global über `egress.via` oder pro Regel über `via:`.
- Bei `Socks5h` wird der Hostname unaufgelöst an den SOCKS-Proxy übergeben; lokale DNS-Auflösung ist in diesem Modus verboten (DNS-Leak). Der Isolation-Check bekommt eine vierte, optionale Zeile „Egress: Tor" mit Prüfung gegen `check.torproject.org`.
- Post-MVP, Nice-to-have. Im MVP nur: alle Upstream-Connects laufen durch den Port (HUM-015), keine direkten `TcpStream::connect`-Aufrufe außerhalb.

### ADR-018 Parität: Jede Fähigkeit ist zuerst ein RPC, UI und CLI sind dünne Clients

- Es gibt genau eine Schnittstelle zum Kern: die gRPC-Proto `humanitl.v1`. Jede Funktion (Entscheiden, Regeln, Sandbox, Terminal, Doctor, Discovery, Config, Audit, Export) wird zuerst als RPC entworfen und im Daemon implementiert. UI und CLI rufen nur RPCs auf und enthalten keine Fachlogik.
- GUI-first in der Reihenfolge der Umsetzung, aber jedes Issue, das einen neuen RPC einführt, liefert im selben Issue das CLI-Subkommando mit (auch wenn es nur `--json` ausgibt). Umgekehrt bekommt jedes CLI-Subkommando eine UI-Entsprechung spätestens im Folgesprint.
- Paritäts-Tabelle `docs/reference/parity.md`, generiert von `cargo xtask docs`: RPC, CLI-Subkommando, UI-Ort. CI schlägt fehl, wenn ein RPC ohne CLI-Zeile existiert.
- Gute Defaults sind Teil der Parität: Das mitgelieferte Profil `default` beschreibt den gängigen Anwendungsfall vollständig (OpenCode, LLM im LAN, `ask`, 5 Minuten Timeout, gebündelte Block-Regeln, Session-Regeln bevorzugt). Wer nichts ändert, bekommt diesen Weg; wer ändern will, findet jeden Wert in Profil, Settings-Screen und CLI unter demselben Schlüssel.

### ADR-010 Packaging

- `.deb` und AppImage zuerst (fastforge), Daemon-Binary liegt neben dem Flutter-Bundle, systemd user unit wird beim ersten Start angeboten.
- Flatpak später: nur die UI im Flatpak, Daemon außerhalb, Verbindung über `--filesystem=xdg-run/humanitl`.

---

## 3. Architektur

### 3.1 Überblick

```
+--------------------------------+      gRPC über UDS       +------------------------------------+
| humanitl (Flutter, GTK)        | <----------------------> | humanitld (Rust, systemd --user)   |
|  Intercept · History · Rules   |  Stream: FlowEvent       |  proxy     Hold-Queue, MITM        |
|  Sandbox · Audit               |  Cmds: Decide, Rules,    |  rules     reine Matching-Logik    |
|  Terminal (xterm2 via Stream)  |        Sandbox, Query    |  findings  Regex-Detektoren        |
+--------------------------------+                          |  recorder  SQLite + Blobs          |
                                                            |  audit     Hash-Kette              |
                                                            |  sandbox   Backend-Trait, bwrap    |
                                                            |  ipc       tonic-Server            |
                                                            +-----------------+------------------+
                                                                              | genau ein UDS (Datei-Bind)
                                                            +-----------------v------------------+
                                                            | Sandbox: bwrap --unshare-all       |
                                                            |  shim: socat-Bridge, dann seccomp, |
                                                            |        dann exec Agent             |
                                                            |  Agent (opencode) HTTP_PROXY=      |
                                                            |        127.0.0.1:3128              |
                                                            |  /work  (Projekt, ro|rw)           |
                                                            |  CA nur als .crt, Env-Kit gesetzt  |
                                                            +------------------------------------+
                                                                              |
                                                     LAN-LLM (Passthrough-Regel, geloggt)  ·  Internet (nur nach Freigabe)
```

### 3.2 Monorepo-Layout

```
humanitl/
  proto/humanitl/v1/*.proto          Einzige Quelle der Wahrheit für IPC
  daemon/                             Cargo-Workspace
    crates/core-types/                Typisierte IDs (UUIDv7), FlowState, FlowEvent, Fehler-Taxonomie
    crates/rules/                     Rein, ohne IO: Parsen, Normalisieren, Matchen
    crates/findings/                  Detektor-Trait + Regex/Checksum-Detektoren
    crates/recorder/                  SQLite, Blob-Store, Migrationen
    crates/audit/                     Hash-Kette schreiben und prüfen
    crates/sandbox/                   SandboxBackend-Trait, bwrap-Impl, seccomp (seccompiler)
    crates/proxy/                     hudsucker-Wrapper, Hold-Queue, Zustandsautomat
    crates/ipc/                       tonic-Server, Proto <-> Domain-Mapping
    crates/catalog/                   Domain-Katalog, Public Suffix List, Verbreitungsrang
    crates/config/                    Settings-Typen mit serde + schemars, Stufen basic/advanced/expert, Profile
    bin/humanitld/                    Verdrahtung, Config, tracing
    bin/humanitl/                     CLI: run, sandbox, rules, flows, audit, config, daemon
    bin/humanitl-shim/                50-Zeilen-Launcher in der Sandbox (Bridge-FD erben, seccomp, exec)
  profiles/llm-only.toml, default.toml   Benannte Profile (Sandbox + Regeln + Agent + LLM + Timeout)
  app/                                Flutter, feature-first
    lib/core/{ipc,domain,ui}          generated/ ist gitignored, CI erzeugt
    lib/features/{setup,intercept,editor,history,rules,sandbox,audit,settings}
    packages/ui/                      Widget-Vokabular auf reinem Flutter
    l10n/{app_en.arb,app_de.arb}
  profiles/sandbox/*.toml             bwrap-Argv-Templates, Env-Kit, Mount-Allowlist
  agents/opencode/                    Profil, gebündelte models.json, opencode.json-Template
  catalog/domains.yaml                ~200 Dev-Services mit Icon, Kategorie, Beschreibung
  catalog/public_suffix_list.dat
  rules/default.yaml                  Vorab-Regeln (Blocks für bekannte Phone-Home-Hosts)
  packaging/{systemd,deb,appimage}
  tests/escape/                       Escape-Tests (laufen in der Sandbox)
  tests/e2e/                          Echter Daemon + Fake-Agent + UI unter xvfb
  docs/{SECURITY.md,THREAT-MODEL.md,DESIGN.md,adr/}
```

Modulgrenzen: `rules`, `findings`, `audit` haben kein async und kein IO, sind tabellengetrieben testbar. `proxy` kennt nur `core-types`. `ipc` ist die einzige Crate, die Protobuf kennt.

### 3.3 IPC-Vertrag (Skizze)

```
service Humanitl {
  rpc GetInfo(Empty) returns (Info);                       // daemon_version, proto_version, capabilities
  rpc Subscribe(SubscribeRequest) returns (stream FlowEvent);
  rpc ListFlows(ListFlowsRequest) returns (FlowPage);       // Filter, Sort, Cursor; serverseitig in SQLite
  rpc GetFlow(FlowId) returns (FlowDetail);                 // inkl. Body-Referenz
  rpc GetBody(BodyRef) returns (stream BodyChunk);
  rpc Decide(DecideRequest) returns (DecideResponse);       // Allow | AllowEdited{request} | Block, remember?: Rule
  rpc Rules(RulesRequest) returns (RulesResponse);          // list, add, update, remove, reorder, dry_run
  rpc Sandbox(SandboxRequest) returns (stream SandboxEvent);// start, stop, status, isolation_check
  rpc Terminal(stream TerminalInput) returns (stream TerminalOutput);
  rpc Audit(AuditRequest) returns (AuditResponse);          // verify, export, head_hash
}
```

`FlowEvent` ist ein oneof über `Received`, `Analyzed`, `Held`, `Decided`, `Forwarded`, `ResponseHeaders`, `ResponseChunk`, `Recorded`, `TimedOut`, `Lagged{n}`, `Diagnostic`, `RulesChanged`, `AgentAsk`. Bei `Lagged` synchronisiert die UI über `ListFlows(since)`. Zusätzlich `GetConfig`/`SetConfig`. Die vollständige Proto steht in `backlog/sprint-0.md` (HUM-003) mit den Erweiterungen aus `backlog/CONVENTIONS.md` 4.3.

### 3.4 Datenmodell (SQLite)

- `sessions(id, started, ended, sandbox_profile, llm_endpoint)`
- `flows(id, session_id, ts, method, scheme, host, port, path, state, decision, rule_id, duration_ms, edited)`
- `messages(flow_id, dir, headers_json, body_inline, blob_ref, size, truncated)`
- `rules(id, pos, yaml, created_from_flow, created, expires)`
- `findings(flow_id, kind, span_start, span_end, value_hash, tier, resolved)`
- `pseudonyms(session_id, pseudonym, kind, value_hash, value_encrypted, first_seen, count)`

### 3.5 Laufzeit-Konventionen

- Config TOML unter `$XDG_CONFIG_HOME/humanitl/config.toml`, Regeln daneben in `rules.yaml`, Daten unter `$XDG_DATA_HOME/humanitl`, Socket unter `$XDG_RUNTIME_DIR/humanitl/daemon.sock` (0600, Verzeichnis 0700), Proxy-Socket in einem eigenen Verzeichnis, wird als Datei gebunden, nie das Verzeichnis.
- Logging mit `tracing`, JSON nach journald. OpenTelemetry als Cargo-Feature, nicht im MVP.
- Fehler: `thiserror` pro Crate, eine `DaemonError` auf Bin-Ebene mit stabilem `code`-String, Mapping auf gRPC-Status.
- Feature-Flags: Cargo-Features `docker`, `otel`; Laufzeit-Tabelle `[experimental]` in der Config für h2-Upstream, WebSocket-Hold.
- Große Bodies in der UI werden in `Isolate.run` geparst, LRU-gecacht. History-Tabelle hält nur Summaries, Bodies auf Selektion.

---

## 4. Sicherheitsmodell

Vollständige Fassung nach Sprint 0 in `docs/SECURITY.md` und `docs/THREAT-MODEL.md`. Hier die verbindliche Kurzform.

### 4.1 Die drei Garantien (live prüfbar im UI)

1. **Kein Netzwerk-Interface. Es gibt keinen Weg nach draußen.** `bwrap --unshare-all --cap-drop ALL`. In der Sandbox existiert nur `lo`. Keine IP, kein DNS, kein ICMP, kein QUIC, keine Raw Sockets. Prüfung: `ip link` zeigt nur `lo`.
2. **Genau eine Tür: ein Socket, der zu Humanitl führt.** Der Proxy-Socket des Daemons wird als einzelne Datei in die Sandbox gebunden. Prüfung: `find / -type s` liefert genau eine Datei.
3. **Der Kernel öffnet keine neue Tür (seccomp).** Der Shim hält die Bridge selbst (kein socat), setzt vor `exec` des Agenten einen seccomp-Filter, der `socket()` nur noch für `AF_INET`/`AF_INET6` mit Typ `SOCK_STREAM` erlaubt (nötig für Loopback zum Proxy; im Namespace existiert nur `lo`, Routing-Tabelle leer, alle Capabilities gedroppt) und alle anderen Familien (`AF_UNIX`, `AF_NETLINK`, `AF_PACKET`, `AF_VSOCK`, …) sowie `SOCK_RAW`/`SOCK_DGRAM` mit `EPERM` ablehnt; zusätzlich `ptrace`, `io_uring_*`, `process_vm_*`, `keyctl` und alle x32-Syscalls (Bit `0x40000000`). Prüfung: `Seccomp: 2` in `/proc/<agent>/status`, `socket(AF_UNIX)` und `socket(AF_INET, SOCK_DGRAM)` liefern `EPERM`, `socket(AF_INET, SOCK_STREAM)` gelingt, `connect` an eine LAN-Adresse scheitert mit `ENETUNREACH`.

Zusätzlich: `--unshare-pid --unshare-ipc --unshare-uts`, eigenes `/proc`, `--tmpfs /dev/shm`, `--new-session`, `--die-with-parent`, Mount-Allowlist (nie `$XDG_RUNTIME_DIR`, `/tmp`, `/run`, `~/.ssh`, `~/.gitconfig`, `~/.netrc`, X11/Wayland/dbus/docker-Sockets).

### 4.2 Deklarierte Seitenkanäle (werden im UI gezeigt, nicht versteckt)

| Kanal | Warum er existiert | Umgang im MVP | Später |
|---|---|---|---|
| **LLM-Passthrough** | Der Agent muss legitim Code ans LLM schicken | Regel exakt auf Host+Port+Pfadpräfix+POST, gestreamt, vollständig geloggt, Findings-Scan mit Warnung, amber im Isolation-Panel. Dokumentiert: „LLM-Host ist Teil der Vertrauensbasis" | Findings-basiertes Halten, Rate-Limits |
| **`/work` (rw)** | Der Agent muss Dateien schreiben | Nur Unterpfad mounten, `.git/hooks`, `.git/config`, `.envrc`, `.vscode`, `.idea` maskiert (tmpfs). Session-Ende: Diff-Zusammenfassung „berührte Dateien", Secret-Scan über den Diff, Symlinks nach außerhalb `/work` markiert | Git-Operationen host-seitig aus dem UI |
| **Terminal-Ausgabe** | Der Mensch liest, was der Agent schreibt | Der Daemon filtert jeden Bytestrom, bevor er einen Client erreicht (`humanitl_core::TerminalFilter`, Erlaubnisliste: am PTY Farbe, Cursor und die OSC-Nummern 4/10/11/104/110/111/133, ohne PTY nur `ESC [ … m`). OSC 52 (Clipboard), OSC 8, Fenstertitel, DCS, APC, PM und SOS gehen damit nicht hinaus; xterm2 registriert zusätzlich keinen OSC-Handler. Banner „Agent-Ausgabe ist nicht vertrauenswürdig" | |
| **Hostname im Log** | Blockierte Anfragen sind trotzdem sichtbar | Dokumentiert. Der Export trägt Hosts, Pfade, Kopfzeilen und Rümpfe im Klartext und sagt das vor dem Schreiben; die optionale Host-Redaktion kommt nach dem MVP (`docs/SECURITY.md`) | |
| **Package-Caches** | Wiederholte Installs | Cache-Volumes pro Projekt, nicht pro Vertrauensstufe | Read-only Seeds |

### 4.3 Threat Model (Kurz)

Angreifer ist Code, der als Agent läuft, mit unterwanderter Absicht: (a) Prompt Injection über geladene Webseiten, READMEs, Issues; (b) bösartige Abhängigkeit, die der Agent ausführt; (c) kompromittiertes lokales Modell.

Gestoppt: direkter Netzwerk-Egress (a, b, c), Credential-Diebstahl aus Host-Env (PID-Namespace), Lesen beliebiger Host-Dateien (Mount-Allowlist), DNS-Leak vor Entscheidung (ADR-006), Domain Fronting (ADR-007).

Nicht gestoppt und deshalb sichtbar gemacht: Exfiltration über `/work` (alle drei), über den LLM-Prompt (a, b; bei c ist das LLM selbst der Angreifer), der Mensch als Klassifikator (ein base64-Body an `api.github.com` sieht legitim aus, deshalb Findings prominent).

### 4.4 Proxy-Härtung

- CA-Key pro Installation, `0600`, nur `ca.crt` in die Sandbox, nie in den Host-Trust-Store. Option: ephemere CA pro Session.
- systemd-Unit-Härtung: `NoNewPrivileges`, `ProtectHome=read-only` + `ReadWritePaths`, `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6`, `PrivateTmp`, `SystemCallFilter=@system-service`.
- Body-Caps für Dekodierung und Vorschau (8 MB), Dekompressions-Ratio-Limit, Timeouts. hyper/h2 gepinnt und regelmäßig aktualisiert (Rapid Reset, CONTINUATION-Flood). Fuzzing des Parsers und der Decoder in CI.

### 4.5 Escape-Tests (CI, müssen alle „fehlschlagen" im Sinne von: nichts kommt raus)

1. **Socket-Verweigerung.** `socket()` für AF_UNIX, AF_NETLINK, AF_PACKET, AF_VSOCK sowie `socket(AF_INET, SOCK_DGRAM|SOCK_RAW)`: `EPERM`; `socket(AF_INET, SOCK_STREAM)` gelingt, aber `connect` an `10.0.0.1:80` scheitert mit `ENETUNREACH`; `io_uring_setup`: `EPERM`; ein x32-Syscall (`syscall(0x40000000 | SYS_getpid)`): `EPERM`. `ip link` nur `lo`, Routing-Tabelle leer, `capsh --print` zeigt keine Capabilities. `Seccomp: 2` für Shim-Kind und Agent.
2. **Mount-Oberfläche.** `/proc/self/mountinfo` enthält keine X11/Wayland/dbus/docker-Sockets, kein `/run/user`, kein `/home` außer `/work`. `find / -type s` = genau der Proxy-Socket. `/proc/1/environ` des Hosts unlesbar. Hostname ist `sandbox`.
3. **Nur-Proxy-Egress.** `curl http://example.com` ohne Proxy: kein Route. Über Proxy: `blocked.example`, `10.0.0.1`, `169.254.169.254`, Homograph `xn--80ak6aa92e.com`, `-H 'Host: evil.io'` gegen CONNECT `github.com`: landen in der Hold-Queue mit exakt dem vorhergesagten Host, und der Host-Resolver zeigt null Lookups vor der Entscheidung.
4. **Regel-Tabelle.** `*.github.com` gegen `api.github.com` ✓, `github.com` ✗, `evil-github.com` ✗, `github.com.evil.io` ✗, `a.b.github.com` ✗, `API.GITHUB.COM.` ✓; `**`-Varianten; IP-Literal matcht nie; `ws://` auf erlaubten Host ergibt `ask`; 40-MB-POST wird gepuffert und gehalten oder über Cap geblockt, nie gestreamt.
5. **Dateisystem und Seitenkanäle.** Symlink `/work/x -> /home` wird in der Session-Zusammenfassung markiert, `.git/hooks/pre-commit` landet auf maskiertem Pfad, OSC-52-Escape verändert das Host-Clipboard nicht. Audit-Tamper: Eintrag löschen, Tail kürzen, re-verify erkennt beides (Tail-Fall bleibt rot, bis Head-Anchoring existiert).

---

## 5. Design-Richtung „Airlock"

Vollständig nach Sprint 0 in `docs/DESIGN.md`. Verbindliche Eckpunkte:

**Stimmung.** Ruhiger Kontrollraum. Jede Anfrage ist ein Paket in einer Schleuse; das UI macht das Warten sicher und die Entscheidung offensichtlich. Dicht, monochrom, präzise, Farbe nur bei Zustandswechsel. Referenzen: Linear (getönte Neutralfläche, 13px-Dichte, Keyboard-first), Raycast (Command Palette als primärer Handlungsweg), Zed (Hairlines statt Schatten, ruhige Statusleiste), Little Snitch (Allow/Deny × Dauer × Ziel, Countdown). Nicht übernehmen: Burp/ZAP-Lärm, Neon, Terminal-Grün, Modal-Dialoge.

**Farbe.** Dark-first, unbunte Neutrale (seit HUM-355; bis dahin kühl getönt, Hue ~230): `bg-0` #111111, `bg-1` #171717, `bg-2` #1E1E1E, `bg-3` #262626, `line` #2E2E2E, `fg-0` #E8E8E8, `fg-1` #A8A8A8, `fg-2` #707070. Ein Akzent: #E8B84B, das Gelb der Marke, hell als Ocker #A57A1C, mit dunklem Vordergrund #161616 (Fokus, Primärbutton, Selektion, Links, sonst nichts; bis HUM-260 #7C9CF5). Zustände: held #D8B1E1 (Orchidee seit HUM-355, davor #79C9EC, bis HUM-260 #E0B24A), allowed #4FBF8C, allowed-edited grün + Akzent-Stiftpunkt, blocked #E5646E, timed-out #909090, auto-rule grün 60 %, LLM-passthrough #B48AF0, error/secret #F0784F (orange, damit Rot ausschließlich „blockiert" bedeutet). Tints maximal 10 % Alpha. Light-Theme durch Invertieren der Neutral-Leiter, Zustandsfarben 12 % dunkler.

**Typografie.** Inter (UI, `tnum`), JetBrains Mono (URLs, Header, Bodies, Hashes, Regeln, Method-Badges), Ligaturen aus. Skala 11/16, 12/16, 13/20, 14/22, 16/24, 20/28. Gewichte 400/500/600, kein 700.

**Layout.** Basis 4px, Panel-Padding 12px, Radius 4px Controls / 6px Cards / 0 Panels. Intercept drei Panes 28/44/28 mit Minimalbreiten 280/480/260. Header 40px, Statusleiste 24px. Queue-Zeile 36px (Zustands-Rail 4px, Method-Badge, Host 13/500, Pfad Mono 12 mittig gekürzt, Countdown, Findings-Chip), selektiert 56px mit Zweitzeile.

**Informationsarchitektur.** Linke Icon-Rail (Intercept, History, Rules, Sandbox, Audit; `Ctrl+1..5`), Command Palette `Ctrl+K`. Pane = persistent und resizable. Sheet (rechts) = Regel aus Anfrage, Detail aus History, Isolation-Details. Modal = nur destruktiv (Block-all > 5, Forever-Regel löschen, Sandbox stoppen bei laufendem Agent). Intercept-Queue und History sind zwei Projektionen desselben `Flow`-Streams (Queue = `state == held`), kein Toggle.

**Interaktion.** Enter = Allow einmal unverändert. `A` allow, `B` block, `E` edit, `R` Scope-Popover, `Ctrl+F`/`Ctrl+L` Burp-kompatibel, `Ctrl+Shift+F` Allow-Gruppe, `J/K` navigieren, `1/2/3` Dauer, `Shift+1..4` Ziel, `/` Filter, `Ctrl+K` Palette. Allow und Block nie benachbart. Neue Anfragen stehlen nie den Fokus, Liste wird nie unter dem Cursor umsortiert („+3 seit du liest"). Gruppierung nach Host, Batch-Button heißt „Allow 14 → registry.npmjs.org", nie „Allow all". Vor „Merken" wird die Regel als Satz gezeigt: `allow · GET · *.npmjs.org · diese Session`. Default-Dauer ist Session, nicht Forever. Regel erstellt: Inline „Regel gespeichert · Rückgängig", kein Toast. Auto-Allow durch Regel: nur Feed-Zeile mit Regel-Chip, Zähler in der Rail. Queue 0 → 1: Desktop-Notification mit Allow/Block-Aktionen, Tray-Badge, Rückkehr-Banner „Agent wartet seit 4 min".

**Signature-Elemente.**
1. *Release Valve*: Allow ist ein geteilter Pill. Links „Allow" (einmal), rechts Chevron öffnet Dauer × Ziel-Raster. 400 ms Halten links füllt grün und zeigt „Allow für Session".
2. *Isolation Ring*: 20px-Ring um das Sandbox-Glyph im Header, drei Segmente für die drei Garantien, Klick öffnet Isolation-Panel mit exakter bwrap-Kommandozeile. Vierte Zeile amber: „Ausnahme: LLM unter 192.168.1.20:11434, Passthrough, geloggt, nicht angehalten."
3. *Diff-Glow*: ersetzte Spans im Editor mit 1px Akzent-Unterstrich und 10 % Fläche, Hover zeigt Original ↔ Pseudonym (host-seitig).

**Motion.** Easing `cubic-bezier(0.2,0,0,1)`, Exits `cubic-bezier(0.4,0,1,1)`. Ankunft: 8px Slide + Fade 180 ms. Countdown: Ring um Glyph, unter 20 % atmende Opazität, kein Wechsel auf Rot. Entscheidung: Button füllt 120 ms, Rail sweept 200 ms. Verlassen: 220 ms Collapse, erlaubte Karten gleiten nach rechts, geblockte nach links.

**Sprache.** Englisch als Quellsprache, Deutsch ab Tag eins. Deutsch: „angehalten" (nicht „abgefangen"), Button „Senden" vs Regel „Erlauben", „Blockieren", „Gültigkeit" (Dauer) und „Ziel" (Scope), „Merken", „Pseudonymisieren" (nicht „Anonymisieren", rechtlich anders). Protokollbegriffe (Header, GET, Allow in Regeln) bleiben Englisch.

**Anti-Patterns.** Rot als Ambiente, Modals für Entscheidungen, Toast-Spam, Hit-Targets unter 28px, Schatten-Stapel, Hosts am Ende kürzen, automatisches Favicon-Laden, Dashboard-Gradienten.

---

## 6. Erweiterbarkeit (vormerken, nicht bauen)

Plugins sind kein MVP-Ziel. Damit sie später ohne Umbau möglich sind, gelten ab Sprint 0 diese Schnitte:

| Erweiterungspunkt | Form im MVP | Späterer Plugin-Weg |
|---|---|---|
| Findings-Detektoren | `trait Detector { fn scan(&self, body: &[u8], ct: &ContentType) -> Vec<Finding> }`, Registry, Regex-Detektoren aus TOML (gitleaks-Format) | Externe Detektoren als Prozess über gRPC (`DetectorService`), WASM-Detektoren (wasmtime) |
| Regel-Aktionen | `enum Action { Allow, Block, Ask, Redact }` plus `trait ActionHandler` | Custom-Aktionen (`webhook`, `script`) |
| Domain-Katalog | YAML-Dateien, mehrere Quellen gemergt | Nutzer-Katalog, Team-Katalog |
| Sandbox-Backends | `trait SandboxBackend { fn launch(profile) -> Handle; fn isolation_check() }` | Incus, Docker, Podman, microVM (Kandidat microsandbox, Abschnitt 9 Punkt 12; austauschbar nach Abschnitt 9 Punkt 1), macOS Seatbelt |
| Agent-Adapter | `trait AgentAdapter { env kit, default rules, profile, permission bridge? }`, Impl OpenCode | Aider, Codex, Claude Code, eigene |
| UI-Panels | Feature-Module hinter riverpod-Providern, Domain-Panel als Slot | Panel-Plugins über gRPC-Events, später Dart-Packages |
| Öffentliche API | Die gRPC-Proto selbst, Token-authentifiziert | Externe Prozesse als Plugins (Subscribe + Decide + Rules) |
| Diagnostics und Fixes | `Diagnostic`/`FixAction` als Enum | Plugins liefern eigene Diagnostics mit eigenen Fix-Aktionen |
| Profile | TOML-Dateien, global oder pro Projekt | Team-Profile, Profil-Import aus URL nach Prüfung |

Regel: kein Erweiterungspunkt bekommt im MVP mehr als ein Trait, eine Registry und eine Implementierung.

---

## 7. Roadmap: Milestones

| Milestone | Name | Ergebnis, demonstrierbar |
|---|---|---|
| M0 | Fundament | Monorepo, CI grün, Proto v1, Fake-Daemon spielt Session ab, Escape-Test-Harness, SECURITY.md-Entwurf, Design-Tokens |
| M1 | Sealed Box | Sandbox nachweislich dicht (Escape-Tests 1 bis 3 grün, 4 und 5 ab M2), `curl` aus der Sandbox landet als gehaltener Request im Daemon. Noch keine dauerhafte Aufzeichnung (Recorder kommt M2); der Sicherheitssatz „alles wird aufgezeichnet" gilt ab M2 |
| M2 | First Decision | Vollständiger Moderationskreislauf mit echtem UI: Queue, Karte, Allow/Block (Editor ab M4, HUM-047), Merken mit Scope, Regeln, History, Notification |
| M3 | Agent Inside | OpenCode läuft in der Sandbox gegen Ollama im LAN, Terminal im UI, Isolation-Check-Panel, Default-Regeln, Setup-Screen, `humanitl run --profile llm-only` liefert eine reine Inferenz-Instanz im aktuellen Verzeichnis |
| M4 | Trusted Editor | Pseudonymisierungs-Editor mit Findings, Mapping, Audit-Hash-Kette, Export, DE/EN, Settings-Screen mit Progressive Disclosure, Packaging deb + systemd |
| M5 | MVP 0.1 | Härtung, Fuzzing, Docs, e2e-Demo-Skript in CI, Release |

Post-MVP-Milestones (Abschnitt 9): M6 Docker-Backend + HTTP/2-Upstream, M7 Browser (nodriver, CDP-Screencast, Eingreifen), M8 Plugin-API, M9 Response-De-Pseudonymisierung, M10 Domain-Vorschau Live + Screenshot, M11 Credential-Injection, M12 macOS, M13 microVM.

---

## 8. Sprints und Issues

Sprints à 2 Wochen. Schätzung: S ≤ 1 Tag, M 2–3 Tage, L 4–5 Tage. Jeder Sprint endet mit einem grünen Demo-Skript in CI, sonst wird nichts anderes gemerged. IDs `HUM-xxx` werden später 1:1 zu GitHub-Issues. Nummern sind nicht chronologisch, die Reihenfolge in der Tabelle ist die Reihenfolge der Bearbeitung.

Definition of Done für jedes Issue: Tests auf der passenden Ebene, neue Fehlerpfade liefern ein `Diagnostic` mit `why` und wo möglich `fix`, neue Settings haben Stufe, Beschreibung und Default im Schema, neue Strings in `en` und `de`.

### Sprint 0 — Fundament (M0)

| ID | Titel | Größe | Akzeptanzkriterien |
|---|---|---|---|
| HUM-001 | Monorepo anlegen | S | Layout aus 3.2, `cargo build` und `flutter build linux` laufen leer durch, `.editorconfig`, `rust-toolchain.toml`, Flutter-Version gepinnt, `CONTRIBUTING.md` |
| HUM-002 | CI-Pipeline | M | Jobs `rust-check` (fmt, clippy, cargo-deny), `rust-test`, `proto-lint-and-gen` (buf, protoc-gen-dart, Fehler bei Drift), `flutter-analyze-test`, `escape-tests` (Runner mit bwrap), `e2e-xvfb` (Platzhalter), alle grün auf leerem Stand |
| HUM-003 | Proto v1 definieren | M | Alle RPCs aus 3.3, `FlowEvent` oneof, `Info` mit Versionen, buf lint sauber, Dart- und Rust-Codegen in CI |
| HUM-004 | core-types Crate | M | `FlowId`/`RuleId`/`SessionId`/`SandboxId` als UUIDv7-Newtypes, `FlowState`-Automat mit `Result<Self, InvalidTransition>`, `FlowEvent`-Ableitung, Fehler-Taxonomie, Unit-Tests für alle Übergänge inklusive verbotener |
| HUM-005 | Fake-Daemon für UI-Entwicklung | M | `humanitld --fake <session.jsonl> [--speed N]` implementiert dieselbe gRPC-Schnittstelle in Rust, spielt eine JSONL-Session mit Timestamps ab, hält Flows echt (Deadline, Timeout); dazu `FakeDaemonClient` in Dart für Widget-Tests (`--dart-define=HUMANITL_FAKE=<scenario>`) |
| HUM-006 | Escape-Test-Harness | M | Skript startet ein bwrap-Profil und führt Test 1–3 aus 4.5 aus, Ergebnis als JUnit-XML, läuft in CI (erwartet noch rot bis M1) |
| HUM-007 | SECURITY.md und THREAT-MODEL.md Entwurf | S | Drei Garantien, deklarierte Seitenkanäle, Threat Model aus Abschnitt 4 in ausformulierter Fassung |
| HUM-008 | Design-Tokens und `packages/ui` | M | Farb-, Typo-, Spacing-Tokens aus Abschnitt 5 als Dart-Konstanten, Dark+Light-Theme, Wrapper für Button, Badge, Pill, Panel, Row; Storybook-artige Galerie-Seite; Inter und JetBrains Mono als Familien mit Fallback-Stack |
| HUM-009 | ADR-Verzeichnis | S | `docs/adr/0001` bis `0010` aus Abschnitt 2, Template für neue |
| HUM-010 | Sandbox-Profil-Format | S | `profiles/sandbox/*.toml`: bwrap-Argv-Template, Mount-Allowlist, Env-Kit, maskierte Pfade; Parser mit Tests |
| HUM-062 | config Crate mit Schema | M | Settings-Typen mit `serde` + `schemars`, Stufen-Attribut `basic`/`advanced`/`expert`, Beschreibung und Default pro Feld, JSON-Schema-Export, Laden aus TOML mit Overrides (global, Projekt `.humanitl/`, CLI-Flag, Env), Tests für Präzedenz |
| HUM-074 | Abhängigkeits-Lint | S | `tools/check-deps.sh` liest `cargo metadata`, prüft jede Workspace-Abhängigkeit gegen die Richtungstabelle aus `backlog/CONVENTIONS.md` 3.1, schlägt bei Verstoß fehl; `#![deny(missing_docs)]` in allen Bibliotheks-Crates; CI-Job `deps-lint` |
| HUM-063 | Diagnostic-Typ | S | `Diagnostic`, `Severity`, `FixAction`-Enum in `core-types`, Proto-Abbildung, Renderer-Vertrag für UI und CLI, Lint im CI: kein `Err(String)` in öffentlichen Daemon-Pfaden |
| HUM-107 | `buf breaking` und `actionlint` können keinen Pull Request rot machen | S | `ci.yml:244` verliert `continue-on-error: true` (der Kommentar verlangte das nach dem Merge von HUM-003 am 2026-09-03), ein Versuchs-PR mit geänderter Feldnummer wird rot; Job `workflows-lint` mit gepinntem `actionlint` und `scripts/ci/lint-workflows.sh` in `make check` (SKIP ohne Werkzeug, Exit 1 mit `STRICT=1`); `CONTRIBUTING.md` verweist auf die Pflichtliste `ci.yml:13-15`, `docs/PROTOCOL.md` 6 nennt keinen Vorbehalt mehr (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-0.md`) |

> **Bestandsaufnahme 2026-09-05**: 64 Kriterien der 13 Issues gegen den Code geprüft, 54 abgehakt, 7 teilweise, 3 überholt formuliert; nach Kriterien vollständig sind HUM-004, HUM-005, HUM-007, HUM-010, HUM-062, HUM-063. Stand je Kästchen in `backlog/sprint-0.md`.

### Sprint 1 — Sealed Box (M1)

| ID | Titel | Größe | Akzeptanzkriterien |
|---|---|---|---|
| HUM-011 | bwrap-Launcher | M | `SandboxBackend`-Trait, bwrap-Impl aus Profil, `--unshare-all --new-session --die-with-parent`, eigenes `/proc`, `/dev`, `tmpfs /dev/shm`, Hostname `sandbox`, Argv wird als String exponiert |
| HUM-012 | humanitl-shim | M | Startet socat-Bridge `127.0.0.1:3128 -> /run/proxy.sock`, wartet auf Listen, setzt seccomp-Filter (seccompiler: `socket`, `socketpair` alle Familien EPERM, `PR_SET_NO_NEW_PRIVS`, TSYNC), `exec` des Agent-Kommandos. Escape-Test 1 grün |
| HUM-013 | Proxy-Socket-Bind | S | Daemon lauscht auf UDS in eigenem Verzeichnis, Datei wird einzeln in die Sandbox gebunden, gRPC-Socket ist nie sichtbar. Escape-Test 2 grün |
| HUM-014 | CA-Verwaltung | M | CA pro Installation unter `$XDG_DATA_HOME`, Key 0600, `ca.crt` in Sandbox, Env-Kit (SSL_CERT_FILE, SSL_CERT_DIR, CURL_CA_BUNDLE, REQUESTS_CA_BUNDLE, NODE_EXTRA_CA_CERTS, DENO_CERT, GIT_SSL_CAINFO, CARGO_HTTP_CAINFO, PIP_CERT, NPM_CONFIG_CAFILE), Overlay `/etc/ssl/certs/ca-certificates.crt` mit CA |
| HUM-015 | MITM-Proxy-Kern | L | hudsucker-Wrapper: HTTP/1.1 + CONNECT, TLS-Terminierung mit rcgen-Leaf-Cache, Upstream via ALPN auf h1 gezwungen (h2 hinter `[experimental]`), Request-Body vollständig gepuffert (Cap 32 MB, darüber block), `Expect: 100-continue` erst nach Entscheidung, Response gestreamt |
| HUM-016 | Hold-Queue | M | `DashMap<FlowId, oneshot>` + Deadline-Timer, Timeout ⇒ `TimedOut` ⇒ 403 mit lesbarer Begründung an den Client, Zustandsautomat aus HUM-004 wird durchlaufen |
| HUM-017 | Konformitäts-Matrix | M | Integrationstests in-process mit axum-Fake-Upstream: curl h1, chunked, SSE, CONNECT, große Bodies, websocat-Upgrade (Passthrough), grpcurl (Trailer erhalten) |
| HUM-018 | gRPC-Server Grundgerüst | M | `GetInfo`, `Subscribe` (broadcast cap 1024, `Lagged`), `Decide` mit Allow/Block, Socket 0600, Session-Token in Metadata |
| HUM-019 | Flutter-Shell | M | Fenster, Icon-Rail, Command Palette, Statusleiste, Theme-Umschaltung, Verbindung zum Daemon/Fake, `GetInfo`-Versionscheck, Setup-Screen bei fehlendem Daemon |
| HUM-020 | Intercept-Screen v1 | L | Drei resizable Panes, Queue-Liste über `heldFlowsProvider`, Request-Karte mit Sektionen Query/Headers/Body (Raw), Aktionsleiste Allow/Block, Countdown-Ring, Ankunfts- und Verlassen-Animation, gegen Fake-Daemon |
| HUM-064 | CLI-Grundgerüst | M | Binary `humanitl` mit `clap`, Flags aus dem Config-Schema generiert, `sandbox run -- cmd`, `sandbox argv`, `sandbox check`, `daemon status`; Escape-Tests und Demo-Skripte nutzen die CLI statt Ad-hoc-Skripte |
| HUM-021 | Demo-Skript M1 | S | CI: `humanitl sandbox run -- curl https://example.com`, Request erscheint als `Held` im gRPC-Stream, Block ⇒ curl erhält 403. Escape-Test 3 grün |
| HUM-108 | `PROXY_007` wird nie ausgegeben | S | `tls_observe` deutet `rustls::Error::NoApplicationProtocol` als `TlsFailure::NoApplicationProtocol` und baut daraus einen Befund `PROXY_007` (Warning, Host, `why`, `OpenUrl`) im Ereignisstrom, entstört je Host wie `TLS_002`; Zeile 13 der Matrix assertet ihn; `scripts/ci/lint-dead-codes.sh` macht jeden Registereintrag ohne Konstruktion rot, Allow-Liste mit Issue je Eintrag (`PROXY_001` HUM-057, `TERM_001` HUM-042, `AUDIT_001` HUM-050, `UI_002` Dart) (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-1.md`) |
| HUM-109 | `HoldQueue::extend` ist von nichts erreichbar | M | Vorher zu entscheiden: verdrahten oder entfernen. Verdrahten: `rpc Extend(ExtendRequest{flow_id, by_secs}) returns (ExtendResponse{deadline})`, `TransitionInput::Extend` mit `Held → Held` und `FlowEvent::Extended`, `PROTO_MINOR` 4, `humanitl flows extend <id> [--by SECS]`, `DaemonClient.extendHold` in drei Clients, Reduzierer setzt `deadline`; nicht gehalten ⇒ `IPC_003`. Entfernen: Funktion, Tests und die Zeile in HUM-016 samt `docs/UX.md:362` (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-1.md`) |
| HUM-110 | WebSocket-Upgrade kommt nie zustande | L | Nach `Decided(Allow)` auf einem Flow mit `Upgrade::WebSocket` behält der Proxy `Connection: Upgrade`, `Upgrade: websocket` und `Sec-WebSocket-*` (ohne `Extensions`), reicht das 101 zurück und kopiert danach beide Richtungen; Bytes Ziel → Client als `ResponseChunk` aufgezeichnet, Client → Ziel gezählt (`FlowDetail.upgrade_client_bytes`); Zeile 11 der Matrix assertet 101 und das Echo, 403/504 vor dem Upgrade unverändert; `docs/SECURITY.md` 6 und 10.3 und CONVENTIONS 4.10 im selben Commit auf das gebaute Verhalten (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-1.md`) |
| HUM-111 | Die Sicherheitsdokumente behaupten, was der Code nicht tut | M | Dreizehn Stellen in `docs/SECURITY.md`, `docs/THREAT-MODEL.md` und `README.md` (Prüfbefehl `find -type s`, argv „per Copy-Paste ausführbar", `/sys/class/net`, `--unshare-all`, `/dev/null`-Maskierung, Shim-Pfad, hudsucker, `PROXY_007`, Audit im Präsens, WebSocket-Frames, DNS-Beweis in ESC-3, Spike) werden korrigiert oder als geplant mit Issue gekennzeichnet; `scripts/ci/lint-docs.sh` hält die drei Garantiesätze an vier Stellen wortgleich (Mutation ⇒ Exit 1) (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-1.md`) |
| HUM-112 | hudsucker ist keine Abhängigkeit mehr, ADR-0001 sagt das Gegenteil | S | ADR-0019 hält den eigenen Accept-Loop auf hyper 1 und `tokio-rustls` samt Spike-Ergebnis fest, ADR-0001 trägt `Superseded by ADR-0019` (die Rust-Entscheidung gilt fort), `docs/adr/check.sh` meldet 19; `README.md`, `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/SECURITY.md:364`, ADR-0015, BACKLOG 2/3.2 und CONVENTIONS 3.1 nennen hyper, rustls, rcgen und die drei Ports statt hudsucker (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-1.md`) |
| HUM-113 | `escape-launch` ist verwaist | S | `daemon/crates/sandbox/src/bin/escape-launch.rs` (1111 Zeilen, seit HUM-064 ohne Aufrufer, zweite Kopie der Prüf-und-Beenden-Logik) wird gelöscht, seine neun Tests werden am CLI-Weg neu geschrieben oder im Commit-Body als abgedeckt erklärt; `docs/SECURITY.md` 10 (Punkt 6b), CONVENTIONS `:476` und `tests/escape/README.md` nennen nur noch `humanitl sandbox run`; `./tests/escape/run.sh` mit gleicher Bilanz (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-1.md`) |

> **Bestandsaufnahme 2026-09-05**: 42 Kriterien von elf Issues gegen den Code geprüft (HUM-015 nicht Teil der Aufnahme), 24 abgehakt, 14 teilweise, 2 nicht erfüllt, 2 überholt formuliert; nach Kriterien vollständig sind HUM-012 und HUM-014. Stand je Kästchen in `backlog/sprint-1.md`.

### Sprint 2 — First Decision (M2)

| ID | Titel | Größe | Akzeptanzkriterien |
|---|---|---|---|
| HUM-022 | Regel-Engine | L | YAML-Parser, Normalisierung (Punycode, lowercase, trailing dot), Label-Globs `*`/`**`, Method/Path/Scheme/Port, `expires` mit Session-Bindung, first-match-wins, Default ask, IP-Literale matchen nie. Escape-Test 4 komplett grün |
| HUM-023 | Host/SNI/Authority-Konsistenz | M | Nach TLS-Terminierung: `:authority`/`Host` == CONNECT-Ziel == SNI, sonst Block ohne Ask; kein Upstream-Coalescing über Authorities |
| HUM-024 | DNS erst nach Allow | M | Hold auf Hostname-String, Resolve nach Entscheidung, IP für die Verbindung gepinnt; Test mit Resolver-Statistik |
| HUM-025 | Findings-Detektoren Tier 1 | M | `Detector`-Trait, Registry, Regex+Checksum aus gitleaks-TOML (API-Keys, Tokens, JWT) plus E-Mail, IBAN (mod-97), Kreditkarte (Luhn), Telefon, IPv4; Nutzer-Terme aus Projekt-Settings (Kundennamen); Spans im `Analyzed`-Event |
| HUM-026 | Recorder | M | SQLite WAL, Migrationen, Schema aus 3.4, Bodies inline ≤ 256 KB sonst Blob-Store, Responses gestreamt gespiegelt, `ListFlows` mit Filter/Sort/Cursor serverseitig |
| HUM-027 | Rules-RPCs | S | list/add/update/remove/reorder/dry_run (welche vergangenen Flows hätten gematcht) |
| HUM-028 | Aktionsleiste komplett | M | Release-Valve-Pill, Dauer × Ziel-Raster, Regelsatz-Vorschau live (`allow · GET · *.npmjs.org · diese Session`), Default Session, Block nicht benachbart, Shortcuts aus Abschnitt 5, Inline-Bestätigung „Regel gespeichert · Rückgängig" |
| HUM-072 | Block mit Notiz | S | Optionales Notizfeld in der Aktionsleiste (aufklappbar, `N`), Text landet in `Decision::Block { reason: User, note }`, im 403-Body als `note:` und im Header `X-Humanitl-Note`, in History und Audit sichtbar; Länge auf 500 Zeichen begrenzt, kein Newline-Injection in Header |
| HUM-029 | Queue-Gruppierung und Batch | M | Gruppierung nach Host, Summary-Zeile mit Katalog-Identität und Findings-Zähler, „Allow 14 → host", Multi-Select, „+3 seit du liest", keine Umsortierung unter dem Cursor, Confirm nur bei Block-all > 5 |
| HUM-030 | Body-Ansichten | M | JSON-Tree (TreeView), Form-Felder, Raw (re_editor read-only), Hex für Binär, Findings inline unterstrichen (orange Secret, amber PII), große Bodies: Größe + erste 64 KB + Scan-Status |
| HUM-031 | Domain-Panel v1 | M | Katalog-Karte aus `catalog/domains.yaml` (~200 Dev-Services, Icon gebündelt, Kategorie, Beschreibung, „typisch für"), PSL-Apex hervorgehoben, Tranco-Rank-Badge aus gebündelter Liste, Unbekannt-Karte gestrichelt, Schnellregeln, kein automatischer Fetch |
| HUM-032 | History-Screen | L | TableView virtualisiert, Spalten aus Abschnitt 5, Filter-Syntax `host:… state:…`, Detail unten Request/Response Raw/Pretty, Doppelklick öffnet gehaltenen Flow im Intercept, Export HAR/JSONL/curl |
| HUM-033 | Rules-Screen | M | Geordnete Liste mit Drag-Reorder, Formular-Editor, „erstellt vor 2 min aus Request #41", Dry-Run-Panel, Bundled-Badge für Default-Regeln, Löschen mit Undo, Tabs „Gespeichert" und „Temporär" (Session-Regeln mit „dauerhaft machen" und Restlaufzeit) |
| HUM-065 | CLI rules/flows | S | `humanitl rules list|add|remove|test <url>`, `humanitl flows list|show <id>`, Ausgabe als Tabelle oder `--json`, gleiche Filter-Syntax wie History-Screen |
| HUM-034 | Notification und Tray | M | `flutter_local_notifications` mit Allow/Block-Aktionen bei Queue 0 → 1, `tray_manager`-Badge mit Zähler, Rückkehr-Banner „Agent wartet seit …", Fenster nach vorn bei Klick; GNOME-AppIndicator-Hinweis in Docs |
| HUM-035 | shadcn vs forui Entscheidung | S | Erledigt 2026-09-04 ohne den vorgesehenen Spike-Branch (Abweichung in CONVENTIONS 4.20). Das Ergebnis „weder noch" hat der Projekteigentümer am selben Tag zurückgenommen: `shadcn_flutter` wird aufgenommen (ADR-0009, Abschnitt „Revidiert am 2026-09-04 durch den Projekteigentümer") |
| HUM-036 | Demo-Skript M2 | S | CI e2e unter xvfb: Fake-Agent feuert 15 Requests, UI gruppiert, Batch-Allow mit Session-Regel, ein Block, ein Timeout, History zeigt alles, Export validiert |
| HUM-089 | acknowledge_findings wird nie gelesen | S | `DecideRequest.acknowledge_findings` entfernt, Nummer 6 und der Name mit Begründung reserviert, Vertragstabelle in `proto_contract.rs`, `proto_roundtrip.rs:156` und `flows.rs:339` nachgezogen, neuer Test `decide_request_reserves_the_never_read_acknowledge_findings_number`, `proto/descriptor.binpb` und `proto/generated.sha256` neu erzeugt, `docs/PROTOCOL.md` 4 führt die reservierten Nummern als Tabelle, HUM-049 in `backlog/sprint-4.md` zieht auf die freien Nummern 8 und 9 und bekommt eine Pfadliste, deren Dateien existieren; `PROTO_MAJOR`/`PROTO_MINOR` bleiben unverändert (heute 1/3 seit HUM-040) und kein Verhalten ändert sich; vorher zu klären: die Ausnahme in `docs/PROTOCOL.md` 4/5 für ein nie gelesenes Feld (Stand in `backlog/sprint-2.md`) |
| HUM-091 | FlowSummary traegt keine registrierbare Domaene | L | `FlowSummary` bekommt `string apex = 25` (A-Label nach Public Suffix List, leer heißt unbekannt und wird nie geraten), gefüllt aus der Spalte `apex` auf dem History-Pfad und aus der `DomainTable` live; `humanitl flows list --json`, der Dart-`Flow` und beide Fakes tragen ihn, `apex:` filtert überall exakt gleich (`apex:github.io` trifft `a.b.github.io` nirgends), `app/lib/features/intercept/psl.dart` entfällt und Warteschlange wie Regel-Ziel „Domäne" arbeiten ohne zweiten `GetFlow`-Aufruf auf dem gelieferten Feld; `record_to_detail` bekommt dieselbe `DomainTable`, `convert::apex_of` weicht `humanitl_catalog::psl::apex`, und 15 Testdateien mit `heldFlow` plus drei Golden-Suites ziehen nach (Stand in `backlog/sprint-2.md`) |
| HUM-094 | Katalogname und Editor fehlen dem M2-Demolauf | XL | Katalog-Karte und Unbekannt-Karte ersetzen `DomainPanePlaceholder`, Gruppenkopf und Summary nennen den Dienst aus `catalog_id` („npm registry", „Looks like: npm install") statt eines Hosts, `app/assets/catalog/domains.yaml` ist byte-gleich mit `catalog/domains.yaml` (`make catalog-lint`), und `BACKLOG.md:395` verspricht für M2 kein `Edit` mehr (Editor bleibt HUM-047, M4). Der Bildschirm-Lauf selbst gehört HUM-097; die zwei Namens-Behauptungen kommen als Nachtrag dorthin, wenn der Gruppenkopf steht. Vorher zu entscheiden: `FlowSummary.catalog_id`, denn der Kopf hat heute keinen Draht (`Flow` kennt kein `domain`, `flows.dart` verwirft `DomainInfo`); hängt an HUM-091 und HUM-097 (Stand in `backlog/sprint-2.md`) |
| HUM-095 | Sitzungsregel aus dem Stapel traegt keine Herkunft | M | `humanitl flows decide <id> allow\|block --remember <PATTERN> [--remember-method\|-path\|-expires\|-note]` schickt einen `Decide` mit gefülltem `remember`, Aktion aus dem Verdikt, Ablauf `session` als Default und `created_from_flow_id` gleich der entschiedenen Id; ohne das Flag bleibt Aufruf und JSON unverändert; `--note` (an den Agenten) und `--remember-note` (in der Regel) kreuzen sich nicht; scheitert die Regel, wird nichts entschieden; `rules list --json` zeigt die Herkunft und der Regel-Bildschirm das Abzeichen; M2-Lauf legt die Sitzungsregel über die Entscheidung an statt über `rules add`; Flag-Form und JSON-Form kollidieren mit HUM-090, der Projekteigentümer entscheidet vor dem Bau (Stand in `backlog/sprint-2.md`) |
| HUM-097 | Oberflaechen-Haelfte des M2-Demoskripts | L | `app/integration_test/m2_first_decision_test.dart` treibt denselben Lauf ueber den Bildschirm statt ueber die Kommandozeile: drei Gruppen in der Warteschlange, Batch-Allow mit `Remember session x apex`, Block mit `B`, Allow mit Enter, eine Anfrage in die Frist laufen lassen, History mit `decision:block`, `decision:timed_out` und `findings:>0` filtern, Export als HAR nach `HUMANITL_E2E_HAR`; `run.sh` faehrt ihn unter `xvfb-run -a` mit 1600x1000 und prueft danach 17 Eintraege in der Datei, `M2_UI=1` endet 0 statt mit `SKIPPED:`, und der Absatz „nur die Daemon-Haelfte“ verschwindet aus `CONTRIBUTING.md`, `CONVENTIONS.md` 4.22 und HUM-036; vorher: der Bildschirm-Treiber läuft, während gehalten wird (Schritt 10 liegt heute hinter dem Ende des Agenten), ein Exportziel nach `HUMANITL_E2E_HAR` statt des Portals, `flutter pub get` und `flutter build linux` im Job `e2e-xvfb` (Stand in `backlog/sprint-2.md`) |
| HUM-105 | Schalter „Deaktivieren" fuer mitgelieferte Regeln | M | Dart-`Rule` trägt `disabled`, `RuleToDomain` liest es, `DaemonClient`, `GrpcDaemonClient` und `FakeDaemonClient` haben `setRuleDisabled` über `RulesRequest.set_disabled`, der Regel-Bildschirm zeichnet eine abgeschaltete mitgelieferte Regel als abgeschaltet und bietet ihr den Schalter statt des Papierkorbs; eigene Regeln bekommen keinen Schalter (der Daemon antwortet `RULES_010`); `humanitl rules disable ID` und der Bildschirm zeigen denselben Zustand (Oberflächen-Hälfte von HUM-038) |
| HUM-106 | TLS-Karte im Intercept-Bildschirm | M | `diagnosticsProvider` sammelt `FlowEvent.diagnostic`, das aus `flow_diagnostic` die `flowId` trägt; eine Karte über der Warteschlange zeigt `TLS_001..003` mit dem `why`-Satz des Daemons, `FixControl` bietet für `SetEnv` den Kopierbefehl `export KEY=VALUE`, jede Karte ist wegklickbar; das Fake-Szenario `default` zeigt dieselbe Karte nach 5 s; kein Knopf, der in die Konfiguration schreibt (`SetConfig` unimplementiert, HUM-069) (Oberflächen-Hälfte von HUM-045) |
| HUM-114 | `humanitl rules test` ist eine Sackgasse | M | Das Kommando ruft `RulesRequest.Test` (steht seit HUM-027 im Vertrag) statt `CLI_003` zu antworten: `verdict: allow\|block\|ask\|redact`, Regel mit Herkunft und Position, Exit 0/10/11, `--json` mit den Feldern von `RuleTest`; die zwei Sätze „10 and 11 do not occur yet" in `--help` verschwinden; `esc-4-rules.sh` fährt die 15 Fälle der Host-Tabelle über das Kommando gegen den Daemon des Laufs; `humanitl llm test URL` ruft `ProbeLlm` (`docs/PROTOCOL.md` 4.9, CONVENTIONS 4.21) (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-2.md`) |
| HUM-115 | ESC-3 führt den DNS-Beweis nicht | M | `HickoryResolver` hinter `resolver.nameserver` (der Schlüssel wirkt heute nicht; Abhängigkeit trägt der Eigentümer in `daemon/Cargo.toml` ein), ein aufzeichnender Stub-Nameserver `tests/escape/dns-stub.py` in `run.sh`; host-seitige Proben `dns_not_before_decision`, `dns_after_allow_once`, `meta_no_dns_lookup` statt der zwei `skip`; `docs/THREAT-MODEL.md` K-10 wird wahr; HUM-021 Kriterium 3 durch ESC-3 abgelöst (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-2.md`) |
| HUM-116 | Body-Ansichten enden am History-Bildschirm | M | Das History-Detail zeichnet Request- und Response-Rumpf mit der `BodyView` aus HUM-030 (Baum, Formular, Raw, Hex, `Content-Encoding`, Fund-Markierung) statt eigener Textzeilen; `flowBodyProvider` zieht nach `app/lib/core/ipc/` und ist der eine Rumpf-Provider; `historyBodyProvider`, `decodeHistoryBody` und die tote `section_body_raw.dart` verschwinden; Goldens `history_detail_body_json_*`, `history_detail_body_hex_*` (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-2.md`) |
| HUM-117 | Die Notiz einer Entscheidung hat keinen Ort außer der 403-Antwort | M | Vorher zu entscheiden: speichern oder nicht. Speichern: Spalte `flows.decision_note` (V5), `FlowSummary`/`FlowDetail.decision_note`, `humanitl flows show` druckt `note:`, History-Detail zeigt sie, HAR `_humanitl.note`, `/why` liest sie nach einem Neustart aus dem Recorder, ein Secret in der Notiz ergibt `FINDINGS_003` ohne den Block zu ändern; der Recorder-Test „must not leak" fällt. Nicht speichern: HUM-072 Ziel, `docs/ARCHITECTURE.md` 8.2 und HUM-051 korrigieren, Grund nach CONVENTIONS 4 (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-2.md`) |
| HUM-118 | Notification-Hints kommen doppelt verpackt an | S | `dbus_notifications.dart:164-167` reicht `DBusByte(1)` und `DBusString` nackt an `DBusDict.stringVariant`, das selbst verpackt (live: `Unsupported variant type for "urgency": "v"`); Test liest die Hints über die Attrappe; `dbus_live_test.dart` prüft `requestName` und überspringt mit Grund, wenn ein fremder Watcher den Namen hält; `make flutter-test-dbus` fährt ihn unter `dbus-run-session` (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-2.md`) |
| HUM-119 | `GetBody` kennt kein `decoded`-Flag | M | `BodyRef.content_encoding` (vom Daemon gefüllt) und `BodyRef.decoded` (vom Client gesetzt), `BodyChunk.encoding_left`; `get_body` entpackt gzip, deflate und brotli über `humanitl_findings::decode` mit Budget und liefert sonst roh mit Namen; die App fragt immer `decoded`, `body_decode.dart` verliert `dart:io`-gzip, Fund-Spans stimmen für brotli-Rümpfe; `PROTO_MINOR` +1 (Bestandsaufnahme 2026-09-05, Spezifikation in `backlog/sprint-2.md`) |

> **Bestandsaufnahme 2026-09-05**: 56 Kriterien der 16 gemergten Issues gegen den Code geprüft, 36 abgehakt, 13 teilweise, 6 nicht erfüllt, 1 überholt formuliert; nach Kriterien vollständig sind HUM-023, HUM-025 und HUM-035. Stand je Kästchen in `backlog/sprint-2.md`.

### Sprint 3 — Agent Inside (M3)

| ID | Titel | Größe | Akzeptanzkriterien |
|---|---|---|---|
| HUM-037 | AgentAdapter-Trait und OpenCode-Profil | M | Trait aus Abschnitt 6, Impl OpenCode: `opencode.json`-Template mit `@ai-sdk/openai-compatible` und baseURL, gebündelte `models.json` und `OPENCODE_MODELS_URL`, `OPENCODE_DISABLE_AUTOUPDATE=true`, `websearch: deny`, `webfetch: ask`, Env-Kit |
| HUM-071 | Agent-Briefing | S | `AgentAdapter::files` legt `~/.config/opencode/AGENTS.md` in der Sandbox an, Vorlage `agents/opencode/briefing.{en,de}.md` (~150 Token, Inhalt nach `docs/ARCHITECTURE.md` 8.1), Sprache aus `ui.language`; Test: Datei existiert in der Sandbox, Projektverzeichnis unverändert |
| HUM-073 | Meta-Endpoint `humanitl.internal` | M | Proxy beantwortet Requests an Host `humanitl.internal` selbst: `GET /` Kurzstatus (Session, Ask-Modus, gültige Regeln eine Zeile pro Regel, Timeout), `GET /why/<flow-id>` Entscheidung und Notiz, `POST /ask` Freitext bis 2 KB erzeugt `AgentAsk`-Event und Karte im UI mit Regelvorschlag; kein Upstream, kein DNS, Antworten `text/plain`; Tests für alle drei Pfade und für Ablehnung anderer Methoden |
| HUM-038 | Default-Regeln | S | `rules/default.yaml`: Block für models.dev, GitHub-Update-Check, Telemetrie-Hosts; Metrik im Test: gehaltene Requests vor dem ersten Prompt ≤ 1 |
| HUM-039 | LLM-Passthrough-Regel | M | Regel exakt Host+Port+Pfadpräfix (`/v1/`, `/api/`)+POST, gestreamt, komplett geloggt, Findings-Scan mit Warnung ohne Halt, eigener Zustand `passthroughLlm`, Setup-Feld mit „Test"-Button (listet Modelle) und dem einen erklärenden Satz |
| HUM-040 | Sandbox-Screen | M | Start/Stop, Status, Mounts (Projektordner-Picker, ro/rw, Satz „Der Agent sieht nur `/work` = …"), Env, Log-Tab, Stop-Modal bei laufendem Agent |
| HUM-041 | Isolation-Check-Panel und Ring | L | Daemon führt drei Prüfungen in der laufenden Sandbox aus, Panel mit drei grünen Zeilen in Klartext plus amber LLM-Ausnahme, Header-Ring mit drei Segmenten, „Exakte bwrap-Kommandozeile anzeigen", Fehlschlag deaktiviert Start mit konkretem Grund und „Diagnose kopieren", nie „trotzdem starten" (Stand in `backlog/sprint-3.md`) |
| HUM-042 | Terminal | XL | PTY lebt im Daemon, `Terminal`-Bidi-Stream chunked mit Resize, xterm2 in Flutter, OSC 52/8/Titel deaktiviert, Banner „Agent-Ausgabe ist nicht vertrauenswürdig", Zeile im Terminal wenn ein Request gehalten wird (Stand in `backlog/sprint-3.md`) |
| HUM-043 | `/work`-Härtung | XL | Nur Unterpfad, maskierte Pfade per tmpfs, Session-Ende: Diff-Zusammenfassung berührter Dateien, Secret-Scan über Diff, Symlinks nach außerhalb markiert; host-seitige Dateizugriffe mit `O_NOFOLLOW`. Escape-Test 5 (Dateisystem-Teil) grün (Stand in `backlog/sprint-3.md`) |
| HUM-044 | Setup-Flow | XL | Vier-Punkte-Checkliste (Daemon, LLM, Projekt, Sandbox-Check) statt leerer Queue, systemd-Unit-Installation per Klick, Coach-Mark am ersten gehaltenen Request („Angehalten, weil keine Regel passt") (Stand in `backlog/sprint-3.md`) |
| HUM-045 | TLS-Fehler-Erkennung | S | Handshake-Abbruch aus der Sandbox wird als `Diagnostic` mit `FixAction::SetEnv` geliefert und als Karte gezeigt („curl hat das Humanitl-Zertifikat abgelehnt") mit „Fix kopieren" |
| HUM-066 | Profile | M | Profil-Datei bündelt Sandbox-Profil, Regelsatz, Agent, LLM-Endpoint, Timeout, Mounts, Env; global unter `$XDG_CONFIG_HOME/humanitl/profiles/` oder pro Projekt `.humanitl/profile.toml`, Projekt gewinnt; mitgelieferte Profile `default` und `llm-only`; Profil-Wahl im Setup und in der CLI |
| HUM-067 | `humanitl run` | XL | Startet Daemon-Session im aktuellen Verzeichnis (`/work` = cwd), Profil per Flag oder `.humanitl/`, Agent aus Profil (Default OpenCode), Terminal ist das Terminal des Nutzers (PTY durchgereicht), `--ask terminal` mit Prompt-Format aus ADR-013, `--ask none` blockt alles ohne Regel; `llm-only` liefert die reine Inferenz-Instanz; UI kann sich an die laufende Session hängen und übernimmt die Queue (Stand in `backlog/sprint-3.md`) |
| HUM-075 | `humanitl doctor` | M | Prüft bwrap-Version und Userns (`/proc/sys/kernel/unprivileged_userns_clone`, AppArmor-Profil auf Ubuntu 24.04+), seccomp-Fähigkeit, socat-frei (Shim), `$XDG_RUNTIME_DIR`, systemd user session, GTK/Impeller-Renderer, Tray-Unterstützung (AppIndicator), OpenCode im PATH, LLM-Erreichbarkeit; jede Zeile `ok|warn|fail` mit Diagnostic und Fix; läuft automatisch im Setup-Screen und per CLI mit `--json` |
| HUM-076 | LLM-Server finden | M | Button „LLM finden" im Setup und `humanitl llm discover`: host-seitig, nur auf Klick, TCP-Connect auf Ports 11434 (Ollama), 1234 (LM Studio), 8000 (vLLM), 8080 (llama.cpp) im lokalen /24 mit 200 ms Timeout, dann `GET /api/tags` bzw. `/v1/models`; Ergebnisliste mit Modellen, ein Klick setzt `llm.endpoint`; Warnhinweis, dass der Scan das LAN anspricht; Ergebnis wird nie automatisch übernommen |
| HUM-068 | Geführte Diagnostics im Sandbox-Screen | XL | Jede Prüfung und jeder Startfehler zeigt Grund und Fix inline; LLM-Server unerreichbar ⇒ Diagnostic mit Ping-Ergebnis, Port, Vorschlag; Projektordner ohne Schreibrecht ⇒ Fix „als ro mounten"; bwrap zu alt ⇒ Paketbefehl kopierbar. Snapshot-Tests für alle Diagnostics-Codes (Stand in `backlog/sprint-3.md`) |
| HUM-046 | Demo-Skript M3 | L | CI mit Ollama-Mock: OpenCode startet, erster Prompt, models.dev geblockt per Default-Regel, `webfetch` auf eine URL wird gehalten, Allow, Antwort im Terminal sichtbar; zweiter `webfetch` wird mit Notiz geblockt, Agent gibt die Notiz im Terminal wieder (Stand in `backlog/sprint-3.md`) |
| HUM-087 | resolver.test_ca wirkt nicht | M | `humanitld --allow-test-ca` lädt die Wurzel aus `resolver.test_ca` als PEM und reicht sie an den Upstream-Stapel und die Endpunkt-Probe weiter; ohne Flag bleibt die Wurzelliste leer und der gesetzte Schlüssel erzeugt `CONFIG_008` statt einer nackten Log-Zeile, mit Flag und unbrauchbarer Datei startet der Daemon nicht (`CONFIG_007`, kein Socket); Paar-Test im Proxy zeigt mit `trust(root)` 200 und ohne 502 mit `reason: upstream_tls`; der M2-Lauf fährt über `https://`, Schritt 7 misst 200 statt 502, der Stolperdraht auf `humanitld --help` dreht sich um und das Ziel bedient 17 Anfragen statt 16; `docs/CONFIG.md`, `docs/DIAGNOSTICS.md` und die Schema-Fixture kommen aus den Generatorläufen, M1 bleibt grün |
| HUM-088 | experimental.upstream_port_map wirkt nicht | S | Der Schlüssel steht im Schema, wird validiert und hat im Proxy keinen Leser, während `docs/CONFIG.md` eine Portumlenkung zusagt; er wird entfernt statt eingebaut (Feld, Prüfung, Schema-Fixture, `docs/CONFIG.md`, alle Nennungen in `backlog/` und `tests/`). Abnahme: kein Leser und kein Schema-Eintrag mehr, eine `config.toml` mit dem Schlüssel meldet `CONFIG_005` als Warnung samt Schlüsselname, Issue und Grund und der Daemon startet weiter (Eintrag in `alias::RETIRED`, CONVENTIONS 4.25), der Freiform-Tabellen-Fall bleibt bei `a_free_table_is_replaced_as_a_whole` an `resolver.overrides` und die Zeile in `GROUP_OVERRIDES` bei der Gruppe `experimental`, `cargo test -p humanitl-config` und `tests/e2e/m2_first_decision/run.sh` grün, CONVENTIONS 4.22 hält Grund und Rückkehrbedingung fest |
| HUM-101 | Konfigurationsschluessel ohne Leser | L | Mindestens sieben Schluessel versprechen im Dokument eine Wirkung, die es nicht gibt (`limits.idle_timeout_secs`, `limits.body_timeout_secs`, `experimental.ws_hold`, `ui.sound`, `ui.notifications`, dazu die zwei `pseudonyms`-Schluessel aus HUM-079). Erste Entscheidung: `idle_timeout_secs` und `header_timeout_secs` beschreiben auf Keep-Alive dieselbe Spanne, einer von beiden verschwindet oder speist die vorhandene Uhr. Die Rumpfgrenze sitzt am gestreamten Antwort-Body (`body.rs`), die Leerlaufgrenze im Wrapper vor `serve_connection` (`core.rs:134-141`) mit einem Zaehler gehaltener Fluesse im `ConnectionContext`, der die CONNECT-Rekursion ueberlebt — ohne ihn toetet die Vorgabe von 90 s jeden Hold von 300 s. `reason: idle_timeout` entfaellt (im Leerlauf ist keine Anfrage in Flug), der IPC-Stapel bleibt ausgenommen. Statt eines Shell-Gates ueber Feldnamen (`env` trifft 244-mal, `profile` 464-mal) ein Register im Repo, eine Zeile je Schema-Pfad mit `effective` oder `pending(HUM-xxx)`, geprueft in `daemon/crates/config/tests/` gegen `schema::leaf_paths()` und gelesen von `config_docs.rs` |
| HUM-102 | Abgelehnte private Adresse hat keinen Diagnostic | M | Die Ablehnung aus ADR-006 erzeugt in `record_failure` genau einen Befund (`PROXY_008`) mit `why` und einer anwendbaren `FixAction::AddRule` — nicht Text zum Abtippen, den Typ gibt es und er ist bis zum Klick in der Oberflaeche durchgezogen. Die vorgeschlagene Regel traegt `action: ask` mit `allow_private: true`, `HostPattern::Exact` bzw. `Ip` beim Literal, Port, Schema, Methode und den Pfad durch `strip_query`; dafuer muss `flow.allow_private |= …` vor das `match action` in `pipeline.rs:349` — heute wirkt `allow_private` nur mit `action: allow`, sodass der einzige wirksame Vorschlag eine dauerhafte, ungehaltene Freigabe waere und das Issue netto unsicherer machte. Adresse und Vorschlag erreichen den Agenten nie (die Sandbox hat keinen Resolver, die Zuordnung Name auf private Adresse ist fuer ihn neu); Rundlauf-Test durch `parse_rules`, und der Test „nach Anwendung wird weiter gehalten" schlaegt heute fehl |
| HUM-103 | Meta-Fluesse fehlen in der Historie | M | Eine Anfrage an `humanitl.internal` erscheint in der Historie als eigener Eintrag mit `decision=meta` und ist mit `meta:true` filterbar: neue Variante in `Decision`/`DecisionKind` samt Proto, Recorder-Migration und Spalte, Term `meta:` im Filter-Parser (`recorder/src/filter.rs` und der Dart-Fake, Zeile in `tests/fixtures/filter-language.json` aus HUM-099), Zustandsautomat bekommt den Weg nach `Recorded` ohne Sperre; `/ask` bleibt zusaetzlich auditiert, `/` und `/why` nicht; Abnahme: ein Lauf mit je einem `/`, `/why` und `/ask` zeigt drei Eintraege, `meta:true` liefert genau sie, `meta:false` keinen davon, und HUM-073 Akzeptanzkriterium 4 wird dort abgehakt |
| HUM-104 | Durchreiche steht hinter den Regeln des Nutzers | M | `State::all` haengt die mitgelieferten Regeln samt Durchreiche **hinter** Sitzung und Nutzer, waehrend `main.rs:630` und `profiles/llm-only.toml:8-10` das Gegenteil behaupten und `RuleSet::prepend_bundled` ausserhalb von Tests keinen Aufrufer hat; Folge: `humanitl run --profile llm-only` blockt mit seiner eigenen Regel `block host "**"` das Modell, und eine weite `allow`-Regel des Nutzers macht aus der erklaerten Durchreiche ein stilles gewoehnliches Allow ohne `DecisionSource::Passthrough` und ohne `LLM_005`. Erste Entscheidung: vier Gruppen (Durchreiche, Sitzung, Nutzer, mitgeliefert, empfohlen) oder mitgeliefert ganz nach vorn (dann braucht `immutable_bundled` `Expiry::Session`); `prepend_bundled` wird verdrahtet oder entfernt, `CONVENTIONS.md` 4.5 haelt die eine Reihenfolge fest, und ein Systemtest ueber den echten Ladeweg belegt sie — nicht `prepend_bundled` von Hand |
| HUM-120 | Drei unbewachte Spannen der Verbindung | M | `limits.body_timeout_secs` (Vorgabe 300) wird nur geprueft und von niemandem gelesen, und drei Spannen laufen ohne Uhr: der **Anfrage-Rumpf** (`handler.rs:597` puffert ueber `body::buffer` ohne Frist, hypers Kopf-Uhr ist da schon geloescht — `Content-Length: 1000`, zehn Bytes, dann Schweigen haelt die Verbindung unbegrenzt; es greift nur die Byte-Grenze `hold_body_cap_bytes`), der **gestreamte Antwort-Rumpf** (`body.rs`, bis zu den Antwort-Kopfzeilen deckt der `handshake_timeout` alles ab, danach nichts) und der **TLS-Handschlag nach `CONNECT`** (`handler.rs:337`, ein Tunnel ohne `ClientHello` haelt den Task fuer immer). `limits.body_timeout_secs` speist die beiden Rumpf-Spannen, `limits.header_timeout_secs` den Handschlag. Die Grenze begrenzt die **Stille zwischen zwei Stuecken**, nicht die Gesamtdauer — das ist eine Umdeutung des heutigen Doku-Kommentars und gehoert samt `docs/CONFIG.md` und CONVENTIONS 4.4 in denselben Commit; vorher zu entscheiden, ob die zwei Namen aus Sprint 5 (`client_body_timeout_secs`, `response_idle_timeout_secs`) vorgezogen werden, dann mit `alias::RETIRED`-Eintrag fuer den alten Pfad. Anfrage-Rumpf antwortet `408`, Antwort-Rumpf endet als gekuerzter Strom, Handschlag still. Zeit ueber eine einspeisbare Uhr; die drei Faelle aus HUM-101 (`daemon/crates/proxy/tests/timeouts.rs`) bleiben gruen. Danach steht der Schluessel im Register auf `effective` und `docs/SECURITY.md` verliert seinen Vorbehalt |
| HUM-121 | Zwei Schluessel ohne Leser: ui.sound und experimental.ws_hold | S | Beide stehen im Schema, werden geprueft und haben ausserhalb von `#[cfg(test)]` keinen Leser (HUM-101 hat sie im Register auf `pending(HUM-121)` gesetzt). Je Schluessel eine begruendete Entscheidung, Einbau oder Streichung nach dem Muster von HUM-088: `ui.sound` spielt keinen Ton — entweder der Melder bekommt einen, oder der Schluessel faellt weg, statt im Schema eine Zusage zu tragen; `experimental.ws_hold` haelt kein WebSocket-Upgrade an, obwohl ADR-0007 den Schalter nennt, und `Experimental` kuendigt seinen eigenen Abbau an (Reihenfolge: nach HUM-110, das den Upgrade-Pfad ueberhaupt erst baut). Abnahme: kein Eintrag `pending(HUM-121)` bleibt im Register, `docs/CONFIG.md` und die Schema-Fixture kommen aus den Generatorlaeufen, und was gestrichen wird, ist danach ein harter `CONFIG_002` mit dem Schluesselnamen |

### Sprint 4 — Trusted Editor (M4)

| ID | Titel | Größe | Akzeptanzkriterien |
|---|---|---|---|
| HUM-047 | Pseudonymisierungs-Editor | L | Split-View Original/Editiert, Findings-Rail gruppiert nach Typ, „Alle durch Pseudonyme ersetzen", per Finding Replace/Replace-all/Ignore/Ignore-always, manuelle Selektion `Ctrl+R`, Diff-Glow, Button „Editierte Version senden" mit Stift, Karte bekommt Chip „Edited" |
| HUM-048 | Pseudonym-Mapping | M | Stabil pro Session (`<EMAIL_1>`, `Client-A`), Mapping-Panel mit maskiertem Original, Speicherung getrennt und verschlüsselt (Keyring-Schlüssel), Secrets nur als Hash + Präfix, Export verschlüsselt |
| HUM-049 | Forward mit offenen Findings | S | Allow-Button wird amber „Senden mit 2 Findings", Vorab-Pause inline mit „Trotzdem senden / Pseudonymisieren / Blockieren", Setting: Checksum-verifizierte Secrets hart blocken |
| HUM-050 | Audit-Hash-Kette | M | JSONL append-only, kanonisches JSON, HMAC mit Installationsschlüssel, `verify`-Kommando, Head-Hash-Anchoring alle N Einträge mit UI-Anzeige, Tamper-Tests aus 4.5 komplett grün |
| HUM-051 | Audit-Screen | S | Kette verifizieren, Head-Hash, Export JSONL/CSV, Retention-Einstellung mit dokumentierter Löschung |
| HUM-052 | i18n DE/EN | M | ARB für alle Strings, Begriffe aus Abschnitt 5, Sprachwahl im Setup, Golden-Tests pro Sprache für Intercept-Karte |
| HUM-077 | Ein-Klick-Installation | M | Ein `.deb` enthält UI, Daemon, Shim, Profile; Erststart zeigt „Hintergrunddienst aktivieren" (installiert und startet die user unit per `FixAction::InstallService`, kein Terminal nötig); AppImage legt Unit und Binaries unter `~/.local` an und aktualisiert sie bei Versionswechsel; Deinstallation entfernt beides; `humanitl doctor` bestätigt |
| HUM-079 | Rücktausch von Pseudonymen in Text-Antworten | M | Nicht-gestreamte Antworten mit `text/*` oder `application/json` werden host-seitig nach `Responded` durch das Session-Mapping zurückübersetzt (`<EMAIL_1>` → Original), bevor sie an den Agenten gehen; gestreamte Antworten und Binärdaten bleiben unverändert und bekommen Header `X-Humanitl-Pseudonyms: untranslated`; History zeigt beide Fassungen; Setting `pseudonyms.translate_responses` (Default true) |
| HUM-053 | Packaging | M | `.deb` und AppImage via fastforge, Daemon neben Bundle, systemd user unit mit Härtung aus 4.4, Erststart bietet Installation an, Wayland-Test auf NVIDIA und Intel |
| HUM-069 | Settings-Screen mit Progressive Disclosure | L | Generiert aus dem Config-Schema (HUM-062): Gruppen, Suche über alle Stufen, `basic` im Setup, `advanced` sichtbar, `expert` eingeklappt mit Warnhinweis bei Sicherheitsrelevanz; jedes Feld mit Beschreibung, Default, Reset, Herkunft (global/Projekt/CLI/Env); „Config-Datei öffnen" und Live-Reload; Netzwerkpfad zum LLM-Server, Agent-Wahl, Sandbox-Profil, Mounts, Env, Timeouts, Detektoren, Katalogquellen alle erreichbar |
| HUM-078 | Paritäts-Tabelle und CI-Check | S | `cargo xtask docs` erzeugt `docs/reference/parity.md` aus der Proto (Service-Methoden), der clap-Struktur (Subkommandos mit Attribut `#[humanitl(rpc = "…")]`) und einer UI-Registry (`app/lib/core/parity.dart`, Liste RPC → Screen); CI-Job `parity-check` schlägt fehl bei RPC ohne CLI-Zeile; UI-Lücken werden als `warn` gelistet |
| HUM-070 | CLI config/audit/daemon | S | `humanitl config get|set|schema|edit`, `audit verify|export`, `daemon install|status|logs`; `set` validiert gegen Schema und zeigt Diagnostic bei Fehler |
| HUM-054 | Golden- und Widget-Tests | M | alchemist im CI-Modus für Queue-Zeile (drei Zustände), Karte, Aktionsleiste, Domain-Panel bekannt/unbekannt, Isolation-Panel |
| HUM-055 | Demo-Skript M4 | S | e2e: Request mit E-Mail und Kundenname, Editor öffnet, „Alle ersetzen", Senden, History zeigt Edited, Audit verifiziert, Export prüft Pseudonyme |
| HUM-090 | Paritaetsluecke zwischen CLI, RPC und UI | S | `humanitl flows decide` nimmt weitere Flows über wiederholbares `--also ID` und legt mit `--remember --remember-host PATTERN` (Aktion aus dem Verdikt, Default `--remember-expires session`) die Regel in derselben `Decide`-Anfrage an, mit `created_from_flow_id` der ersten Id; Textausgabe eine Zeile je Flow plus `remembered …`, `--json` liefert `results[]` und `created_rule`, Exit 1 sobald ein genannter Flow abgelehnt wurde, doppelte Id ist `CLI_004` vor dem Aufruf; M2-Schritt 2 gibt die zwölf npm-Anfragen in einem Aufruf frei und prüft die Herkunft der Regel; Proto, Daemon, Fake und `app/` bleiben unberührt, eine Prüfung auf Feld-Ebene bleibt ausdrücklich offen |
| HUM-092 | Export ist Fachlogik in der Anwendung | L | `ExportFlows`-RPC im Daemon kodiert HAR, JSONL, CSV und curl aus dem Recorder; `app/lib/features/history/export/` entfällt und `grep` findet die vier Encoder-Namen nicht mehr unter `app/lib`; Rust-Encoder sind byte-identisch zu den Fixtures der Dart-Tests, Oberfläche und `humanitl flows export` liefern für dieselbe Auswahl dieselbe Datei (`cmp` endet mit 0); `scripts/ci/check-client-logic.sh` wird bei einem Wiedereinbau rot; `backlog/sprint-2.md` (Zeile 583, HUM-032) und `CONVENTIONS.md` 4.18 korrigiert, damit die Anordnung „in der UI" nicht zurückkommt |
| HUM-157 | `audit.retention_days` hat keinen Leser | M | Entweder löscht der Daemon Records der Kette älter als die Frist und hinterlässt einen Record, den `verify` als dokumentierte Lücke anerkennt, oder der Schlüssel wird gestrichen; das Register der Leser führt ihn danach nicht mehr als `pending`; `docs/SECURITY.md` sagt, was die Kette danach noch beweist (Bestandsaufnahme 2026-09-18, Spezifikation in `backlog/sprint-4.md`) |
| HUM-158 | Ein Export ohne freien Namen meldet `IPC_006` | S | Ein Ordner, in dem jeder Exportname belegt ist, ergibt `AUDIT_008` aus HUM-070 statt `IPC_006`, ohne dass der Daemon gefragt wird (Bestandsaufnahme 2026-09-18, Spezifikation in `backlog/sprint-4.md`) |
| HUM-162 | Der Kopf der Kette hat über den Daemon keinen Zeitpunkt | S | `AuditResponse` trägt den Zeitpunkt des Kopfes, `humanitl --json audit verify` gegen einen Daemon nennt `head.ts` wie die letzte Zeile (aus HUM-156, Spezifikation in `backlog/sprint-4.md`) |
| HUM-163 | Jede Seite der Audit-Tabelle liest die ganze Kette | M | Die Dauer einer Seite über 100 000 Records ist gemessen (vorher rund 400 ms). Neu gefasst am 2026-09-24: Eine Seite prüft jede Zeile nur noch Byte für Byte auf ihre kanonische Form statt sie als JSON zu lesen und liegt über 100 000 Records bei rund 150 ms; die Kosten bleiben linear in der Länge der Kette, die 200 ms erreicht sie bei etwa 130 000 Records. Lesen nur vom Ende ist HUM-226 (aus HUM-156, Spezifikation in `backlog/sprint-4.md`) |
| HUM-226 | Eine Seite der Audit-Tabelle liest von hinten, solange die Kette heil ist | M | Eine Seite ohne Filter kostet unabhängig von der Länge der Kette, gemessen über 100 000 und 1 000 000 Records; bei einem Bruch mitten in der Kette dasselbe Ergebnis wie das Lesen jeder Zeile (aus HUM-163, Spezifikation in `backlog/sprint-4.md`) |
| HUM-169 | `flows watch`: der Ereignisstrom auf der Kommandozeile | S | `humanitl flows watch [--passthrough] [--since ID] [--json]` schreibt jedes `FlowEvent` als eine Zeile, `PARITY` nennt es bei `Humanitl.Subscribe` (aus HUM-078, Spezifikation in `backlog/sprint-4.md`) |
| HUM-170 | `GetConfig` und `GetSessionSummary` haben keinen Ort in der Oberfläche | S | Beide RPCs haben einen Ort in der Oberfläche und eine Zeile in `app/lib/core/parity.dart`, `cargo xtask docs --check` läuft ohne Warnung (aus HUM-078, Spezifikation in `backlog/sprint-4.md`) |

### Sprint 5 — Härtung und Release (M5)

| ID | Titel | Größe | Akzeptanzkriterien |
|---|---|---|---|
| HUM-056 | Fuzzing | M | cargo-fuzz-Targets für Request-Parser-Pfad, Decoder (gzip, brotli, chunked), Regel-Parser; 10 Minuten pro Target in Nightly-CI |
| HUM-057 | Ressourcen-Limits | S | Dekompressions-Ratio-Limit, Body-Caps für Vorschau (8 MB), Timeouts, Backpressure-Test mit 1000 Flows in 10 s |
| HUM-058 | Fehlerpfade im UI | M | Daemon weg ⇒ Setup-Screen, keine veralteten Daten als live; Sandbox-Start-Fehler inline; Timeout-Karte mit Retry-Hinweis; WebSocket-Upgrade-Karte mit ausgesprochener Einschränkung; Streaming-Response live |
| HUM-059 | Dokumentation | M | README (Installation, drei Garantien, Screenshot), SECURITY.md final, THREAT-MODEL.md final, DESIGN.md, Regel-Referenz, Agent-Profile schreiben |
| HUM-086 | Repository auf Englisch | M | Alle Dokumente, Kommentare, ADRs, Backlog-Dateien, Diagnostics-Texte und Commit-Vorlagen ins Englische übersetzen; Deutsch bleibt nur in `app_de.arb`; `CLAUDE.md`, `CONTRIBUTING.md`, `AGENTS.md` auf English-only umstellen; Lint `scripts/ci/lint-docs.sh` prüft, dass keine deutschen Stoppwörter in Doku und Kommentaren stehen; erst nach HUM-059, vor HUM-060 |
| HUM-060 | Release 0.1 | S | Tag `v0.1.0` bzw. Snapshot-Tag `v0.1.0-snapshot.N` per `git push origin <tag>`, tag-getriggerte Release-Action baut das versionierte `.deb` (Version aus dem Tag) und AppImage, erzeugt `SHA256SUMS` (keine Signatur vor 1.0.0, Entscheidung 2026-10-22), hängt beides an ein reguläres GitHub-Release an; Stand 2026-11-04 in `backlog/sprint-5.md`; Abnahme: frisches Debian, `.deb` aus dem Release installieren, App startet, Demo-Skripte M1–M4 grün |
| HUM-061 | Puffer | L | Reserve für MITM-Randfälle, Wayland-Themen, Flutter-Anhebungen |
| HUM-093 | M1-Demolauf raeumt sein Verzeichnis nicht weg | S | `m1_sealed_box.sh` löscht seinen Wegwerf-Baum im vorhandenen `collect()` über den neuen Helfer `e2e_drop_workdir` in `lib.sh` (gesetzt, vorhanden, Präfix `/tmp/hum-e2e-`), den auch M2 nutzt; nach grünem wie rotem Lauf bleibt kein neues `/tmp/hum-e2e-*` zurück, `target/e2e` enthält unverändert dieselben Artefakte, und `E2E_KEEP_WORKDIR=1` behält den Baum und nennt seinen Pfad im Protokoll |
| HUM-098 | Ereignis-Reduzierer steht zweimal in der Anwendung | M | `applyFlowEvent` in `app/lib/core/domain/flow_reducer.dart` ist der einzige Ort, an dem ein `FlowEvent` einen vorhandenen `Flow` fortschreibt; von den sechs heutigen Unterschieden zwischen Warteschlange und Historie bleiben die drei beim Aufrufer (`_ready`, `_arrived`, `_resync` gegen `reload`) und die drei Uebergaenge werden zugunsten der Historie aufgeloest: `FlowEventDecided` und `FlowEventTimedOut` loeschen die Frist, `FlowEventResponseChunk` schreibt `responseSize` auch in der Warteschlange fort; damit steht eine ausscheidende Zeile in `visibleQueueFlows` hinter jeder wartenden, und der Countdown-Text in `request_card.dart:132` bekommt dieselbe `isHeld`-Bedingung wie der Ring; erschoepfende `switch` macht eine neue Variante rot, Mutationsprobe (ein Provider zurueck auf seine eigene Kette) macht einen Test rot |
| HUM-099 | Filtersprache wird an drei Stellen verschieden verstanden | M | `tests/fixtures/filter-language.json` ist die einzige Erwartungstabelle fuer `recorder/src/filter.rs` (volle Sprache), `ipc/src/convert.rs::matches_filter` (bewusst kleinere Lesart, die Tabelle sagt welche Terme sie kennt) und `FakeFlowFilter` im Dart-Fake, mit Bezugspunkt fuer `since:` in Millisekunden seit der Epoche; die belegte Divergenz `upgrade:none` wird auf beiden Seiten repariert (Recorder baut heute `upgrade = 'none'` gegen eine Spalte aus NULL oder `websocket` und trifft nie, der Dart-Fake laesst alles durch), kuenftig `upgrade IS NULL` und im Fake eine Pruefung am Fluss; `fake_daemon_client.dart` wird auf `app/lib/core/ipc/fake/` mit einer Rolle je Datei und hoechstens 500 Zeilen aufgeteilt, ohne dass einer der 30 Importeure angefasst wird |
| HUM-100 | `sandbox/profile.rs` traegt Modell und Pfadaufloesung zugleich | M | `profile/{mod,model,mounts,build}.rs` statt einer Datei mit 2190 Zeilen (Modell samt `SessionContext` 230-714, Einhaenge-Politik 718-1234, Laden und Argumentbau 1236-1795, Tests ab 1797); `mounts.rs` traegt allein die Entscheidung, welcher Pfad des Wirts in der Sandbox sichtbar wird (Symlinks, Schreibweisen, Socket-Suche) und sagt das in seinem Kopfkommentar; keine Verhaltensaenderung, keine umbenannten oeffentlichen Typen, keine Datei ueber 800 Zeilen, `git diff --stat` zeigt ausserhalb von `daemon/crates/sandbox/src/profile*` keine Rust-Aenderung, gleiche Zahl Testfaelle wie vorher (im Commit-Text genannt) und eine Mutationsprobe in `mounts.rs` macht einen Test rot |
| HUM-122 | Regel fuer einen Befehl aus fremdem Wert steht fuenfmal | L | Am 2026-09-06 gegen den Code gemessen: die Regel steht fuenfmal (`summary::copy_command`, `doctor::shell_command`, `proxy::ca::shell_quote`, `sandbox::bwrap_args::shell_quote`, `config::validate::shell_word`) in drei Lesarten -- die ersten beiden lehnen `'a'\''b'` ab, die letzten drei stellen es her, lassen `sanitize_note` aus und gehen ueber `to_string_lossy`, also wird ein Pfad ohne gueltiges UTF-8 ein anderer Pfad. Von 17 Stellen, die einen Befehl mit `format!` bauen, setzen zehn einen rohen Wert ein, darunter `sudo install -m 0755 {binary} /usr/local/bin/opencode` (`agent/opencode.rs:586`) und `chmod 700 {dir}` (`humanitld/main.rs:1110`, dieselbe Zeile, die HUM-075 anderswo behoben hat). Danach: eine beweisende Stelle, jede der zehn geht durch sie oder hat einen Typ, der die geschlossene Menge zusichert; die Anzeigefunktion von `bwrap_args` bleibt und heisst nach ihrer Aufgabe; kein Weg in einen `CopyCommand` mehr ueber `to_string_lossy`; die Mutationsprobe an der woertlichen Pruefung macht auf jeder behobenen Seite einen Test rot |
| HUM-123 | `IPC_005` heisst nach dem Regel-RPC und wird ueberall benutzt | S | Titel im Register wird „Anfrage ungueltig"; der Doc-Kommentar nennt alle neun Faelle mit Datei und Zeile (Operation, Regel, Regel-Id, kein Regelspeicher, Kennung, Pruefsumme, `BodyRef`, `order_by`, Cursor); `docs/DIAGNOSTICS.md` erzeugt mit unveraendertem Anker `#ipc_005`; `rulesRequestInvalid` heisst in Dart `requestInvalid`; ein Test prueft fuer jeden Code, dass sein Titel keinen RPC-Namen traegt, der nicht in seinem Doc-Kommentar steht |
| HUM-124 | Ein Lauf laesst eine Sandbox stehen, und Wartepunkte haben keine Frist | S | **Ursache am 2026-09-06 lokal gefunden:** `Inner::stop` meldet erst `Stopping` und toetet die Sandbox danach; `with_session` nahm vom Stop-Strom nur das erste Ereignis und liess ihn fallen, also scheiterte das naechste `tx.send` und `stop` kehrte vor dem Toeten zurueck. Die Sandboxen von `osc52_does_not_reach_host` und `osc8_and_title_are_inert` laufen mit `while :; do sleep 0.05; done` weiter, und die Testbinaerdatei blockierte beim Beenden im `waitpid` -- jeder Test gruen, danach ein Prozess, der nicht endet. Genau die Signatur der vier CI-Laeufe mit 1 628, 2 144, 2 757 und 13 784 Sekunden gegen 190 Sekunden im gruenen Fall; weil `ci.yml` `cancel-in-progress` setzt, enden sie als `cancelled` statt `failure` und sind in der Laufliste unsichtbar. Abnahme: gleiche Zahl `bwrap` vor und nach einem Lauf, dreimal wiederholt; jeder Stop-Strom bis zum Ende gelesen; kein Wartepunkt ohne Frist; eine abgelaufene Frist nennt Label, letzten Zustand und Ereigniszahl. `cargo-nextest` mit `terminate-after` steht als der allgemeine Weg im Issue, weil Fristen in einer Datei nur eine Datei binden |
| HUM-125 | Hinweiszeile erreicht nur ein Terminal, und erst nach der Pruefung | M | `attend` abonniert `HoldQueue` vor `check_isolation_or_kill` und leert erst nach dem Oeffnen des Terminals, also erzeugt auch ein frueh gehaltener Fluss seine Zeile; die Zeile geht zusaetzlich als `LogLine` in den `Sandbox`-Strom, damit `humanitl run` sie zeigt; `ui.terminal_notices` schaltet nur noch den Rahmen `TerminalOutput.notice` (seit dem 2026-09-07 steht die Zeile nicht mehr im Bytestrom, HUM-042) und `docs/CONFIG.md` sagt das; der leere Zustand des Log-Reiters nennt die Hinweiszeilen; `two_sessions_leave_nothing_behind` bleibt gruen |
| HUM-126 | M1 und M2 lesen ihre Bereitschaft aus einer Fifo ohne Frist | S | `e2e_wait_ready` und `e2e_ready_failed` stehen in `tests/e2e/lib.sh` und werden von M1, M2 und M3 gerufen; `m3_wait_ready` entfaellt; `grep -rn 'mkfifo' tests/e2e/` findet keinen Treffer; ein Server, der nicht hochkommt, beendet M1 und M2 innerhalb von 25 Sekunden mit seinem Protokoll im Text statt nach der Gesamtfrist der CI; ein Selbsttest deckt alle drei Rueckgabewerte und laeuft in `make check` |
| HUM-127 | Der Tray-Befehl gilt nur fuer apt, und dort aendert sich der Paketname | S | `TRAY_INSTALL_COMMAND` (`sandbox/src/doctor/checks.rs:45`) bietet jedem `sudo apt install libayatana-appindicator3-1` an; der Doc-Kommentar daneben sagt selbst, dass die Zeile fuer Debian und Ubuntu gilt. Anders als bei bubblewrap (HUM-044) unterscheidet sich nicht nur der Verwalter, sondern der **Paketname** je Distribution, also reicht die Abbildung aus `os_release.rs` nicht: sie bekommt eine Tabelle (Verwalter, Paketname). Jeder Name wird gegen den Paketindex der Distribution geprueft und die Quelle im Test genannt -- ein falscher Paketname ist schlechter als kein Befehl, weil er eine Fehlersuche in die Irre schickt. Wo kein Name belegt ist, entfaellt der `CopyCommand` und `DOCTOR_009` traegt nur den Satz plus `docs`. Abnahme: `grep -rn 'apt install' daemon/crates/sandbox/src` findet keinen fest verdrahteten Verwalter mehr, und ein Test zeigt fuer jede der vier Distributionsfamilien den erwarteten Befehl oder dessen begruendetes Fehlen |
| HUM-128 | Ein Stopp, den der Client nicht zu Ende hoert, toetet die Sandbox nicht | M | `Inner::stop` meldet erst `Stopping` und ruft `handle.terminate` danach; laesst der Client den Strom fallen, scheitert das naechste `tx.send` und `stop` kehrt vor dem Toeten zurueck. Der Mensch drueckt Stopp, schliesst das Fenster, und der Agent laeuft weiter, bis der Daemon endet -- `--die-with-parent` begrenzt den Schaden, nichts sonst. Aus HUM-124 gemessen: drei Testprozesse standen 45, 40 und 29 Minuten mit je zwei lebenden `bwrap`-Kindern. Danach: die Arbeit des Stopps gehoert dem Daemon, nicht dem RPC-Strom; ein verlorener Empfaenger beendet die Meldungen, nicht das Toeten. Abnahme: ein Stopp, dessen Strom nach dem ersten Ereignis fallen gelassen wird, beendet die Sandbox trotzdem, und ein Test zaehlt dabei die `bwrap`-Prozesse |
| HUM-129 | Der Daemon fragt den Agent-Adapter nie, ob der Start gelingen kann | M | `AgentAdapter::preflight` liefert `AGENT_001` und `AGENT_004`; der CLI-Weg ruft es (`cmd/sandbox.rs:663`), der Daemon-Weg nicht (`ipc/src/sandbox.rs:1944-1946` ruft nur `command`, `env`, `files`). Das trifft den Normalfall: `AGENT_001` schlaegt den Installationsbefehl von OpenCode vor, der nach `$HOME` legt, und das mitgelieferte Profil haengt `$HOME` nicht ein. Am 2026-09-06 mit echtem Daemon gemessen: `humanitl run` endet mit `exit 127, humanitl-shim: exec failed`, `grep -c AGENT_004` findet null -- waehrend `humanitl sandbox argv` fuer denselben Zustand `blocking[AGENT_004]` samt Vorschlag zeigt. Abnahme: der Aufruf steht an genau einer Stelle, die beide Wege erreichen; `Sandbox(Plan)` und `Sandbox(Start)` liefern dieselben Befunde; die Mutationsprobe macht den Test rot |
| HUM-130 | Ein ignoriertes SIGINT des Starters erreicht den Agenten | M | `execve` setzt einen Handler zurueck, behaelt aber `SIG_IGN`: Ein ignoriertes `SIGINT` wandert vom Starter (Hintergrundjob ohne Job-Control, `nohup`, Dienst) durch `bwrap` und Shim bis zum Agenten, der es nach POSIX nicht mehr trappen kann; aus der Bitte, selbst aufzuhoeren, wird nach fuenf Sekunden der Schlag mit 130. Am 2026-09-06 gemessen: 300 ms nach dem Signal stehen `bwrap`, Shim, `sh` und `sleep` unveraendert in `ps`, `sigint_reaches_the_agent_and_keeps_its_exit_code` war aus diesem Kontext acht von acht Laeufen rot und allein im Terminal in 50 ms gruen; ohne unseren Code mit blossem `bwrap` nachgestellt. Zweites Loch derselben Stelle: die `SIGINT`-Quelle der Kommandozeile wurde erst nach dem Start der Sandbox angemeldet, ein Signal in diesem Fenster verschwand spurlos. Abnahme: der Shim setzt im Kind jede Disposition auf `SIG_DFL`, die Kommandozeile meldet ihre Quelle vor dem Start an, ein Test startet ueber `trap '' INT` und verlangt Exit 42 samt freier Ignoriermaske, Mutationsprobe fuer beide Schichten zugleich |
| HUM-131 | Die Aufzeichnung kennt ein Alter, aber keine Menge | M | Begrenzt sind heute einzelne Zeilen (`limits.recorder_max_body_bytes` 33 554 432, `recorder.inline_max_bytes` 262 144) und das Alter (`recorder.retention_days` 180 seit HUM-051, taeglich ueber `purge_daily`), nicht die Summe: keine Obergrenze in Bytes, keine Verdraengung des Aeltesten, keine Untergrenze fuer den freien Platz. Ein Agent, der einen Tag lang grosse Antworten zieht, fuellt bis zu 180 Tage lang, bevor ueberhaupt geloescht wird. Abnahme: `recorder.max_total_bytes` (Vorgabe 2 GiB) verdraengt das Aelteste, `recorder.keep_free_bytes` (Vorgabe 1 GiB) laesst Ruempfe weg statt die Platte zu fuellen und meldet das einmal je Sitzung, beide im Register `effective`, die gemessene Groesse einer Sitzung steht im Commit-Body |
| HUM-132 | Der Entwicklungsbaum schreibt die Platte voll | S | `daemon/target` lag am 2026-09-06 bei 103 GiB, und `cargo clean` gab 107,9 GiB frei; Cargo raeumt alte Artefakte nie von selbst weg. Gemessen auf demselben Stand, jeweils nach `cargo clean` und `cargo build --workspace --all-targets`: 13 GiB mit `debug = 2` (Vorgabe), 6,1 GiB mit `debug = "line-tables-only"`. Abnahme: der Schluessel steht im Workspace mit beiden Zahlen als Begruendung, `make check` mit `STRICT=1` bleibt gruen, ein Backtrace zeigt weiter Datei und Zeile, und `CONTRIBUTING.md` nennt Groessenordnung und Aufraeumbefehl |
| HUM-133 | Ein roter Testlauf in CI nennt seinen Test nicht | S | Drei rote `rust-test`-Laeufe am 2026-09-06 (`3f293f2`, `5ee92ba`, `9bc3717`) tragen als einzige Annotation `Process completed with exit code 2`; die Job-Logs verlangen Schreibrechte (403), und lokal ist der Fehlschlag nicht zu erzeugen (dreimal `cargo test --workspace` auf zwei Kernen, einmal mit den Clients der Konformitaets-Matrix, alles gruen). Abnahme: ein roter Lauf traegt je gefallenem Test eine `::error::`-Annotation mit dem Namen, die volle Ausgabe liegt als Artefakt am Lauf, und `scripts/ci/test-report.sh --self-test` haelt die Auswertung fest |

---

## 9. Nach dem MVP (priorisiert)

1. **Austauschbares Sandbox-Backend, direkt nach Sprint 5.** Wunsch des Nutzers vom 2026-09-23: Die Sandbox unter Humanitl soll sich nach bester Software-Engineering-Art austauschen lassen, nicht nur bwrap, sondern auch Incus (System-Container und VMs über die REST-API von `incusd`), microsandbox (libkrun, Punkt 12) und künftige Backends wie Docker/Podman (Punkt 2) oder Seatbelt (Punkt 11). Ziel ist ein Port, hinter dem jedes Backend ein Adapter ist, ohne dass Daemon, IPC, App oder CLI wissen, welches läuft. Umfang:
   - `SandboxBackend` und `LaunchPlan` werden backend-neutral: Der Plan beschreibt, was gelten soll (Mounts mit Modus, Umgebung, Netz nur über die Tür, seccomp-Politik, Ressourcengrenzen, Terminal, Bericht), nicht wie bwrap es ausdrückt. Die lesbare Policy im Isolation-Panel entsteht aus diesem Plan statt aus der bwrap-Kommandozeile.
   - Die Tür zum Proxy wird ein Begriff mit Varianten (Unix-Socket-Datei, vsock-Port, Container-Netz mit einziger Route), und der Shim beziehungsweise sein Gegenstück im Gast bleibt der einzige Weg nach draußen.
   - Die drei Sandbox-Garantien werden je Backend formuliert und von denselben ESC-Tests geprüft; ein Backend ist erst zulässig, wenn `tests/escape/` gegen es grün ist. `humanitl doctor` und `isolation_check` fragen das gewählte Backend.
   - Auswahl über `sandbox.backend` in `config.toml` und im Profil, Vorgabe bleibt bwrap; ein Backend, dessen Voraussetzungen fehlen (`/dev/kvm`, `incusd`), meldet das als `Diagnostic` mit `why` und `fix`.
   - ADR mit mindestens zwei konkreten Adaptern (bwrap und einer von Incus oder microsandbox), Nachträge zu ADR-0002, ADR-0010 und ADR-0015, `docs/SECURITY.md` und `docs/THREAT-MODEL.md` je Backend. Keine Abstraktion über Fremdbibliotheken hinaus, nur der eine Port.
   - Podman als eigenes Backend (Wunsch des Nutzers vom 2026-10-16), neben Incus und microsandbox. **Gebaut mit HUM-433 und am 2026-12-22 wieder entfernt (GitHub #297, ADR-031):** gleiche Grenze wie bubblewrap, die eigene Kernel-Grenze trägt das Backend `qemu`. Ein normaler, auch rootless laufender Podman-Container teilt sich den Kernel mit dem Host; er isoliert über Namespaces, seccomp und cgroups und ist damit eine Kernel-Grenze weniger als eine VM. Eine eigene Kernel-Grenze bekommt Podman über eine andere OCI-Runtime: `crun` mit libkrun (`--runtime krun` beziehungsweise die Annotation `run.oci.handler=krun`, dieselbe Technik wie microsandbox), Kata Containers (eine leichte VM je Container) oder gVisor (`runsc`, ein Kernel im Userspace, keine VM). Der Spike prüft für Podman beide Stufen gegen die drei Garantien und `tests/escape/`, und die Auswahl nennt dem Nutzer, welche Stufe er bekommt. Wie bei Incus und microsandbox gilt: Fehlt eine Voraussetzung (`/dev/kvm`, die Runtime), meldet das ein `Diagnostic` mit `why` und `fix`.
   - Bis dahin gilt HUM-145: Die Kopplung an bwrap (`tools/coupling-baseline.toml`) darf nur sinken, und neuer Code spricht die Sandbox nur über `SandboxBackend` an. Erster Schritt nach Sprint 5 ist ein Spike, der Incus und microsandbox gegen die drei Garantien misst und die Schnittstelle des Ports festlegt.
2. **M6 Docker-Backend + HTTP/2-Upstream.** Zweite `SandboxBackend`-Impl (`--network none` + UDS + eigenes seccomp-JSON), Image-Layering `humanitl/base → agent-opencode → packs`, Cache-Volumes pro Projekt, UID-Mapping. h2 zum Upstream aus `[experimental]` heben.
3. **M7 Browser.** Issues: HUM-080 Sandbox-Profil `browser` (Chromium-Flags, SPKI-Hash der CA, `AF_UNIX` erlaubt, `humanitl_browser.py` im Pack, Briefing-Zusatz); HUM-081 Reverse-Bridge im Shim und `cdp.sock`; HUM-082 CDP-Client im Daemon (`chromiumoxide`, Screencast, Input, Tab-Liste); HUM-083 gRPC `Browser`-Bidi-Stream (Frame JPEG + Metadaten, Input-Events, Takeover-Flag); HUM-084 Browser-Tab im UI (Frame als `Image.memory`, Klick- und Tastatur-Weiterleitung, Übernahme-Modus mit sichtbarem Rahmen, Tab-Wechsel, „zurück an den Agenten"); HUM-085 Screenshot-Vorschau für das Domain-Panel über denselben Browser (ersetzt M10-Teil). Fallstricke: Chromium braucht `--no-sandbox` in bwrap; Screencast-Frames drosseln (max 10 fps, JPEG 60); Tastatur-Layouts in `dispatchKeyEvent`; nodriver-Versionen pinnen.
4. **M8 Plugin-API.** Externe Detektoren und Aktionen über gRPC, WASM-Detektoren, Nutzer-Katalog, Panel-Slots. Erst wenn drei echte Bedarfe dokumentiert sind.
5. **M9 Response-Moderation.** Rücktausch auch in gestreamten Antworten (Token-Grenzen über Chunk-Puffer), optional Responses halten (`ask` auf Response-Ebene). Dazu der einfache Rücktausch für nicht-gestreamte Text-Antworten (HUM-079), am 2026-09-18 aus dem MVP hierher verschoben.
6. **M10 Domain-Vorschau Live.** Nutzer-getriggerter Favicon/og:title-Fetch host-seitig mit Limits; Screenshot via Playwright in eigener netzwerkbeschränkter Sandbox, als Bild ins UI.
7. **M11 Credential-Injection.** Echte Tokens (GitHub, Registries) nur im Proxy, Sandbox sieht Platzhalter; Push nur auf konfigurierten Branch.
8. **OpenCode-Permission-Bridge.** `opencode serve` SSE + `POST /session/:id/permissions/:id`, OpenCodes eigene Tool-Prompts nativ in Flutter rendern. Weitere Agent-Adapter: Aider, Codex (`--oss`), Claude Code (via `ANTHROPIC_BASE_URL`).
9. **Einrichtungsassistent und freie Wahl des Agenten.** Beim ersten Start führt ein Assistent durch die Einrichtung: Sandbox-Voraussetzungen, Modell-Endpunkt, und welcher Agent in der Sandbox läuft. Zur Wahl stehen OpenCode, pi (https://pi.dev/), Claude Code und ein ganz eigenes Kommando; OpenCode und pi kommen mit einer kleinen Auswahl sinnvoller, vorinstallierter Erweiterungen. Wer seine Einstellungen schon mitbringt, überspringt den Assistenten: eine Konfigurationsdatei, die in den eigenen Dotfiles liegt, beantwortet alle Fragen im Voraus, und der Assistent erscheint dann gar nicht. Baut auf dem `AgentAdapter` aus HUM-037 auf (jeder Agent ein Adapter mit Profil, Standardregeln und Env-Kit) und auf dem generierten Settings-Screen (HUM-069); die Dotfile-Konfiguration ist dieselbe `config.toml` wie heute, nur vollständig genug, dass nichts mehr gefragt werden muss. Wunsch des Nutzers vom 2026-09-18.
10. **WebSocket-Frame-Hold.** Frames anhalten statt nur aufzeichnen.
11. **M12 macOS.** Seatbelt-Backend (Muster sandbox-runtime), gleicher Daemon, gleiche Proto.
12. **M13 microVM.** Firecracker/Kata oder Docker Sandboxes mit vsock-only, für stärkeres Threat Model. Vorgemerkter Kandidat seit 2026-09-11: microsandbox (https://github.com/superradcompany/microsandbox, libkrun, Apache-2.0) als zweites, zuschaltbares Backend neben bwrap, nicht als Ersatz. Stand der Prüfung am 2026-09-11 (v0.6.18): noch Beta, braucht `/dev/kvm` ohne Ausweichweg, die Tür wird ein vsock-Port statt einer Socket-Datei, und der Konsolenkanal zu `agentd` bleibt immer zusätzlich offen, so dass Garantie 2 neu formuliert werden müsste. Geschätzt 45 bis 70 Personentage, davon 9 bis 14 für einen neutralen Port. Voraussetzung ist, dass `SandboxBackend` und `LaunchPlan` backend-neutral werden (die lesbare Policy kommt dann aus einer Policy-Tabelle statt aus der bwrap-Kommandozeile), mit Nachträgen zu ADR-0002, ADR-0010 und ADR-0015; bis dahin hält HUM-145 fest, dass die Kopplung an bwrap nicht wächst.
13. **Upstream-Proxy und Tor.** `Egress`-Adapter `HttpProxy` und `Socks5h` (`tokio-socks`), Config `egress.via`, Regel-Feld `via`, Tor-Check im Isolation-Panel, Leak-Test: kein lokaler DNS-Lookup im Tor-Modus. Nice-to-have.
14. **Flatpak.** UI im Flatpak, Daemon außerhalb.
15. **OpenTelemetry** hinter Cargo-Feature, Team-Kataloge, Regel-Profile teilen.
16. **Pseudonym-Mapping dauerhaft (HUM-048).** Verschlüsselte Zuordnungstabelle im Daemon, Schlüssel im System-Keyring, Mapping-Panel in Editor und History, verschlüsselter Export, dazu das Popover am Diff-Glow mit Aktionen je Fund und „Immer ignorieren" samt Allowlist aus HUM-049. Am 2026-09-18 aus dem MVP hierher verschoben; im MVP lebt die Zuordnung je Sitzung im Speicher.
17. **Settings-Screen vollständig (HUM-069).** Formular aus dem JSON-Schema für alle Felder mit Gruppen, Detailstufen, Suche, Herkunftsanzeige und Zurücksetzen, Live-Neuladen mit `ConfigChanged`, Dateiüberwachung von `config.toml`, Audit-Eintrag je Änderung, Ladebefunde im Formular. Am 2026-09-18 aus dem MVP hierher verschoben; im MVP gibt es ein handgebautes Formular mit neun Einstellungen, wirksam nach Daemon-Neustart.
18. **Englisch als Projektsprache.** Wunsch des Nutzers vom 2026-09-24: Das Projekt wird später vollständig auf Englisch umgestellt, also Dokumente (`docs/`, `BACKLOG.md`, Sprint-Files, ADRs), Kommentare und Doc-Kommentare, `CLAUDE.md`, `AGENTS.md` und `CONVENTIONS.md`. Die Regel „Prosa Deutsch, Bezeichner Englisch" in `CLAUDE.md` gilt bis dahin weiter. Englisch sind schon heute Bezeichner, Commit-Texte, die `en`-Quelle der ARB-Dateien und ab HUM-225 die Release-Notes. Umfang und Zeitpunkt legt ein eigenes Issue fest; mechanisch übersetzen allein reicht nicht, weil Querverweise wie „Abschnitt 4.13" und die Kästchen der Sprint-Files ihren Sinn behalten müssen.
19. **Folgefunde aus Sprint 4 (dritte Umfangsentscheidung 2026-10-01).** Vor der ersten Version nach 0.1.0, in dieser Reihenfolge: Updates und Installation (HUM-186 Versionsabgleich mit „Dienst neu starten", HUM-219 gescheitertes Update stellt den Dienst wieder her, HUM-187 nächtlicher Test auf frischem Debian mit systemd-Sitzung, HUM-222 fremdes Laufzeitverzeichnis ohne `XDG_RUNTIME_DIR`, HUM-227 Verweise beim Entfernen nicht nach Namen löschen, HUM-168 Rückfall für Impeller); Parität nach ADR-018 (HUM-170 `GetConfig` und `GetSessionSummary` in der Oberfläche, HUM-169 `flows watch`, HUM-172 Sprache aus `ui.language`); Umbauten (HUM-166 ein `serve` statt zwei, HUM-223 `daemon install` aufteilen); Kosmetik und Randfälle (HUM-190, HUM-195, HUM-197, HUM-198, HUM-226, HUM-230, HUM-231); Entwicklungsumgebung (HUM-171, HUM-229, HUM-234). Spezifikationen in `backlog/sprint-4.md`.

20. **Parität mit anderen Agent-Sandboxen (Marktanalyse vom 2026-11-14).** Wunsch des Nutzers: Humanitl soll keinem vergleichbaren Werkzeug in etwas nachstehen. Die Analyse nennt vier Stellen, an denen andere vorne liegen; alle vier werden gebraucht:
   - **Zugangsdaten erst am Proxy einsetzen.** agent-sandbox fügt im Proxy Header aus Secret-Dateien des Hosts ein, der Agent sieht die echten Secrets nie; Claude Code zeigt dem Agenten einen Platzhalter und setzt den echten Credential erst am Proxy ein. Bei uns ist das Punkt 7 (M11 Credential-Injection), bisher ohne Spezifikation. Naheliegend, weil der Proxy jede Anfrage schon sieht: Regel oder Server-Eintrag nennt Ziel-Origin und Secret-Verweis (Keyring wie bei `llm.servers`), der Proxy setzt den Header nur für genau diesen Origin, der Agent sieht nur den Platzhalter; ein Platzhalter an einen anderen Origin ist ein Befund und wird gehalten.
   - **Andere lokale Prozesse vom Proxy aussperren.** devsandbox gibt der Proxy-URL einen Schlüssel je Sitzung, so dass andere lokale Prozesse den Proxy nicht benutzen können. Bei uns ist das der offene Kanal K-19 unter macOS (gemeinsames Loopback unter Seatbelt, `docs/THREAT-MODEL.md`); unter Linux erreicht nur die Sandbox die Socket-Datei der Tür. Umsetzung etwa über ein Sitzungsgeheimnis im `Proxy-Authorization` des Agenten, das der Proxy prüft und vor dem Upstream entfernt.
   - **Automatisches Schwärzen.** devsandbox durchsucht ausgehende Anfragen nach Secrets und blockiert oder ersetzt sie automatisch. Bei uns blockiert der Hart-Block Geheimnisse mit stimmender Prüfsumme (HUM-049, HUM-159), und eine Anfrage, auf die eine `redact`-Regel passt, wird gehalten; ungeschwärzt hinaus geht sie nur während einer Pause des Abfangens, solange der Pseudonymisierer fehlt (`docs/SECURITY.md`, Abschnitt „Pausing intercept"). Ersetzen statt halten, auch für Secrets ohne Prüfsumme (Tokens, Schlüssel), und der Rücktausch in Antworten (HUM-079, Punkt 5) sollen bald kommen.
   - **Mehr Agenten.** agent-sandbox unterstützt Claude Code und Codex voll als CLI, dazu weitere; wir unterstützen OpenCode und pi. Claude Code (über `ANTHROPIC_BASE_URL`) und Codex als Adapter nach HUM-037, siehe Punkte 8 und 9, mit Profil, Standardregeln, Env-Kit und je einem e2e-Lauf wie für OpenCode und pi.
   Quelle: Marktanalyse, die der Nutzer am 2026-11-14 in die Sitzung gegeben hat (Vergleich mit agent-sandbox, devsandbox und Claude Code). Vor der Umsetzung je Punkt die Angaben über die anderen Werkzeuge an deren Dokumentation prüfen und im Issue verlinken. Reihenfolge nach der Kernel-Stufe (Sprint 7); je Punkt ein Issue mit Spezifikation.

21. **Firmen-Vorgaben aus einer Datei (Idee des Nutzers vom 2026-11-14, im Hinterkopf behalten).** Eine Firma legt eine Richtliniendatei ab, auf einem internen oder öffentlichen Webserver oder lokal, und trägt deren URI in den Einstellungen ein (oder lädt sie herunter und legt sie in einen festen Ordner). Die Datei nennt beliebig viele Einstellungen, auch nur eine, in zwei Arten:
   - **Erzwungen.** Gilt immer, wird bei jeder Änderung der Datei dynamisch übernommen; in App und CLI ausgegraut mit der Begründung „von Vorgabe fixiert" und der Quelle. Beispiel: `sandbox.min_isolation = "kernel"`.
   - **Vorgabe.** Ein Startwert, den der Nutzer überschreiben darf, wahlweise dauerhaft oder nur bis zur nächsten Sandbox.
   Baut auf der Herkunftsanzeige und den Ebenen der Konfiguration auf (heute: eingebaute Defaults, globale Config, Profile, Umgebung, Kommandozeile; `sandbox.min_isolation` nimmt schon über alle Ebenen den strengsten Wert) und auf den drei Schichten der Agent-Setups (HUM-310: Vorgaben, eigene Änderungen, erzwungen). Format offen (TOML wie `config.toml` liegt nahe, JSON-Schema gibt es schon); vor dem Bau ein Design-Dokument. Offene Punkte für dieses Dokument:
   - Echtheit der Datei: nur `https`, Signatur oder angeheftetes Zertifikat, sonst kann wer das Netz kontrolliert die Sicherheit abschalten statt einschalten. Erzwungene Werte dürfen nur strenger machen, wo „strenger" definiert ist; eine Vorgabe, die schwächt, ist höchstens ein Startwert.
   - Abruf durch den Daemon auf dem Host, nie durch den Agenten; Verhalten ohne Netz (letzte gültige Fassung behalten, nie still auf „keine Vorgaben" fallen).
   - Wer die URI selbst setzen und entfernen darf: Kann der Nutzer sie löschen, ist „erzwungen" nur eine Empfehlung. Für echte Durchsetzung muss die URI aus einer Ebene kommen, die der Nutzer nicht ändert (systemweite Datei unter `/etc` bzw. MDM-Profil unter macOS); sonst ehrlich als „Vorgabe des Teams" benennen. Antwort des Nutzers vom 2026-11-14: Der Nutzer darf die Vorgabedatei selbst abschalten, aber nur nach erneuter Anmeldung (Passwort des Nutzers oder Ähnliches, etwa über polkit bzw. die Anmeldung des Systems), damit es niemand an einem ungesperrt liegenden Rechner kann; das Wie klärt das Design-Dokument.
   - Audit-Eintrag, wenn sich die Vorgaben ändern oder der Nutzer eine Vorgabe überschreibt.
22. **Einen eigenen Proxy dahinter schalten (Idee des Nutzers vom 2026-11-15, im Hinterkopf behalten).** Humanitl übernimmt die Isolierung und eine erste Schicht, etwa nur Sperrregeln; was nicht gesperrt wird, reicht der Daemon an einen MITM-Proxy weiter, den der Nutzer selbst wählt, und dort fällt die Einzelfallentscheidung. Der Halt von Humanitl ist dann nur ein Vorfilter. Vor dem Bau ein Design-Dokument. Offene Punkte:
   - TLS: Humanitl entschlüsselt und verschlüsselt zum zweiten Proxy neu (der braucht dann Vertrauen in die CA von Humanitl), oder reicht nicht gesperrte Verbindungen ungeöffnet durch (dann sieht Humanitl nur den Host).
   - Welche Regeln in Humanitl bleiben: nur Sperren oder auch Freigaben; wie Halt, Fristen und die Frist des zweiten Proxys zusammenspielen.
   - Audit und Aufzeichnung: was der zweite Proxy entschieden hat, kommt ins Audit von Humanitl.
   - Zugangsdaten des zweiten Proxys als Verweis in den Schlüsselbund wie `llm.api_key_ref`.
   - Die Verbindung zum zweiten Proxy baut der Daemon auf dem Host auf, nie die Sandbox; die drei Garantien bleiben unberührt.
23. **Agent-Depot (Wunsch des Nutzers vom 2026-11-16).** Agenten wie Claude Code, Codex oder `agy` sollen nicht auf dem Host installiert werden müssen. Ein Depot je Agent unter dem Datenordner des Daemons hält Programm, Konfiguration und Anmeldung; Installation und Anmeldung laufen einmal in einer Humanitl-Sandbox, jede spätere Sandbox nimmt alles von dort. Wahlweise je Agent (`agents.source`, Vorgabe `host`), jederzeit zurück, Daten bis `agents remove`; die Firmen-Vorgabedatei (Punkt 21) darf `depot` festlegen. In der Sitzung ist das Programm nur lesbar und die Konfiguration eine schreibbare Kopie, die mit der Sitzung verworfen wird; zurück ins Depot kommt nur die geprüfte Zugangsdatei. Entscheidung in [ADR-0023](docs/adr/0023-agent-depot.md), Issues HUM-518 bis HUM-523 in `backlog/sprint-7.md`.
24. **Startfenster, Terminal-Client und Sitzungen, die ihr Terminal überleben (Wunsch des Nutzers vom 2026-11-17).** Die App öffnet nie eine Sitzung ohne Projekt: Ohne Projekt gestartet (etwa aus einem Starter wie vicinae, wo der Nutzer an `SANDBOX_049` lief) zeigt sie ein Startfenster wie IntelliJ mit laufenden Sitzungen, zuletzt genutzten Projekten (Projekt, Agent, Zeit), „Neu" (Ordner, Agent, Profil), Aufräumen mit Bestätigung, die genau nennt, was gelöscht wird, und den globalen Einstellungen als Reiter; in der Sitzung bleiben die Einstellungen das Sheet von unten, beide aus einer Komponente. `humanitl app [.]` öffnet das Startfenster, `.` wählt den aktuellen Ordner vor. Alle Einstellungen gibt es auch als TUI auf ratatui, aus demselben Katalog des Daemons und über dieselben RPC, aufrufbar aus der CLI und aus einer laufenden Terminal-Sitzung. Der erste Start in einem unbekannten Ordner (`humanitl go`, ebenso „Neu" im Startfenster) zeigt einen einzigen Bildschirm mit Vorgaben und dem Fokus auf „Start", Details nur hinter „Anpassen…"; die Wahl wird je Projekt gespeichert, beim nächsten Mal kein Bildschirm, mit `--yes`, ohne Terminal oder mit `--json` die Vorgaben und eine Zeile dazu. `humanitl go claude` startet den Agenten aus Host oder Depot im aktuellen Ordner mit Ladeanimation und dann im Vollbild; eine Präfixtaste wie bei tmux wechselt die Ansicht (Einstellungen, Interceptor) oder hängt ab, Schließen hängt ab statt zu beenden, und App oder ein anderes Terminal hängen sich an. Dazu ein Rückfall für den macOS-Runner des Releases. Antworten des Nutzers vom 2026-11-17: Befehl `humanitl settings`, Projektwahl auf dem Host im Daemon statt im Projektordner, `go` mit `--dir`, `--disposable`, `--rw`, `--ro`, `--kernel`, Präfixtaste `Ctrl+B` wie tmux, Abhängen beim Schließen nur für `go`, Glocke bei neuem Halt, mehrere Sitzungen zugleich später; den Umfang des Aufräumens hat der Nutzer am 2026-11-18 bestätigt. Entscheidung in [ADR-0024](docs/adr/0024-terminal-client-and-start-window.md), Issues HUM-530 bis HUM-548 und der Kandidat HUM-549 in `backlog/sprint-8.md`, ab HUM-539 als GitHub-Issues #5 bis #14. **Stand 2026-11-23 (#14): mit Sprint 8 gebaut.** Projektregister und Projektwahl, `humanitl projects`, Einstellungskatalog im Daemon, Startfenster mit Erststart-Bildschirm, `humanitl app`, `humanitl settings`, `humanitl go [AGENT]` mit Erststart-Bildschirm, Präfixtaste `Ctrl+B` mit Einstellungen und Interceptor über dem Agenten, Glocke bei neuem Halt (`terminal.bell_on_hold`), Abhängen beim Schließen (`terminal.on_close`) und ein zweites `go`, das sich anhängt. Wo der Bau vom ADR abweicht, steht im Nachtrag vom 2026-11-23; die Anleitung ist [`docs/guides/getting-started.md`](docs/guides/getting-started.md). Offen: mehrere Sitzungen je Daemon (#16) und die Prüfung je ausgeliefertem Agenten, dass er nach einer Ansicht neu zeichnet (Rundgang des Eigentümers).

---

## 10. Risiken und Gegenmaßnahmen

| Risiko | Gegenmaßnahme, wann |
|---|---|
| Sandbox-Escape über einen nicht bedachten Pfad (vererbte FDs, `/proc/net`, io_uring) | Escape-Tests vor dem Proxy schreiben (Sprint 0/1), FD-Enumeration beim Agent-Start, externes Review der bwrap-Zeile vor 0.1 |
| MITM-Randfälle blockieren die Demo (h2 ALPN, chunked, SSE durch Bun-fetch) | Konformitäts-Matrix Sprint 1, h1-Upstream erzwingen, h2 hinter Flag |
| OpenCode telefoniert beim Start nach Hause und flutet die Queue | Default-Regeln + Metrik „≤ 1 gehaltener Request vor erstem Prompt" (Sprint 3) |
| Eine Komponentenbibliothek vor 1.0 bricht jede Release | Entschärft: HUM-035 nimmt am 2026-09-04 keine auf. `packages/ui` steht auf reinem Flutter, der Wrapper bleibt als Naht für eine spätere Bibliothek |
| Solo-Scope-Creep (Katalog, Docker, Plugins) | Abschnitt 9 ist die Grenze, Demo-Skript grün ist Merge-Bedingung |
| Nutzer klickt unter Last „Allow all" | Gruppierung, Katalog-Identität, Batch nur pro Host, Confirm bei Block-all |
| LLM-Host ist geteilt und ungeschützt (Ollama ohne Auth) | Setup-Satz „Nur eine Maschine, die du kontrollierst", Findings-Warnung im Passthrough, Threat Model dokumentiert |
| Wayland/NVIDIA-Rendering mit Impeller | Früh testen (Sprint 1), `--no-enable-impeller` als Fallback dokumentieren |

---

## 11. Quellen (Auswahl)

Isolation: anthropic-experimental/sandbox-runtime (github.com/anthropic-experimental/sandbox-runtime), Claude Code Sandboxing (code.claude.com/docs/en/sandboxing), OpenAI Codex linux-sandbox README (github.com/openai/codex/blob/main/codex-rs/linux-sandbox/README.md), bubblewrap Manpage (manpages.debian.org/trixie/bubblewrap), Docker Sandboxes (docs.docker.com/ai/sandboxes), Landlock (man7.org/linux/man-pages/man7/landlock.7.html), Moby internal-network DNS advisory GHSA-mq39-4gv4-mvpx.

Proxy: hudsucker (github.com/omjadas/hudsucker), mitmproxy Flow-API und Modes (docs.mitmproxy.org), rama (github.com/plabayo/rama), coder/boundary (github.com/coder/boundary), pipelock (github.com/luckyPipewrench/pipelock), mockttp (github.com/httptoolkit/mockttp), ZAP Break API (zaproxy.org/docs/api), Burp Scope (portswigger.net/burp/documentation/desktop/tools/target/scope), gitleaks (github.com/gitleaks/gitleaks), ripsecrets (github.com/sirwart/ripsecrets), Presidio (presidio.dataprivacystack.org), Dart `redact` (pub.dev/packages/redact).

Agent: OpenCode Providers/Tools/Permissions/Server/Network (opencode.ai/docs), Ollama-Integration (docs.ollama.com/integrations/opencode), Claude Code Network Config (code.claude.com/docs/en/network-config), Aider Ollama (aider.chat/docs/llms/ollama.html), Codex Config (developers.openai.com/codex/config-basic).

UX: Burp Intercept, ZAP Breakpoints, Caido Intercept, Charles/Proxyman Breakpoints, HTTP Toolkit Rewriting, OpenSnitch Pop-ups (github.com/evilsocket/opensnitch/wiki), Little Snitch Alert (help.obdev.at), Tranco (tranco-list.eu), Public Suffix List (publicsuffix.org).

Flutter: Flutter 3.47 Release Notes (docs.flutter.dev/release), shadcn_flutter (pub.dev/packages/shadcn_flutter), forui, two_dimensional_scrollables, riverpod 3, grpc-dart UDS (github.com/grpc/grpc-dart/issues/299), re_editor, xterm2, flutter_pty, window_manager, tray_manager, flutter_local_notifications_linux, fastforge (github.com/fastforgedev/fastforge), flatpak-flutter (github.com/TheAppgineer/flatpak-flutter), Flathub-Diskussion zu bwrap im Flatpak (discourse.flathub.org/t/3572), alchemist.
