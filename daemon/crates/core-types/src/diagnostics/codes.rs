//! Das Register aller Diagnose-Codes.
//!
//! Jeder Code steht genau einmal hier, mit Bereich, Titel und Anker in
//! `docs/DIAGNOSTICS.md`. Eine Nummer wird nie wiederverwendet: ein
//! zurückgezogener Code bleibt als `#[deprecated]` stehen, damit ein alter
//! Screenshot, ein Fehlerbericht oder eine Zeile in `audit.jsonl` weiterhin
//! eindeutig bleibt.
//!
//! Neue Codes kommen mit dem Issue, das den Fehlerpfad einführt, und zwar
//! innerhalb des reservierten Bereichs (siehe [`AREAS`]).

use super::DiagnosticCode;

/// Ein Eintrag des Registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeInfo {
    /// Der Code selbst.
    pub code: DiagnosticCode,
    /// Der Bereich in Kleinbuchstaben, zum Beispiel `sandbox`.
    pub area: &'static str,
    /// Der feste Teil der Meldung. Der veränderliche Teil ist `why`.
    ///
    /// Englisch wie `why` (GitHub #265): Titel und Grund eines Befunds
    /// stehen in derselben Sprache. Die Kommandozeile übersetzt keinen von
    /// beiden, und die App nimmt Titel und Grund aus ARB, wo sie den Code
    /// kennt; wo nicht, bleiben beide Englisch. Die älteren deutschen Titel
    /// sind seither die englischen ARB-Titel ihres Codes (`diag<CODE>Title`
    /// in `app_en.arb`).
    pub title: &'static str,
    /// Anker in `docs/DIAGNOSTICS.md`, immer `#` plus Code in Kleinbuchstaben.
    pub docs_anchor: &'static str,
    /// Was den Befund auslöst, in einem Satz.
    ///
    /// Aus der Stelle gelesen, die ihn baut, nicht aus der Spezifikation: Der
    /// Satz sagt, wann dieser Code entsteht, damit ein Mensch von der Meldung
    /// zur Ursache kommt (HUM-068).
    pub trigger: &'static str,
    /// Was dagegen hilft, in einem Satz.
    ///
    /// Nennt die `FixAction`, die an dieser Stelle dranhängt, oder sagt
    /// ausdrücklich, dass es keine gibt und warum.
    pub fix_hint: &'static str,
}

/// Ein reservierter Nummernbereich.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AreaInfo {
    /// Der Bereich in Kleinbuchstaben.
    pub area: &'static str,
    /// Das Präfix der Codes, in Großbuchstaben.
    pub prefix: &'static str,
    /// Kleinste Nummer des Bereichs.
    pub first: u16,
    /// Größte Nummer des Bereichs.
    pub last: u16,
    /// Wofür der Bereich gedacht ist.
    pub note: &'static str,
}

/// Die reservierten Bereiche (`backlog/CONVENTIONS.md` 4.6).
///
/// Ein Code außerhalb seines Bereichs ist ein Fehler; der Test
/// `codes_stay_inside_their_area` prüft das.
pub static AREAS: &[AreaInfo] = &[
    AreaInfo {
        area: "daemon",
        prefix: "DAEMON",
        first: 1,
        last: 19,
        note: "001-004 Start, Erreichbarkeit, Version des Hintergrunddienstes, \
               005-008 die Nutzer-Unit von `daemon install` (HUM-044), \
               009 Abschied (HUM-142), 010 Nutzersitzung, 011 Binaries aus \
               dem `AppImage`, 012 `journalctl` (HUM-070), 013 der von \
               systemd übergebene Socket (HUM-053), 014 `daemon uninstall` \
               (HUM-077)",
    },
    AreaInfo {
        area: "ipc",
        prefix: "IPC",
        first: 1,
        last: 9,
        note: "gRPC-Schnittstelle, Token, Aufrufe gegen den Zustand",
    },
    AreaInfo {
        area: "config",
        prefix: "CONFIG",
        first: 1,
        last: 39,
        note: "001-006 Datei, Schlüssel, Wertebereiche, 007-009 Profile (HUM-066), \
               010-012 Test-Wurzel und ihr Flag (HUM-087), 013 der Projektordner \
               der Einrichtung (HUM-044), 017-018 Editor und Gruppenschlüssel \
               (HUM-070), 019-020 der Zugangsschlüssel des Modells (HUM-140, \
               Bereich dafür bis 029 erweitert), 021 die gespeicherten \
               Modellserver (HUM-289), 022 der Server des Projekts (HUM-405), \
               023 ein entfallener Wert einer Einstellung (HUM-464), 024 die \
               Wahl für dieses Projekt (HUM-532), 025 die Datenorte für `uninstall.sh` \
               (HUM-550), 026-030 der Zustand des Schlüsselbunds (GitHub #334, Bereich \
               dafür bis 039 erweitert)",
    },
    AreaInfo {
        area: "sandbox",
        prefix: "SANDBOX",
        first: 1,
        last: 69,
        note: "001-006 Launcher und Profil, 007 Bridge-Richtung, 010-012 Start-Fehler, \
               019 verweigerte Versuche ungemeldet (HUM-138), 020-025 /work-Härtung (HUM-043), \
               030-032 Arbeitskopie (HUM-350), 033 Vorgabe fällt auf direkt zurück \
               (HUM-357), 034-036 und 048 Wahl des Backends, Untergrenze der Isolation und \
               Zulassung (HUM-431), 037-040, 043 und 044 entfallen \
               mit dem Podman-Backend (GitHub #297), 041 Sandbox einer früheren Session, 042 und 049 \
               Einhängungen (HUM-437), 045-047 die Stufe „Eigener Kernel“ (HUM-464), 050 Dienstverwalter des \
               Nutzers (HUM-434), 051 beschreibbare Erweiterung unter der Stufe „Eigener Kernel“ \
               (HUM-466), 053 Start ohne Projektordner (HUM-532), 054 Aufräumplan in Gebrauch \
               oder veraltet (HUM-533), 055 stummes vsock-Gerät der Stufe „Eigener Kernel“ (HUM-486), \
               056 Stufe der ersten Einrichtung startet hier nicht (GitHub #231), \
               057 entfallene Isolationsstufe (GitHub #297), 058 Sperre durch AppArmor \
               (GitHub #343), 059 Verweis am Ziel einer Einhängung und 060 gescheiterter Startversuch der ersten Einrichtung \
               (GitHub #346, Bereich dafür bis 069 erweitert)",
    },
    AreaInfo {
        area: "proxy",
        prefix: "PROXY",
        first: 1,
        last: 19,
        note: "Anfragen, Caps, Protokoll, 010-011 Grenzen der Verbindung (HUM-120), \
               012-019 Entscheidungs-Proxy hinter Humanitl (HUM-511)",
    },
    AreaInfo {
        area: "tls",
        prefix: "TLS",
        first: 1,
        last: 9,
        note: "CA, Zertifikate, Handschlag",
    },
    AreaInfo {
        area: "llm",
        prefix: "LLM",
        first: 1,
        last: 19,
        note: "LLM-Endpunkt und seine Antworten, 009 der Zugangsschlüssel (HUM-140), \
               010-011 Inferenz bei einem Anbieter außerhalb dieses Rechners (HUM-516, \
               Bereich dafür bis 019 erweitert)",
    },
    AreaInfo {
        area: "rules",
        prefix: "RULES",
        first: 1,
        last: 19,
        note: "001-008 Regeldatei und Muster, 009-011 Regelspeicher (HUM-027)",
    },
    AreaInfo {
        area: "findings",
        prefix: "FINDINGS",
        first: 1,
        last: 9,
        note: "Detektoren für Secrets und personenbezogene Daten",
    },
    AreaInfo {
        area: "catalog",
        prefix: "CATALOG",
        first: 1,
        last: 9,
        note: "Gebündelter Domain-Katalog und Rangliste",
    },
    AreaInfo {
        area: "terminal",
        prefix: "TERM",
        first: 1,
        last: 9,
        note: "Terminal-Anbindung des Agenten",
    },
    AreaInfo {
        area: "recorder",
        prefix: "RECORDER",
        first: 1,
        last: 9,
        note: "Datenbank und Blob-Speicher",
    },
    AreaInfo {
        area: "limits",
        prefix: "LIMIT",
        first: 1,
        last: 9,
        note: "Budgets und Zeitgrenzen",
    },
    AreaInfo {
        area: "audit",
        prefix: "AUDIT",
        first: 1,
        last: 9,
        note: "manipulationserkennbares Protokoll und Export",
    },
    AreaInfo {
        area: "doctor",
        prefix: "DOCTOR",
        first: 1,
        last: 19,
        note: "Selbsttest der Installation",
    },
    AreaInfo {
        area: "cli",
        prefix: "CLI",
        first: 1,
        last: 9,
        note: "Kommandozeile und ihre Vorbedingungen",
    },
    AreaInfo {
        area: "ui",
        prefix: "UI",
        first: 1,
        last: 9,
        note: "Oberflaeche und was ihr die Arbeitsumgebung verweigert",
    },
    AreaInfo {
        area: "agent",
        prefix: "AGENT",
        first: 1,
        last: 29,
        note: "001-007 Agent-Adapter: Startkommando, Vorlagen, Vorprüfung vor dem Start; \
               008-029 isoliert installierte Agenten (ADR-0023, HUM-518 bis HUM-520)",
    },
    AreaInfo {
        area: "edit",
        prefix: "EDIT",
        first: 1,
        last: 9,
        note: "Die bearbeitete Anfrage einer `AllowEdited`-Entscheidung (HUM-047)",
    },
    AreaInfo {
        area: "hold",
        prefix: "HOLD",
        first: 1,
        last: 9,
        note: "Was eine Freigabe verweigert, obwohl ein Mensch sie wollte: \
               004 ein bestätigtes Geheimnis unter \
               `hold.hard_block_checksum_secrets` (HUM-049); 001-003 sind nicht \
               vergeben",
    },
    AreaInfo {
        area: "update",
        prefix: "UPDATE",
        first: 1,
        last: 9,
        note: "Updates of Humanitl itself (HUM-382): asking GitHub for the \
               latest release, the signed manifest, the download and the \
               exchange of the app bundle",
    },
];

macro_rules! registry {
    ($(
        $(#[$meta:meta])*
        $ident:ident => $area:literal, $title:literal, $anchor:literal,
            $trigger:literal, $fix_hint:literal;
    )*) => {
        $(
            $(#[$meta])*
            pub const $ident: DiagnosticCode = DiagnosticCode(stringify!($ident));
        )*

        /// Alle bekannten Codes, in der Reihenfolge des Registers.
        pub static CODES: &[CodeInfo] = &[
            $(
                CodeInfo {
                    code: $ident,
                    area: $area,
                    title: $title,
                    docs_anchor: $anchor,
                    trigger: $trigger,
                    fix_hint: $fix_hint,
                },
            )*
        ];
    };
}

registry! {
    /// Der Hintergrunddienst läuft nicht oder der Socket antwortet nicht.
    DAEMON_001 => "daemon", "Background service not reachable", "#daemon_001",
        "Der Client findet keinen Socket oder kein Token unter dem Laufzeitpfad, oder die Verbindung dorthin scheitert. Oder Laufzeitverzeichnis und Token gehören nicht dem eigenen Konto, sind ein Symlink oder für Gruppe und Andere offen; dann liest der Client das Token nicht (HUM-212).",
        "Ohne Unit richtet `InstallService` sie ein (`humanitl daemon install`); mit der Unit aus `daemon install` startet `CopyCommand` sie (`systemctl --user start humanitld.service`), mit dem Paket (Dienst und Socket, nicht aus einem `AppImage`) seinen Socket (`systemctl --user start humanitld.socket`); liegen Paket und Unit des Nutzers zugleich da, verdeckt diese das Paket, und `InstallService` räumt es auf. `humanitld` im Vordergrund ist der Weg für die Fehlersuche und steht in der Dokumentation, nicht im Vorschlag (HUM-189). Bei offenen Rechten `CopyCommand` mit `chmod go-rwx`; bei fremdem Besitzer oder Symlink kein Fix. Nur im `/tmp`-Rückfall `OpenUrl` auf die Anleitung, wie man ein eigenes `XDG_RUNTIME_DIR` unter dem Heimatverzeichnis für die ganze Anmeldung setzt (`docs/INSTALL.md`); es gilt nach einer neuen Anmeldung. Läuft die Kommandozeile als root, gibt es keinen dieser Vorschläge: Der Grund beginnt mit „Humanitl runs as root; start it as your own user“, denn der Hintergrunddienst gehört zum eigenen Konto.";
    /// Client und Hintergrunddienst sprechen unterschiedliche Fassungen der Proto-Datei.
    DAEMON_002 => "daemon", "Incompatible protocol version", "#daemon_002",
        "Der Hintergrunddienst meldet eine andere Hauptversion des Vertrags als die Kommandozeile spricht.",
        "`CopyCommand`: beide Seiten auf denselben Stand bringen.";
    /// Der Socket des Hintergrunddienstes ist bereits belegt (zweite Instanz oder verwaister Socket).
    DAEMON_003 => "daemon", "Socket already in use", "#daemon_003",
        "Auf dem Socket lauscht schon ein Hintergrunddienst, oder eine verwaiste Datei liegt darauf.",
        "Kein Fix-Knopf: Der Text nennt die laufende Instanz und den Pfad.";
    /// Laufzeitverzeichnis oder Socket-Datei konnte nicht angelegt werden.
    DAEMON_004 => "daemon", "Runtime directory or socket cannot be created", "#daemon_004",
        "Das Laufzeitverzeichnis fehlt, ist nicht privat, lässt sich nicht anlegen, oder der Socket-Pfad ist länger als `sun_path` erlaubt.",
        "Meist ohne Fix — der Text nennt Pfad und Grund; beim zu langen Pfad `SetEnv` für ein kürzeres `XDG_RUNTIME_DIR`. Gehört das Laufzeitverzeichnis einem anderen Konto oder ist es ein Symlink (HUM-212), ohne Fix; nur im `/tmp`-Rückfall `OpenUrl` auf die Anleitung, wie man ein eigenes `XDG_RUNTIME_DIR` unter dem Heimatverzeichnis für die ganze Anmeldung setzt (`docs/INSTALL.md`); es gilt nach einer neuen Anmeldung.";
    // HUM-044: `humanitl daemon install`. Der Befehl schreibt eine Datei auf
    // den Rechner des Menschen; jeder Weg, auf dem das schiefgehen kann, hat
    // hier seinen eigenen Code, damit die Zeile in der Oberfläche sagt, was
    // wirklich passiert ist.
    /// Unter `~/.config/systemd/user/humanitld.service` liegt eine Unit, die
    /// Humanitl nicht geschrieben hat.
    ///
    /// Erkannt an der Marke in der ersten Zeile. Der Befehl weigert sich dann
    /// und überschreibt nichts: Die Datei bestimmt, was beim Anmelden startet,
    /// und wer sie von Hand geschrieben hat, hat einen Grund dafür gehabt. Der
    /// Vorschlag ist, sie beiseitezulegen (HUM-044). Dasselbe gilt, wenn das
    /// Paket seine Units mitbringt und eine fremde Datei unter
    /// `~/.config/systemd/user` sie verdeckt (HUM-211).
    DAEMON_005 => "daemon", "A foreign unit file is not overwritten", "#daemon_005",
        "Unter dem Unit-Pfad liegt eine Datei, deren erste Zeile nicht die Marke von Humanitl trägt, oder etwas anderes als eine gewöhnliche Datei; mit dem Paket verdeckt sie dessen Unit. Oder die eigene Unit änderte sich zwischen Ansage und Verschieben (dann liegt sie womöglich unter `.bak`, der Befund sagt es).",
        "`CopyCommand`, das die fremde Datei unter einen freien Namen beiseitelegt (`mv -n -- … .bak`); ein `--force` gibt es mit Absicht nicht.";
    /// Die Unit-Datei ließ sich nicht schreiben.
    ///
    /// Das Verzeichnis war nicht anlegbar, die Datei nicht schreibbar oder das
    /// Umbenennen scheiterte. Geschrieben wird über eine Nachbardatei und
    /// `rename`, also bleibt im Fehlerfall entweder die alte Fassung stehen
    /// oder gar keine — nie eine halbe (HUM-044). Auch, wenn eine eigene
    /// ältere Unit sich nicht lesen oder beiseitelegen lässt (HUM-211).
    DAEMON_006 => "daemon", "Unit file cannot be written", "#daemon_006",
        "Die Unit-Datei lässt sich nicht lesen, schreiben oder beiseitelegen (Rechte, Verzeichnis, Dateisystem, kein freier Name).",
        "`CopyCommand` mit dem Pfad, sonst der Verweis auf die Dokumentation.";
    /// Neben der laufenden Kommandozeile liegt kein `humanitld`.
    ///
    /// `ExecStart` entsteht aus `std::env::current_exe()` und dem Nachbarn
    /// dieses Pfades, nie aus `PATH` und nie aus einem Konfigurationswert: Was
    /// beim Anmelden startet, soll dieselbe Fassung sein wie das Programm, das
    /// die Unit geschrieben hat (HUM-044).
    DAEMON_007 => "daemon", "humanitld is not next to humanitl", "#daemon_007",
        "Neben der laufenden Kommandozeile liegt kein `humanitld`, das die Unit starten könnte — oder der eigene Pfad ist gar nicht zu ermitteln.",
        "`CopyCommand` mit `ls -l` auf den erwarteten Pfad; im zweiten Fall kein Fix.";
    /// systemd hat die geschriebene Unit nicht übernommen.
    ///
    /// `systemctl --user daemon-reload` oder `enable --now` ist mit einem
    /// Fehler zurückgekommen. Was dieser Aufruf geschrieben hat, wird dabei
    /// zurückgenommen: Eine Unit, die systemd nicht annimmt, soll nicht
    /// liegenbleiben und beim nächsten Anmelden von selbst auftauchen
    /// (HUM-044).
    ///
    /// Derselbe Code, wenn die Unit aus einem anderen Verzeichnis geladen wird:
    /// Der systemd-Verwalter sucht unter einem anderen `XDG_CONFIG_HOME` als die
    /// Kommandozeile, die sie geschrieben hat. Der Satz nennt dann beide
    /// Verzeichnisse, und der Vorschlag ist `systemctl --user show -p UnitPath`
    /// (HUM-217).
    DAEMON_008 => "daemon", "systemd did not take the unit", "#daemon_008",
        "`systemctl --user` hat die geschriebene Unit nicht übernommen oder nicht gestartet, oder die Unit wird aus einem anderen Verzeichnis geladen als dem, in das `humanitl` sie geschrieben hat.",
        "`CopyCommand` mit `systemctl --user status humanitld`, dem Aufruf, der sagt, was systemd stört; wird die Unit aus einem anderen Verzeichnis geladen, `systemctl --user show -p UnitPath`.";

    /// Das Token aus `$XDG_RUNTIME_DIR/humanitl/token` fehlt oder passt nicht.
    IPC_001 => "ipc", "Invalid token", "#ipc_001",
        "Das Session-Token fehlt, ist unlesbar oder passt nicht zu dem des Hintergrunddienstes.",
        "In der Kommandozeile `CopyCommand` mit `humanitld`, der das Token neu schreibt; im Hintergrunddienst ohne Fix.";
    /// `AllowEdited` kam für mehr als einen Flow; eine bearbeitete Anfrage gilt
    /// immer genau einem.
    IPC_002 => "ipc", "Sending an edited version needs exactly one request", "#ipc_002",
        "`AllowEdited` kam mit keiner oder mehr als einer Flow-Id.",
        "Kein Fix: Ein bearbeiteter Anfrage-Rumpf gehört zu genau einem Fluss.";
    /// Der Flow wartet nicht mehr; die Entscheidung kommt zu spät.
    IPC_003 => "ipc", "Request no longer waits for a decision", "#ipc_003",
        "Der genannte Fluss wartet nicht mehr: entschieden, abgelaufen oder nie gehalten.",
        "Kein Fix: Die Warteschlange zeigt den aktuellen Stand.";
    /// Die `Decide`-Anfrage lässt sich so nicht ausführen: keine Flow-Id, keine
    /// Entscheidung, eine unlesbare Flow-Id oder eine bearbeitete Anfrage, die
    /// sich nicht lesen lässt oder über `limits.hold_body_cap_bytes` liegt. Der
    /// Grund steht im Befund. Fehlt die Entscheidung, wird sie nie zu `Allow`
    /// ergänzt.
    IPC_004 => "ipc", "Invalid decision", "#ipc_004",
        "Eine `Decide`-Anfrage ist in sich widersprüchlich, etwa ohne Entscheidung oder mit unbekanntem Fluss.",
        "Kein Fix: Der Text nennt das Feld, das nicht stimmt.";
    /// Die `Rules`-Anfrage lässt sich so nicht ausführen: keine Operation, eine
    /// fehlende oder unlesbare Regel, eine unbekannte Regel-Id, oder der Hintergrunddienst
    /// läuft ohne Regelspeicher. Eine abgelehnte Anfrage ändert nichts
    /// (HUM-027).
    IPC_005 => "ipc", "Invalid rules request", "#ipc_005",
        "Eine `Rules`-Anfrage verlangt etwas, das der Regelspeicher nicht tun kann, etwa eine mitgelieferte Regel zu löschen.",
        "Kein Fix: Der Text nennt die Regel und den Grund.";
    /// Den RPC gibt es, aber dieser Hintergrunddienst hat nicht, was er dafür braucht:
    /// keine Endpunkt-Probe etwa, weil sich der Verbindungsstapel aus der
    /// Konfiguration nicht bauen ließ. Der Unterschied zu `UNIMPLEMENTED` ist
    /// für den Client wichtig: Das eine ändert sich mit einem Update, das
    /// andere mit dem Start (HUM-039).
    ///
    /// Seit HUM-142 gehört ein zweiter Fall dazu, und er ist vorübergehend:
    /// Ein Hintergrunddienst, der sich gerade verabschiedet, startet keine Sandbox mehr.
    /// Sie bekäme keinen geordneten Abschied, sondern nur noch das `SIGKILL`
    /// am Ende des Hintergrunddienstes. Das ist kein `CLI_005`, denn es läuft nichts, was
    /// im Weg stünde.
    IPC_006 => "ipc", "Not available in this background service", "#ipc_006",
        "Dieser Hintergrunddienst hat die Fähigkeit nicht, nach der gefragt wurde — keine Sandbox, keine Aufzeichnung, keine Endpunkt-Probe; oder er endet gerade und startet deshalb keine Sandbox mehr.",
        "Kein Fix: Es ist eine Aussage über diesen Hintergrunddienst, nicht über die Anfrage. Endet er gerade, hilft ein neuer Start, sobald er wieder läuft.";

    /// `config.toml` ließ sich nicht lesen.
    CONFIG_001 => "config", "Invalid configuration file", "#config_001",
        "Eine Konfigurations- oder Profildatei ist nicht lesbar oder kein gültiges TOML.",
        "Meist ohne Fix — der Text nennt Datei und Parserfehler; beim Start `ChangeSetting` auf das Vorgabeprofil.";
    /// Ein Schlüssel steht nicht im Schema.
    CONFIG_002 => "config", "Unknown key", "#config_002",
        "Ein Schlüssel, ein Block oder ein Pfad steht in der Datei, den das Schema nicht kennt.",
        "`ChangeSetting` auf den ähnlichsten Schlüssel, wenn es einen gibt und `humanitl config set` den Wert dort nimmt (HUM-507); sonst ohne Fix.";
    /// Ein Wert liegt außerhalb des erlaubten Bereichs.
    CONFIG_003 => "config", "Value out of range", "#config_003",
        "Ein Wert liegt außerhalb seines Bereichs, hat den falschen Typ, ein Profil hat die falsche Form, oder das Profil aus dem Repository setzt einen Schlüssel, der ihm nicht gehört.",
        "`ChangeSetting` auf die Vorgabe, oder `-` für ein Feld ohne Vorgabe, wo es einen Schreibweg gibt und `humanitl config set` den Schlüssel kennt (HUM-507); beim Profil aus dem Repository bewusst keiner, ebenso bei einer Linker-Variablen in `sandbox.env` oder `[env]`: der Text nennt die Variable, die wegmuss.";
    /// `$XDG_RUNTIME_DIR` fehlt; ein Ersatzverzeichnis unter `/run/user` oder `$TMPDIR` wird genutzt (Info).
    CONFIG_004 => "config", "Runtime directory is a fallback", "#config_004",
        "`XDG_RUNTIME_DIR` fehlt, und der Hintergrunddienst weicht auf ein geteiltes Verzeichnis aus.",
        "`SetEnv` für `XDG_RUNTIME_DIR`.";
    /// Ein veralteter Schlüssel ist in Gebrauch: als Alias, dann steht der
    /// kanonische Name im Befund (Info), oder ersatzlos entfallen, dann nennt
    /// der Befund das Issue und der Wert wird übergangen (Warning, HUM-101).
    CONFIG_005 => "config", "Outdated key", "#config_005",
        "Ein Schlüssel steht in der Datei, der veraltet ist: entweder entfallen (`alias::RETIRED`) oder unter seinem alten Namen geschrieben.",
        "Beim alten Namen `ChangeSetting` auf den heutigen; beim entfallenen kein Fix — es gibt keinen Nachfolger, die Zeile wird gelöscht.";
    /// Alter und neuer Schlüssel sind gleichzeitig gesetzt; der kanonische gewinnt (Warning).
    CONFIG_006 => "config", "Old and new key both set", "#config_006",
        "Alter und neuer Name desselben Schlüssels stehen zugleich in der Datei.",
        "Kein Fix: Der Text nennt beide; der neue gilt.";
    /// Das Projekt-Profil liegt in einer Datei, die einem anderen Konto gehört (Warning, HUM-066).
    CONFIG_007 => "config", "Profile from the repository belongs to another account", "#config_007",
        "Das Profil aus dem Repository gehört einem anderen Konto als dem, das den Hintergrunddienst fährt.",
        "Kein Fix: Es gilt weiter nur, was ein Projekt setzen darf.";
    /// Ein eigenes Profil verdeckt ein mitgeliefertes mit demselben Namen; die Datei gewinnt (Info, HUM-066).
    CONFIG_008 => "config", "Your profile hides a bundled one", "#config_008",
        "Ein eigenes Profil verdeckt ein mitgeliefertes gleichen Namens und weicht davon ab.",
        "`CopyCommand`, um beide zu vergleichen.";
    /// Das Projekt-Profil nennt ein Profil, das nicht gilt: ein Projekt darf nur ein
    /// mitgeliefertes wählen, und die Kommandozeile geht vor (Warning, HUM-066).
    CONFIG_009 => "config", "The project's profile choice does not apply", "#config_009",
        "Das Projekt wünscht ein Profil, das es nicht wählen darf; ein anderes gilt.",
        "`CopyCommand`, das den Wunsch des Projekts als Kommandozeilen-Schalter setzt — die Entscheidung bleibt beim Menschen.";
    /// `resolver.test_ca` zeigt auf eine Datei, aus der sich kein Zertifikat lesen
    /// lässt: sie fehlt, ist unlesbar oder enthält keinen PEM-Block. Mit
    /// `--allow-test-ca` startet der Hintergrunddienst dann nicht, statt still nichts zu
    /// vertrauen (Error, HUM-087).
    CONFIG_010 => "config", "Test root not usable", "#config_010",
        "`resolver.test_ca` zeigt auf etwas, das keine brauchbare Wurzel ist.",
        "`CopyCommand` zum Prüfen der Datei.";
    /// Flag und Schlüssel passen nicht zusammen: `resolver.test_ca` ist gesetzt,
    /// aber der Hintergrunddienst läuft ohne `--allow-test-ca` (die Wurzel gilt nicht), oder
    /// das Flag steht ohne den Schlüssel (es bewirkt nichts). Beide Hälften
    /// gehören zusammen (Warning, HUM-087).
    CONFIG_011 => "config", "Test root and its flag do not match", "#config_011",
        "Test-Wurzel ohne Flag oder Flag ohne Test-Wurzel: die beiden gehören zusammen.",
        "Fehlt das Flag, `CopyCommand` mit dem Start samt `--allow-test-ca`; fehlt der Schlüssel, kein Fix, der Text nennt ihn mit einem Beispiel für den Pfad (HUM-507).";
    /// `resolver.test_ca` trägt keinen absoluten Pfad. Ein relativer würde gegen
    /// das Arbeitsverzeichnis des Starts aufgelöst; damit entschiede das
    /// Verzeichnis mit, welcher Wurzel der Hintergrunddienst vertraut. Abgelehnt wird vor
    /// dem Lesen (Error, HUM-087), seit HUM-562 schon beim Laden der
    /// Konfiguration, mit und ohne `--allow-test-ca`, und damit auch von
    /// `humanitl config set`.
    CONFIG_012 => "config", "Test root without an absolute path", "#config_012",
        "`resolver.test_ca` ist kein absoluter Pfad und hinge damit am Startverzeichnis des Hintergrunddienstes; schon das Laden der Konfiguration und `humanitl config set` lehnen ihn ab.",
        "Kein Fix: Der Text verlangt einen absoluten Pfad und nennt ein Beispiel; den Pfad kennt nur der Mensch (HUM-507).";
    /// Es wurde kein Projektordner gewählt. Der Agent arbeitet in genau einem
    /// Ordner, und solange keiner benannt ist, gibt es nichts zu starten — kein
    /// Fehler des Nutzers, sondern ein offener Schritt der Einrichtung. Der
    /// Befund trägt deshalb keinen `fix`: Die Zeile im Setup-Bildschirm öffnet
    /// den Ordner-Knopf, und ein zweiter Knopf daneben führte nur woanders hin
    /// (HUM-044).
    ///
    /// **Kein Weg im Hintergrunddienst erhebt diesen Code, und das ist Absicht.** Er wird
    /// von der Anwendung gebaut (`ClientDiagnostics.noProjectFolder`), wie
    /// `DAEMON_001`: `Sandbox(Status)` antwortet mit leerem `work_dir_host` und
    /// meldet dazu nichts, weil ein offener Schritt der Einrichtung kein Fehler
    /// des Hintergrunddienstes ist. Er steht trotzdem hier, damit Anwendung und
    /// `docs/DIAGNOSTICS.md` denselben Titel und denselben Anker nennen — wer
    /// den erhebenden Pfad im Hintergrunddienst sucht, sucht vergeblich.
    CONFIG_013 => "config", "No project folder chosen", "#config_013",
        "Niemand hat einen Projektordner gewählt; der Client meldet es, nicht der Hintergrunddienst.",
        "Kein Fix-Knopf: Der Ordner wird im Setup gewählt.";

    /// `bwrap` ist nicht installiert oder liegt nicht im Pfad.
    SANDBOX_001 => "sandbox", "Sandbox tool not found", "#sandbox_001",
        "`bwrap` liegt nicht im `PATH` des Hintergrunddienstes.",
        "`CopyCommand` mit dem Installationsbefehl.";
    /// Die gefundene `bwrap`-Version kann nicht alles, was das Profil verlangt.
    SANDBOX_002 => "sandbox", "Sandbox tool too old", "#sandbox_002",
        "Das gefundene `bwrap` ist älter als die Mindestversion des Starters.",
        "`CopyCommand` mit dem Installationsbefehl.";
    /// Der Kernel erlaubt keine unprivilegierten User-Namespaces.
    SANDBOX_003 => "sandbox", "User namespaces not allowed", "#sandbox_003",
        "Unprivilegierte User-Namespaces sind auf diesem Kernel abgeschaltet.",
        "`CopyCommand` mit dem `sysctl`-Aufruf.";
    /// Eine der drei Garantien ließ sich in der laufenden Sandbox nicht zeigen.
    SANDBOX_004 => "sandbox", "Isolation check failed", "#sandbox_004",
        "Der Isolations-Check ist fehlgeschlagen; welche der drei Garantien, sagt sein eigener Code.",
        "Kein Fix: Der Start wird abgebrochen.";
    /// Der Projektordner ist nicht beschreibbar, obwohl `work_mode = "rw"` gilt.
    SANDBOX_005 => "sandbox", "Project folder not writable", "#sandbox_005",
        "Der Projektordner fehlt, ist kein Verzeichnis, ist kein absoluter Pfad, oder er ist bei `rw` nicht beschreibbar.",
        "Beim nicht beschreibbaren Ordner `RemountReadOnly`; sonst kein Fix.";
    /// Ein Mount im Profil zeigt auf eine Host-Quelle, die nie in die Sandbox darf.
    SANDBOX_006 => "sandbox", "Mount not allowed", "#sandbox_006",
        "Ein Profil, der Proxy-Socket oder ein Agent-Adapter will einen Pfad einhängen, den die Mount-Regeln verbieten.",
        "Beim Projektordner `EditSetting` auf `sandbox.work_dir` (bis HUM-507 ein `ChangeSetting` mit leerem Wert), die Oberfläche bietet die Ordnerauswahl an; sonst kein Fix, der Text nennt Pfad und Regel.";
    /// Eine Bridge im Profil hat eine Richtung, die es nicht gibt.
    SANDBOX_007 => "sandbox", "Unknown bridge direction", "#sandbox_007",
        "Ein Profil nennt eine Brücken-Richtung, die es nicht gibt.",
        "Kein Fix: Erlaubt ist heute nur `in`.";
    /// Die Argumentliste des Starters hat nicht die von HUM-010 erzeugte Form.
    SANDBOX_010 => "sandbox", "Unexpected launcher arguments", "#sandbox_010",
        "Die Argumentliste des Starters passt nicht zu dem, was der Launcher erwartet.",
        "`ChangeSetting` auf ein Profil, dessen Argumentliste passt; im Escape-Starter ohne Fix.";
    /// Platzhalter für Socket, CA oder Shim konnten nicht angelegt werden.
    SANDBOX_011 => "sandbox", "Placeholder cannot be created", "#sandbox_011",
        "Ein Platzhalter oder Verzeichnis für die Session lässt sich nicht anlegen, oder der Schnappschuss des Projekts kann nicht gelesen werden.",
        "Meist ohne Fix — der Text nennt Pfad und Fehler; fehlt der Shim, `CopyCommand` zum Bauen.";
    /// Die Kommandozeile des Starters ist ungültig.
    SANDBOX_012 => "sandbox", "Invalid launcher command line", "#sandbox_012",
        "Die Kommandozeile des Starters ist ungültig, ein Plan wurde zweimal gestartet, oder der wartende Thread ist gescheitert.",
        "Kein Fix: Der Fehler liegt im Starter oder im Plan, nicht in einer Einstellung.";
    /// Isolation-Check: der Shim hat keinen Prüfbericht geliefert.
    SANDBOX_013 => "sandbox", "Isolation check without a report", "#sandbox_013",
        "Der Shim hat keinen vollständigen Bericht geliefert; die drei Garantien sind damit unbelegt.",
        "Kein Fix: Der Start wird abgebrochen.";
    /// Isolation-Check 1 fehlgeschlagen: ein Netzwerk-Interface außer `lo` existiert.
    SANDBOX_014 => "sandbox", "Isolation check 1: a network interface exists", "#sandbox_014",
        "Check 1: In der Sandbox steht mehr als `lo` als Netzwerkschnittstelle.",
        "Kein Fix: Der Hintergrunddienst beendet die Sandbox.";
    /// Isolation-Check 2 fehlgeschlagen: mehr als ein Socket erreichbar.
    SANDBOX_015 => "sandbox", "Isolation check 2: more than one socket", "#sandbox_015",
        "Check 2: In der Sandbox steht mehr als der eine erlaubte Unix-Socket.",
        "Kein Fix: Der Hintergrunddienst beendet die Sandbox.";
    /// Isolation-Check 3 fehlgeschlagen: seccomp nicht aktiv oder Familien nicht gesperrt.
    SANDBOX_016 => "sandbox", "Isolation check 3: seccomp not in effect", "#sandbox_016",
        "Check 3: Der seccomp-Filter ist nicht aktiv oder lässt zu viel durch.",
        "Kein Fix: Der Hintergrunddienst beendet die Sandbox.";
    /// Eine Pflicht-Maske oder eine andere Maske unter `/work` wurde per
    /// `mounts.unmask` freigegeben; der Agent kann die Datei lesen und
    /// beschreiben (Warning, HUM-043).
    SANDBOX_020 => "sandbox", "Masked path released", "#sandbox_020",
        "Ein Profil hebt eine Maske auf; der Agent darf den Pfad lesen und schreiben.",
        "Kein Fix: Es ist eine Aussage über das gewählte Profil.";
    /// Der Kernel kennt `openat2` nicht; der Lauf über das Projektverzeichnis
    /// nimmt den Weg über `openat` je Bestandteil (Info, HUM-043).
    SANDBOX_021 => "sandbox", "Kernel without openat2", "#sandbox_021",
        "Der Kernel kennt `openat2` nicht; der Projektordner wird mit `openat` und `O_NOFOLLOW` gelesen.",
        "Kein Fix: Die Prüfung läuft, nur langsamer und mit weniger Garantie.";
    /// Der Agent hat einen Symlink angelegt, dessen Ziel außerhalb von `/work`
    /// liegt (Warning, HUM-043).
    SANDBOX_022 => "sandbox", "Symlink points out of the project", "#sandbox_022",
        "Der Agent hat einen Symlink angelegt, der aus dem Projekt hinauszeigt.",
        "Kein Fix: Der Bericht nennt Ziel und Quelle.";
    /// Im Diff des Sandbox-Laufs stecken mögliche Geheimnisse (Warning,
    /// HUM-043).
    SANDBOX_023 => "sandbox", "Possible secrets in the project", "#sandbox_023",
        "Im Projekt stehen nach der Session Zeichenketten, die wie Geheimnisse aussehen.",
        "Kein Fix: Der Bericht nennt Datei und Fundzahl.";
    /// Ein Budget hat gegriffen: Der Schnappschuss des Projektverzeichnisses
    /// ist unvollständig (Info, HUM-043).
    SANDBOX_024 => "sandbox", "Snapshot cut short", "#sandbox_024",
        "Ein Budget hat den Schnappschuss des Projekts vorzeitig beendet.",
        "Kein Fix: Der Bericht sagt, welcher Teil gekürzt ist.";
    /// Der Agent hat unter einem Pfad geschrieben, den das Profil überdeckt,
    /// den es aber im Projekt nicht gab: Ohne vorhandenen Mountpoint hängt
    /// `bwrap` kein `tmpfs` und keine Maske darüber (Warning, HUM-043).
    SANDBOX_025 => "sandbox", "Written into the project without a mask", "#sandbox_025",
        "Der Agent hat unter einen maskierten Pfad geschrieben, der im Projekt nicht existierte.",
        "Kein Fix: Der Bericht nennt die Dateien.";
    /// Der Lauf hat eine Datei hinterlassen, die dieser Rechner von selbst
    /// ausführt: ein Git-Hook, ein `Makefile`, ein `package.json` mit
    /// `postinstall`, eine Workflow-Datei. Nicht geblockt, sondern gelistet
    /// (Warning, HUM-043).
    SANDBOX_026 => "sandbox", "A file in the project that this computer runs", "#sandbox_026",
        "Der Agent hat Dateien geschrieben, die dieser Rechner von sich aus ausführt (Hooks, Build-Dateien).",
        "Kein Fix: Der Bericht nennt die erste davon.";
    /// Zu dieser Sandbox-Kennung liegt keine Zusammenfassung vor: Der Lauf ist
    /// älter als die Aufzeichnung, endete ohne Zusammenfassung, oder die
    /// Kennung gehört zu keinem Lauf dieses Rechners (Error, HUM-043).
    SANDBOX_027 => "sandbox", "No summary for this session", "#sandbox_027",
        "Zu dieser Sandbox ist keine Zusammenfassung aufgezeichnet.",
        "Kein Fix: Entweder lief sie hier nie, oder die Session hat keine hinterlassen.";
    /// Der Lauf hat Dateien geändert, in die der Fundscan nicht gesehen hat:
    /// zu groß, nicht lesbar, oder das Byte-Budget war aufgebraucht. In ihnen
    /// wurde nichts gefunden, weil in ihnen nichts gesucht wurde — wie groß
    /// eine Datei ist und welche Rechte sie trägt, bestimmt der Agent
    /// (Warning, HUM-043).
    SANDBOX_028 => "sandbox", "Changed file not scanned", "#sandbox_028",
        "Geänderte Dateien wurden nicht nach Geheimnissen durchsucht, weil ein Budget zuschlug.",
        "Kein Fix: Der Bericht nennt Zahl und erste Datei.";

    /// Der Body ist größer als `limits.hold_body_cap_bytes`.
    PROXY_001 => "proxy", "Body over the limit", "#proxy_001",
        "Reserviert für einen Rumpf über der Grenze, bis zu der Humanitl ihn hält oder aufzeichnet. Heute baut diesen Befund niemand: Die Grenzen aus `limits.*` greifen ohne eigene Meldung, gekürzt wird mit Vermerk am Fluss.",
        "Kein Fix: Solange nichts den Code baut, erscheint er nirgends.";
    /// Der `Host`-Header widerspricht dem Ziel des TLS-Handschlags.
    PROXY_002 => "proxy", "Target mismatch", "#proxy_002",
        "Ziel des `CONNECT`, SNI und `Host` beziehungsweise `:authority` passen nicht zusammen (Domain Fronting).",
        "Kein Fix: Die Anfrage wird blockiert.";
    /// Die Verbindung zum Ziel scheiterte (Auflösung, TCP, TLS, private Adresse
    /// oder Zeitüberschreitung); der Proxy antwortet dem Client mit `502` und
    /// verbucht den Flow als `Failed` (HUM-015, HUM-024).
    ///
    /// Scheitert der TLS-Handschlag daran, dass das Zertifikat des Ziels von
    /// einer Stelle stammt, der dieser Rechner nicht vertraut, steht der Befund
    /// am Fluss, mit dieser Ursache im `why` und dem nächsten Schritt (HUM-257).
    PROXY_003 => "proxy", "Upstream connection failed", "#proxy_003",
        "Die Verbindung zum Ziel kommt nicht zustande, oder es ist keine Adresse angeheftet. Am Fluss: das Zertifikat des Ziels stammt von einer Stelle, der dieser Rechner nicht vertraut.",
        "Bei unbekannter Stelle `CopyCommand` mit `sudo update-ca-certificates` (die CA vorher als `.crt` nach `/usr/local/share/ca-certificates/`), bei `tls.trust_system_store = false` `ChangeSetting` auf `true`; sonst kein Fix, der Text nennt Ziel und Ursache.";
    /// Der Zustandsautomat hat einen Übergang abgelehnt, den der Proxy versucht
    /// hat: ein Fehler im Hintergrunddienst, kein Zustand des Clients. Der Flow wird
    /// fail-closed mit `Block` beendet und der Befund geht in den Ereignisstrom
    /// (HUM-016).
    PROXY_005 => "proxy", "Invalid state change of a request", "#proxy_005",
        "Ein Fluss soll einen Übergang nehmen, den sein Zustand nicht erlaubt.",
        "Kein Fix: Die Anfrage wird blockiert statt in einem unklaren Zustand fortgesetzt.";
    /// Der Client verlangt HTTP/2; in M1 bietet der Proxy nur `http/1.1` an.
    PROXY_007 => "proxy", "HTTP/2 not available", "#proxy_007",
        "Reserviert für den Fall, dass HTTP/2 nach oben verlangt, aber nicht verfügbar ist. Heute baut ihn niemand — der Proxy spricht nach oben HTTP/1.1, und `experimental.h2_upstream` hat keinen Leser im Weg dorthin (HUM-108).",
        "Kein Fix: Der Code wartet auf den Weg, den er beschreiben soll.";
    /// Die aufgelöste Zieladresse liegt in einem privaten Netz (RFC 1918,
    /// Loopback, Link-Local, CGNAT oder `fc00::/7`), und keine Regel hat dieses
    /// Ziel geöffnet. Die Verbindung kommt auch dann nicht zustande, wenn ein
    /// Mensch die Anfrage gerade freigegeben hat: `allow_private` hängt an einer
    /// Regel, nicht an einer Entscheidung (ADR-006).
    ///
    /// Der Befund nennt die Adresse und schlägt eine Regel mit `action: ask` und
    /// `allow_private: true` vor. Damit wird genau dieses Ziel geöffnet, und die
    /// Anfrage wird trotzdem jedes Mal einem Menschen gezeigt; ein `allow` wäre
    /// mehr Öffnung als die Freigabe, die gerade gescheitert ist (HUM-102).
    ///
    /// Der Vorschlag fehlt, wo sich keine Regel bauen ließe, die wirkt: bei Port
    /// `0`, den `parse_rules` ablehnt, und bei einer Methode, gegen die
    /// überhaupt keine Regel matcht. Dann steht der Grund im `why` statt eines
    /// Knopfes. Ebenso sagt das `why`, wie weit die Regel reicht, wenn der Pfad
    /// kein Präfix hergibt, und dass sie vor die Regel gehört, die gerade
    /// entschieden hat.
    ///
    /// Die Adresse steht im Befund und in `resolved_ip`, nie im Rumpf der
    /// Antwort an den Client und nie in einer Kopfzeile: Die Sandbox hat keinen
    /// Resolver, und die Zuordnung von Name zu privater Adresse wäre für den
    /// Agenten neue Information über das lokale Netz.
    PROXY_008 => "proxy", "Private target address refused", "#proxy_008",
        "Das Ziel löst auf eine private Adresse auf, und keine Regel erlaubt das.",
        "`AddRule` mit `allow_private` für genau diesen Host.";

    /// Der Client vertraut der mitgelieferten CA nicht.
    TLS_001 => "tls", "Client refused the Humanitl CA", "#tls_001",
        "Ein Client in der Sandbox hat die Humanitl-CA abgelehnt (`unknown_ca` oder `bad_certificate`).",
        "`SetEnv` mit der CA-Variablen, die dieses Werkzeug liest.";
    /// Ein Client in der Sandbox bricht den TLS-Handschlag zu demselben Host
    /// wiederholt ab (dreimal in zehn Sekunden), ohne einen Alert zu schicken,
    /// der die CA nennt. Das deutet auf Certificate Pinning oder auf ein
    /// Werkzeug, das die CA-Umgebungsvariablen nicht liest (HUM-045).
    TLS_002 => "tls", "Client keeps aborting the handshake", "#tls_002",
        "Ein Client bricht den Handschlag zu demselben Host wiederholt ab.",
        "`AddRule`: den Host blocken, damit der Agent schnell scheitert statt zu hängen.";
    /// Der Client hat im `ClientHello` keinen Namen genannt (keine SNI),
    /// obwohl der Tunnel zu einem DNS-Namen führt. Der Handschlag kommt
    /// zustande, aber keine Anfrage darin lässt sich dem Tunnelziel zuordnen;
    /// alle werden abgelehnt (HUM-045, HUM-023).
    ///
    /// **Bereich `Session`, nicht `Flow`.** Der Katalog in `backlog/sprint-3.md`
    /// HUM-068 führt `TLS_001..003` gemeinsam unter `Flow`. Für `TLS_001` und
    /// `TLS_002` stimmt das: Sie hängen am Flow des gescheiterten `CONNECT`.
    /// `TLS_003` entsteht dagegen, wenn der Handschlag gerade *gelungen* ist
    /// und noch keine Anfrage darin steht; welcher Flow daraus wird, ist offen,
    /// und es werden meist mehrere. Der Proxy schickt ihn deshalb mit
    /// `flow_id = None` in den Ereignisstrom. Wer `DiagnosticScope` baut
    /// (HUM-068), trägt hier `Session` ein und nicht `Flow`.
    TLS_003 => "tls", "Client without SNI", "#tls_003",
        "Ein Client hat ohne SNI verbunden; nichts bindet den Handschlag dann an den Host des Tunnels.",
        "Kein Fix: Die Verbindung wird abgewiesen, weil ihre Anfragen keinem Ziel zuzuordnen wären.";
    /// Das CA-Verzeichnis oder eine Datei darin ließ sich nicht anlegen, schreiben oder umbenennen (HUM-014).
    TLS_004 => "tls", "CA directory not writable", "#tls_004",
        "Das CA-Verzeichnis ist nicht beschreibbar.",
        "`CopyCommand` mit dem Pfad.";
    /// `ca.key` oder `ca.crt` fehlt, ist unlesbar, passt nicht zusammen oder hat unsichere Rechte (HUM-014).
    TLS_005 => "tls", "CA files unusable", "#tls_005",
        "Die CA-Dateien sind unbrauchbar: Zertifikat oder Schlüssel lassen sich nicht lesen.",
        "Bei verdorbenem Material `CopyCommand`, das das CA-Verzeichnis löscht, damit es neu entsteht; sonst kein Fix.";

    /// Der LLM-Endpunkt aus `llm.endpoint` antwortet nicht: die TCP-Verbindung
    /// kam nicht zustande, der Name löste nicht auf, oder die Frist der Probe
    /// lief ab. Blockierend, weil der Agent ohne Modell nichts tun kann
    /// (HUM-039). Derselbe Code, wenn das Zertifikat des Endpunkts von einer
    /// Stelle stammt, der dieser Rechner nicht vertraut; das `why` sagt das
    /// (HUM-257). Derselbe Code im Lauf, wenn eine Anfrage, die die
    /// Durchreiche freigab, an Name, Verbindung, TLS oder Frist scheitert: Er
    /// steht dann als Fehler in `SandboxEvent.Status.llm`, bis wieder eine
    /// Durchreiche eine Antwort bekommt (HUM-251).
    LLM_001 => "llm", "LLM endpoint not reachable", "#llm_001",
        "Der Endpunkt antwortet nicht, löst nicht auf, die Frist läuft ab, oder sein Zertifikat stammt von einer Stelle, der dieser Rechner nicht vertraut.",
        "Bei der Probe `CopyCommand` mit einem `curl`, das dasselbe versucht; bei unbekannter Stelle wie `PROXY_003`. In der Session `ChangeSetting` auf `llm.endpoint` mit der geltenden Adresse, ohne sie `EditSetting` auf das Feld (HUM-507).";
    /// Der LLM-Endpunkt antwortet, verlangt aber eine Anmeldung (`401` oder
    /// `403`). Ohne hinterlegten Zugangsschlüssel schickt Humanitl keine
    /// Zugangsdaten (HUM-039); mit einem hat der Endpunkt ihn abgelehnt
    /// (HUM-140).
    ///
    /// **Der Titel hat sich mit HUM-039 geschärft.** Er lautete
    /// „LLM-Endpoint antwortet nicht als OpenAI-kompatible API"; diese
    /// Bedeutung trägt jetzt `LLM_003`, und die Aufteilung folgt der Tabelle in
    /// `backlog/sprint-3.md` unter HUM-039. Die Nummer wird damit nicht
    /// wiederverwendet: bis HUM-039 hat sie kein Codepfad je ausgegeben, es
    /// gibt also keine ältere Meldung, keinen Screenshot und keine Zeile in
    /// `audit.jsonl`, die etwas anderes bedeuten könnte.
    LLM_002 => "llm", "LLM endpoint asks for a login", "#llm_002",
        "Der Endpunkt verlangt eine Anmeldung (`401` oder `403`), ohne Schlüssel oder mit einem, den er ablehnt.",
        "`EditSetting` auf `llm.api_key_ref` (bis HUM-507 ein `ChangeSetting` mit leerem Wert): in der Oberfläche ein Knopf, der die Einstellungen am Feld „Zugangsschlüssel“ öffnet; auf der Kommandozeile `humanitl llm key set`.";
    /// Die Verbindung steht, aber die Modellliste des Endpunkts antwortet
    /// nicht als bekannte API (an der Wurzel eines Servers zuvor auch
    /// `/api/tags` nicht). Meist zeigt die Adresse auf eine Oberfläche statt
    /// auf die Basis der API (HUM-039, HUM-261).
    LLM_003 => "llm", "LLM endpoint is not a known API", "#llm_003",
        "Die Verbindung steht, aber die Modellliste des Endpunkts antwortet nicht als bekannte API.",
        "`ChangeSetting` auf die Basis-Adresse der OpenAI-kompatiblen API.";

    /// `rules.yaml` ließ sich nicht lesen: die Datei fehlt, ist nicht lesbar,
    /// ist kein gültiges YAML oder passt nicht zum Schema. Der Befund nennt
    /// `Zeile:Spalte` und den Feldpfad.
    RULES_001 => "rules", "Invalid rules file", "#rules_001",
        "Die Regeldatei ist unlesbar, kein gültiges YAML, oder eine Regel überlebt den Umlauf nicht.",
        "Kein Fix: Der Text nennt die Stelle.";
    /// Ein Host-Muster sieht nach einem Fehler oder nach Täuschung aus: ein
    /// Punycode-Literal (`xn--`), das ein anderer Name sein könnte als der
    /// gemeinte, oder eine IP-Adresse an der Stelle eines Host-Globs. Das ist
    /// eine Warnung; die Regel bleibt gültig (HUM-022).
    RULES_002 => "rules", "Suspicious host pattern", "#rules_002",
        "Ein Host-Muster sieht verdächtig aus: eine IP im Glob oder ein `xn--`-Label.",
        "Kein Fix: Der Text nennt die Schreibweise, die wirklich passt.";
    // RULES_004 bleibt frei: `backlog/sprint-2.md` führt darunter die Warnung
    // vor einem Punycode-Literal, die dieses Register seit HUM-063 unter
    // RULES_002 kennt. Eine Nummer zweimal zu vergeben wäre schlimmer als eine
    // Lücke, und eine Nummer wird nie wiederverwendet.
    /// Ein Host-Muster ließ sich nicht lesen: ein Stern steht nicht als ganzes
    /// Label (`*foo.com`), ein Label ist leer (`foo..com`) oder das Muster ist
    /// kein Host, kein Glob und keine Adresse (HUM-022).
    RULES_003 => "rules", "Invalid host pattern", "#rules_003",
        "Ein Host-Muster ist ungültig und passt auf nichts.",
        "Kein Fix: Der Text nennt den Fehler im Muster.";
    /// Ein Pfadmuster ließ sich nicht übersetzen: der reguläre Ausdruck hinter
    /// `~` ist ungültig oder überschreitet die Größengrenze, oder der Glob ist
    /// kein gültiges Muster (HUM-022).
    RULES_005 => "rules", "Invalid path pattern", "#rules_005",
        "Ein Pfadmuster ist ungültig, etwa ohne führenden Schrägstrich.",
        "Kein Fix: Der Text nennt die Form, die gilt.";
    /// `version` fehlt in `rules.yaml` oder ist nicht `1`.
    RULES_006 => "rules", "Unknown rules file version", "#rules_006",
        "Die Regeldatei nennt eine Version, die es nicht gibt.",
        "Kein Fix: Es gibt genau eine Version.";
    /// Zwei Regeln tragen dieselbe `id`.
    RULES_007 => "rules", "Duplicate rule id", "#rules_007",
        "Zwei Regeln tragen dieselbe Id.",
        "Kein Fix: Jede Regel braucht ihre eigene.";
    /// Eine Regel erlaubt mehr, als sie vermutlich soll: `host: "**"` ohne
    /// weitere Einschränkung zusammen mit `action: allow` hebt die Moderation
    /// für jeden DNS-Host auf. Das ist eine Warnung, keine Ablehnung.
    RULES_008 => "rules", "Rule is too broad", "#rules_008",
        "Eine Regel wirkt so breit, dass sie mehr erlaubt, als der Mensch vermutlich meint.",
        "Kein Fix: Der Text nennt, worauf sie zusätzlich passt.";
    /// `rules.yaml` ließ sich nicht schreiben: das Verzeichnis fehlt, die
    /// Rechte reichen nicht, die Platte ist voll. Die Datei bleibt dabei
    /// unangetastet, weil der Regelsatz erst in eine Nebendatei geht und dann
    /// umbenannt wird; die Änderung gilt deshalb auch im Speicher nicht
    /// (HUM-027).
    RULES_009 => "rules", "Rules file not writable", "#rules_009",
        "Die Regeldatei lässt sich nicht schreiben; der Satz auf der Platte bleibt unverändert.",
        "Kein Fix: Der Text nennt Pfad und Grund.";
    /// Eine mitgelieferte Regel (`bundled: true`) soll gelöscht oder geändert
    /// werden. Mitgelieferte Regeln gehören nicht dem Nutzer; wer sie
    /// aufheben will, legt davor eine eigene Regel mit demselben Muster an
    /// (HUM-027).
    RULES_010 => "rules", "Bundled rule cannot be changed", "#rules_010",
        "Eine mitgelieferte Regel soll geändert oder gelöscht werden.",
        "Kein Fix: Mitgelieferte Regeln werden deaktiviert, nicht entfernt.";
    /// Der Regelsatz wurde aus `rules.yaml` neu geladen. Der Befund nennt,
    /// was sich dabei geändert hat; er ist eine Information, kein Fehler
    /// (HUM-027).
    RULES_011 => "rules", "Rules reloaded", "#rules_011",
        "Der Regelsatz wurde neu geladen; die Zahl der Regeln steht im Text.",
        "Kein Fix: Es ist eine Meldung, kein Fehler.";
    /// Der Probelauf konnte die aufgezeichneten Flows nicht lesen. Die
    /// Antwort trägt dann keine Treffer und keine geprüfte Zeile; ohne diesen
    /// Befund läse der Regel-Bildschirm eine gezählte Null, hinter der man
    /// Grün vermuten könnte (`backlog/CONVENTIONS.md` 4.13, HUM-033).
    RULES_012 => "rules", "Dry run could not read the recording", "#rules_012",
        "Der Probelauf fand keine Aufzeichnung, gegen die er die Regel prüfen könnte.",
        "Kein Fix: Ohne Verkehr gibt es nichts zu prüfen.";

    /// Das eingebaute Regel-Set der Secret-Detektoren ließ sich nicht lesen
    /// oder eines seiner Muster nicht übersetzen. Das ist ein Fehler im
    /// Hintergrunddienst, kein Zustand der Anfrage: ohne Regel-Set gibt es keine Suche
    /// nach Secrets, und die Suche wird nicht stillschweigend übersprungen.
    FINDINGS_001 => "findings", "Detector rules unusable", "#findings_001",
        "Das eingebaute Regelwerk der Detektoren ist unbrauchbar; das ist ein Fehler im Bau.",
        "Kein Fix: Der Text nennt die Datei und den Parserfehler.";
    /// Die Anfrage wurde nur teilweise durchsucht: der Body liegt über
    /// `limits.preview_cap_bytes`, das Entpacken lief über
    /// `limits.max_decompress_ratio`, oder der Body trägt eine Kodierung, für
    /// die es keinen Entpacker gibt, beziehungsweise einen beschädigten Strom.
    /// Angezeigte Funde sind dann unvollständig.
    FINDINGS_002 => "findings", "Scan incomplete", "#findings_002",
        "Der Scan war unvollständig: Der Rumpf war größer als die Vorschau-Grenze oder das Entpacken lief gegen die Verhältnis-Grenze.",
        "`ChangeSetting` auf `limits.preview_cap_bytes` beziehungsweise `limits.max_decompress_ratio`.";
    /// In der Notiz, die ein Mensch beim Blocken an den Agenten gerichtet hat,
    /// steckt ein Fund der Detektoren: ein Schlüssel, ein Token, ein Begriff
    /// aus `findings.user_terms`. Die Notiz geht im Klartext in die
    /// 403-Antwort, der Agent liest sie also; der Befund sagt, dass sie
    /// mitgeht, und nennt Art und Anfang des Funds, nie seinen Wert
    /// (HUM-025-Regel für Funde, HUM-117).
    ///
    /// Eine Warnung, keine Sperre: Die Notiz ist der Wille des Menschen, und
    /// wer ein Geheimnis darin abschicken will, darf das. Die Entscheidung
    /// fällt unverändert.
    FINDINGS_003 => "findings", "Finding in a note", "#findings_003",
        "In der Notiz an den Agenten steckt ein möglicher Geheimniswert; sie geht trotzdem hinaus.",
        "Kein Fix: Die Entscheidung steht. Wer den Wert nicht senden will, blockt erneut mit einer anderen Notiz.";

    /// `catalog/domains.yaml` fehlt oder lässt sich nicht als Katalog lesen:
    /// unbekannte `version`, ungültiges YAML, doppelte `id`, ein Host-Muster,
    /// das kein Name und kein Label-Glob ist. Der Hintergrunddienst läuft dann mit einem
    /// leeren Katalog weiter; jede Domain steht als unbekannt da, und keine
    /// wird als bekannt ausgegeben (HUM-031).
    CATALOG_001 => "catalog", "Domain catalogue unreadable", "#catalog_001",
        "Der mitgelieferte Domain-Katalog ist nicht lesbar.",
        "Kein Fix: Ohne Katalog fehlen nur die Namen, nicht die Entscheidung.";
    /// `catalog/tranco-top100k.csv.gz` fehlt oder lässt sich nicht lesen:
    /// beschädigter Gzip-Strom, eine Zeile ohne `rang,domain`, oder die Datei
    /// überschreitet die Grenzen für entpackte Größe und Zeilenzahl. Der
    /// Hintergrunddienst läuft dann ohne Ränge weiter; das Panel zeigt „unranked" statt
    /// einer geratenen Zahl (HUM-031).
    CATALOG_002 => "catalog", "Ranking unreadable", "#catalog_002",
        "Die Rangliste der Domains ist nicht lesbar.",
        "Kein Fix: Die Sortierung fällt auf die Reihenfolge der Funde zurück.";

    /// Es gibt bereits einen schreibenden Terminal-Client.
    TERM_001 => "terminal", "A second writing terminal client was refused", "#term_001",
        "Ein zweiter schreibender Terminal-Client meldet sich an derselben Session an.",
        "`CopyCommand` mit `humanitl sandbox attach --read-only`: zusehen geht, schreiben nicht.";
    /// Das Terminal der Sandbox nimmt weder Eingabe noch Geometrie an: Die
    /// Sitzung läuft ohne Pseudoterminal, oder der Agent hat sich beendet und
    /// der Kernel meldet `EIO`. Wer zusieht, verliert dabei nichts; wer
    /// schreibt, erfährt, dass es niemanden mehr gibt, der liest (HUM-042).
    TERM_002 => "terminal", "Sandbox terminal not reachable", "#term_002",
        "Das Terminal der Sandbox ist nicht erreichbar; die Session hat keines oder es ist schon zu.",
        "Kein Fix: Der Text nennt die Session.";

    /// Die Aufzeichnung ließ sich nicht öffnen: das Datenverzeichnis oder der
    /// Blob-Speicher ist nicht anlegbar, die Datenbankdatei nicht lesbar oder
    /// beschreibbar, oder eine Migration schlug fehl. Ohne Aufzeichnung gilt
    /// die Zusage „alles wird aufgezeichnet" nicht mehr (HUM-026).
    RECORDER_001 => "recorder", "Recording not available", "#recorder_001",
        "Die Aufzeichnung ist nicht verfügbar: Datenbank fehlt, ist gesperrt oder unlesbar — oder dieser Hintergrunddienst läuft ohne Aufzeichnung.",
        "Wo es einen gibt, nennt der Fix den Pfad der Datenbank.";
    /// Ein Filterausdruck für `ListFlows` ließ sich nicht lesen: unbekannter
    /// Schlüssel, fehlender Wert, unbrauchbare Zahl oder Zeitangabe. Der Befund
    /// nennt den beanstandeten Term und die gültigen Schlüssel (HUM-026).
    RECORDER_002 => "recorder", "Invalid filter", "#recorder_002",
        "Ein Filter der Historie ist ungültig.",
        "Kein Fix: Der Text nennt das Feld.";
    /// Ein Schreibvorgang der Aufzeichnung schlug fehl. Der Schreib-Thread
    /// lebt weiter, der betroffene Datensatz fehlt aber; der Befund geht in
    /// den Ereignisstrom, damit die Lücke sichtbar ist (HUM-026).
    RECORDER_003 => "recorder", "Recording could not write", "#recorder_003",
        "Die Aufzeichnung konnte nicht schreiben; der Fluss bleibt unvollständig.",
        "Wo der Schreiber steht, `CopyCommand` zum Neustart des Hintergrunddienstes; sonst nennt der Text nur den Fehler.";
    /// Ein Body ließ sich nicht in den Blob-Speicher schreiben oder von dort
    /// lesen: fehlende Datei, falsche Rechte, volle Platte (HUM-026).
    RECORDER_004 => "recorder", "Blob store not usable", "#recorder_004",
        "Der Blob-Speicher ist nicht benutzbar; große Rümpfe können nicht abgelegt werden.",
        "`CopyCommand` mit `ls -ld` und `df -h` auf das Verzeichnis — Rechte oder Platz.";

    /// Die Hash-Kette in `audit.jsonl` passt nicht mehr zusammen.
    ///
    /// Zwei Stellen bauen ihn (HUM-050): die Prüfung der Kette, die die erste
    /// fehlerhafte Position und den Grund nennt, und der Schreiber beim Start,
    /// wenn der letzte vollständige Record nicht zu Schlüssel oder Ankern
    /// passt. Im zweiten Fall startet der Hintergrunddienst nicht: Eine Kette auf einem
    /// gebrochenen Ende fortzusetzen hieße, jeden neuen Record auf etwas zu
    /// bauen, das `verify` ohnehin verwirft. Dazu kommt der Export, wenn eine
    /// Zeile gar kein Record ist; eine Kette, deren Records nur nicht
    /// zusammenpassen, exportiert er unverändert (HUM-214).
    AUDIT_001 => "audit", "Tamper-evident log broken", "#audit_001",
        "Die Prüfung von `audit.jsonl` findet einen Record, der nicht zu Vorgänger, Hash, MAC oder Anker passt, oder die Datei endet vor einem Anker; beim Start ist es der letzte Record, hinter den der Schreiber den nächsten setzt. Beim Export steht im Log eine Zeile, die kein Record ist, auch eine leere; der Export bricht dann ab und schreibt nichts. Ein Log, dessen Records nicht zusammenpassen, exportiert er dagegen unverändert, den Bruch meldet erst die Prüfung.",
        "`CopyCommand`, der die Datei samt Zeitstempel beiseitelegt; sie bleibt als Beleg liegen, und das Protokoll beginnt neu. Beim Export ein `CopyCommand` mit `humanitl audit verify --file` auf das Log.";

    /// Der Hintergrunddienst hat geantwortet, aber den Aufruf abgelehnt: der Aufruf
    /// selbst passt nicht zum Zustand des Hintergrunddienstes.
    CLI_001 => "cli", "Call refused by the background service", "#cli_001",
        "Ein Aufruf ist am Hintergrunddienst gescheitert, oder eine Ausgabe ließ sich nicht schreiben.",
        "Kein Fix: Der Text nennt den Aufruf und den Grund.";
    /// `--ask terminal` steht für diesen Lauf nicht zur Verfügung.
    ///
    /// Zwei Gründe, und der zweite bleibt: Solange die Kommandozeile kein PTY
    /// anhängt (HUM-042), gibt es überhaupt kein Terminal, in dem die Frage
    /// stehen könnte; danach bleibt sie für Vollbild-TUI-Agenten wie `OpenCode`
    /// verwehrt, weil die Frage dort nicht zu sehen wäre
    /// (`backlog/CONVENTIONS.md` 4.10). Der Befund schlägt in beiden Fällen
    /// `--ask ui` und `--ask none` vor.
    CLI_002 => "cli", "Terminal questions are not possible here", "#cli_002",
        "`--ask terminal` ist für diese Session nicht möglich, etwa bei einem Vollbild-Agenten.",
        "Kein Fix: Der Text nennt die beiden Modi, die gehen.";
    /// Das Unterkommando steht im Vertrag, aber noch nicht in diesem Binary.
    CLI_003 => "cli", "Subcommand not available yet", "#cli_003",
        "Ein Unterkommando gibt es noch nicht; das Issue dazu steht im Text.",
        "`OpenUrl` auf das Issue.";
    /// Die Kommandozeile ließ sich nicht lesen: unbekanntes Unterkommando, fehlendes oder unlesbares Argument (HUM-064).
    CLI_004 => "cli", "Invalid call", "#cli_004",
        "Der Aufruf ist ungültig: unbekanntes Unterkommando, fehlendes Argument, widersprüchliche Schalter.",
        "`CopyCommand` mit der Form, die gilt.";
    /// Die Kommandozeile konnte nicht einmal anfangen: Die Laufzeit, die jeder
    /// Aufruf braucht, liess sich auf diesem Rechner nicht bauen (keine
    /// Threads, kein `epoll`). Kein Fehler des Aufrufers und keiner des
    /// Hintergrunddienstes, deshalb ein eigener Code statt `CLI_004` oder `CLI_001`.
    CLI_006 => "cli", "The runtime could not start", "#cli_006",
        "Die Kommandozeile konnte ihre Laufzeit nicht bauen; der Grund des Betriebssystems steht im Text.",
        "Kein Fix: Der Text nennt, was das Betriebssystem gemeldet hat.";
    /// Die Arbeitsumgebung bietet keinen Platz fuer ein Anzeigesymbol
    /// (GNOME ohne die AppIndicator-Erweiterung). Die Anwendung laeuft
    /// weiter, der Zaehler steht im Fenstertitel; der Fix verweist auf die
    /// Erweiterung (HUM-034). Unter macOS steht der Eintrag in der Menueleiste
    /// immer; dort meldet die App denselben Code, wenn das System ihr keine
    /// Mitteilungen erlaubt (HUM-373).
    UI_002 => "ui", "No room for the tray icon", "#ui_002",
        "Die Arbeitsumgebung bietet keinen Platz für das Anzeigesymbol im Systembereich, oder macOS erlaubt der App keine Mitteilungen.",
        "`OpenUrl` zur AppIndicator-Erweiterung, unter macOS `CopyCommand` zu den Mitteilungs-Einstellungen. Das Fenster bleibt der Weg zur Warteschlange.";

    // HUM-037: der Agent-Adapter und seine Vorprüfung. Neue Einträge stehen am
    // Ende des Registers, nicht bei ihrem Bereich; die Reihenfolge im Quelltext
    // sagt nichts aus, `docs/DIAGNOSTICS.md` gruppiert nach Bereich.
    /// Das Kommando des Agenten ist auf diesem Rechner nicht zu finden: weder
    /// im `$PATH` des Hosts noch als `agent.command`. Ohne Kommando gibt es
    /// nichts zu starten, deshalb ist der Befund blockierend (HUM-037).
    AGENT_001 => "agent", "Agent command not found", "#agent_001",
        "Das Agent-Kommando ist weder im `PATH`, in `~/.opencode/bin`, `~/.local/bin`, `~/bin` noch über `agent.command` gesetzt (HUM-278).",
        "`CopyCommand` mit `humanitl config set agent.command`, der Pfad ist ein Platzhalter, und der Installationsbefehl steht im Text; bei einem Adapter, dessen Programm ein Skript ist (pi, HUM-274), der Installationsbefehl des Adapters selbst, weil der Hintergrunddienst ein Skript nie einbindet.";
    /// `agent.command` zeigt auf eine Datei, die es nicht gibt oder die nicht
    /// ausführbar ist. Die Sandbox startet trotzdem, weil der Pfad in der
    /// Sandbox ein anderer sein kann als auf dem Host; scheitert das `exec`,
    /// meldet der Shim es mit seinem eigenen Exit-Code (HUM-037).
    AGENT_002 => "agent", "Agent command not executable", "#agent_002",
        "`agent.command` zeigt auf etwas, das auf diesem Rechner nicht ausführbar ist.",
        "`ChangeSetting` zurück auf das Standardkommando des Adapters.";
    /// Eine mitgelieferte Vorlage des Adapters (`opencode.json.tmpl`,
    /// `models.json`) ließ sich nicht als JSON lesen oder hat nicht die Form,
    /// die der Adapter erwartet. Das ist ein Fehler im Build, keine
    /// Nutzereingabe: die Dateien liegen unter `agents/` und werden
    /// einkompiliert (HUM-037).
    AGENT_003 => "agent", "Bundled agent template unusable", "#agent_003",
        "Eine mitgelieferte Vorlage des Adapters ist unbrauchbar; das ist ein Fehler im Bau.",
        "Kein Fix: Der Text nennt die Datei.";
    /// Es ist kein Modell konfiguriert (`llm.models` ist leer). Der Adapter
    /// trägt ein Platzhalter-Modell in die Konfiguration des Agenten ein,
    /// damit er überhaupt startet; ob der LLM-Server dieses Modell kennt, weiß
    /// Humanitl nicht (HUM-037, HUM-039).
    LLM_004 => "llm", "No model configured", "#llm_004",
        "`llm.models` ist leer; der Agent bekommt einen Platzhalter statt eines Modells.",
        "`ChangeSetting` auf `llm.endpoint` oder `CopyCommand` mit einem `curl` auf `/models` — erst fragen, dann eintragen.";
    /// Das Kommando des Agenten liegt auf dem Host, aber an einer Stelle, die
    /// die Sandbox nicht einhängt. In der Sandbox scheitert dann das `exec`,
    /// und zwar erst nach dem Start. Der Befund nennt den gefundenen Pfad und
    /// einen Ort, an dem er erreichbar wäre (HUM-037).
    AGENT_004 => "agent", "Agent command not reachable in the sandbox", "#agent_004",
        "Gesucht wird zuerst in der Sandbox: ihr Suchpfad (`sandbox.env` vor `[env]` des Profils), ihre Einhängungen und die Verweise des Profils, relative Einträge gegen `[mounts].work.dst`. Erst wenn dort nichts liegt, gilt der Host, und der Befund nennt beides. Zwei Fälle: das Kommando liegt unter keiner Einhängung, oder es liegt unter einer, deren Verzeichnis der Suchpfad nicht nennt. Was sich nicht entscheiden lässt, erzeugt keinen Befund (HUM-139).",
        "`CopyCommand`, das es an eine eingehängte Stelle installiert; steht die Einhängung und fehlt nur der Suchpfad, kein Fix, der Text nennt die Zeile `PATH` für `[sandbox.env]` in `config.toml`, denn `humanitl config set` schreibt keinen Eintrag dieser Tabelle (HUM-507).";

    // HUM-039: die Durchreiche zum Sprachmodell und die Probe ihres Endpunkts.
    /// Eine durchgereichte Anfrage an das Sprachmodell trägt Funde: mögliche
    /// Geheimnisse oder personenbezogene Daten. Sie wird trotzdem gesendet,
    /// weil der LLM-Endpunkt die erklärte Vertrauensgrenze ist (BACKLOG.md
    /// 4.2); der Befund ist die Warnung, die davon übrig bleibt, und steht als
    /// bernsteinfarbene Zeile am Fluss. Er nennt den Host und die Zahl der
    /// Funde, neue und alle, nie den gefundenen Wert (HUM-039). Seit HUM-354
    /// entsteht er nur, wenn die Anfrage wenigstens einen Fund trägt, vor dem
    /// in diesem Lauf am selben Endpunkt noch nicht oder vor mindestens
    /// fünfzehn Minuten gewarnt wurde; jeder Fund bleibt trotzdem am Fluss und
    /// in der Aufzeichnung.
    LLM_005 => "llm", "Findings in a passthrough request", "#llm_005",
        "Eine durchgereichte Anfrage an das Sprachmodell trägt Funde, vor denen in dieser Session am selben Endpunkt noch nicht oder vor mindestens 15 Minuten gewarnt wurde: Geheimnisse oder personenbezogene Daten. Funde, vor denen kürzlich gewarnt wurde, lösen keine neue Warnung aus, stehen aber weiter an jeder Anfrage in der Aufzeichnung.",
        "Kein Fix: Die Anfrage ist bereits gesendet; der Befund macht es sichtbar.";
    /// Der Endpunkt aus `llm.endpoint` liegt nicht in einem privaten Netz.
    ///
    /// Als privat zählen zwei Wege, und beide genügen für sich: die aufgelöste
    /// Adresse in RFC 1918, Loopback, Link-Local oder CGNAT, oder der Name
    /// `localhost` beziehungsweise ein Name unter `.local`, `.lan`,
    /// `.home.arpa` oder `.internal`. Die Spezifikation von HUM-039 nennt nur
    /// die ersten drei Suffixe; `localhost` und `.internal` kamen bei der
    /// Umsetzung dazu, weil beide dasselbe meinen und ein Mensch sie tippt
    /// (`backlog/CONVENTIONS.md` 4.21).
    ///
    /// Der Befund ist erlaubt und nur ein Hinweis, aber ein wichtiger: Er
    /// heißt, dass der Verkehr an der Warteschlange vorbei den Rechner und das
    /// eigene Netz verlässt (HUM-039).
    LLM_006 => "llm", "LLM endpoint is not on a private network", "#llm_006",
        "Der Endpunkt liegt nicht in einem privaten Netz.",
        "`ChangeSetting` auf `llm.endpoint`, wo die Probe ihn baut; der Verkehr dorthin geht an der Warteschlange vorbei.";
    /// Die Adresse in `llm.endpoint` lässt sich gar nicht als HTTP-Adresse
    /// lesen: ein anderes Schema als `http` oder `https`, kein Host, oder
    /// überhaupt keine URL. Es wurde nichts gemessen und nichts verbunden —
    /// deshalb nicht `LLM_001` und nicht `LLM_003`, die beide eine Beobachtung
    /// am Endpunkt behaupten würden (HUM-039).
    LLM_007 => "llm", "LLM endpoint is not a readable HTTP address", "#llm_007",
        "`llm.endpoint` ist keine lesbare HTTP-Adresse.",
        "`ChangeSetting` auf eine absolute `http`- oder `https`-Adresse.";
    /// Die Suche nach LLM-Servern im eigenen Netz kann nicht stattfinden.
    ///
    /// Drei Fälle, und keiner davon ist ein Fehler des gesuchten Servers: Es
    /// gibt keine Vorgaberoute, also kein eigenes Netz; die Routing-Tabelle
    /// ist nicht lesbar; oder das genannte Netz ist weiter als ein `/24`. Der
    /// letzte Fall ist eine Weigerung und keine Panne — der Text über dem
    /// Knopf verspricht, dass die Suche im eigenen `/24` bleibt, und ein `/16`
    /// wären 65 534 Verbindungsversuche in ein Netz, das dem Menschen
    /// vielleicht nicht gehört (HUM-076).
    LLM_008 => "llm", "The network search cannot run", "#llm_008",
        "Die Suche im Netz kann nicht stattfinden: keine Vorgaberoute, keine lesbare Routing-Tabelle, oder ein Netz jenseits des eigenen `/24`.",
        "Kein Fix: Der Text nennt beide Netze und die Grenze.";

    // HUM-067: `humanitl run`. Neue Einträge stehen am Ende dieser Gruppe.
    /// Der Hintergrunddienst führt genau eine Session, und sie läuft schon.
    ///
    /// Ein zweites `humanitl run` würde die erste nicht ersetzen und auch
    /// nicht daneben laufen; es bekäme eine Sandbox, die einem anderen
    /// Projektverzeichnis gehört. Der Befund nennt die Kennung und den Ordner
    /// der laufenden Sitzung und seit GitHub #13 den Weg zu ihr: `humanitl
    /// go` in ihrem Ordner hängt sich an, statt zu starten, `humanitl sandbox
    /// attach` von überall. Einen Befehl, der eine fremde Sitzung beendet,
    /// nennt er nicht — wer sie gestartet hat, beendet sie dort (HUM-067).
    CLI_005 => "cli", "A session is already running", "#cli_005",
        "In diesem Hintergrunddienst läuft schon eine Session.",
        "`CopyCommand` `humanitl go --dir ORDNER` mit dem Ordner der laufenden Session, sonst `humanitl sandbox attach`: Beide hängen sich an sie an. Beendet wird sie, wo sie gestartet wurde.";

    // HUM-103: der Meta-Fluss in der Historie.
    /// Etwas wollte einen Fluss als vom Proxy selbst beantwortet abschließen,
    /// dessen Anfrage nicht an den reservierten Namen `humanitl.internal` ging
    /// (`Flow::answer`).
    ///
    /// Der Weg von `Received` unmittelbar nach `Recorded` ist der einzige, der
    /// über keine Entscheidung führt, und er gehört allein dem Meta-Endpunkt:
    /// Über eine Meta-Anfrage entscheidet niemand, weil sie nirgendwo hingeht.
    /// Stünde er jeder Anfrage offen, wäre er ein Weg am Menschen vorbei. Der
    /// Befund ist deshalb ein Fehler im Hintergrunddienst und keine Eingabe eines Nutzers;
    /// er trägt kein `fix`, weil nichts einzustellen ist (HUM-103).
    PROXY_009 => "proxy", "Not a meta request", "#proxy_009",
        "Ein Fluss soll als vom Proxy selbst beantwortet gelten, ging aber nicht an `humanitl.internal`.",
        "Kein Fix: Es ist ein Fehler im Hintergrunddienst, keine Eingabe des Nutzers.";

    // HUM-120: die drei unbewachten Spannen der Verbindung. Neue Einträge des
    // Bereichs `proxy` stehen am Ende dieser Gruppe.
    /// Der Accept-Loop hat eine Verbindung abgelehnt, weil
    /// `limits.max_client_connections` erreicht war. Der Client bekommt `503`
    /// und die Verbindung wird geschlossen; angenommen und liegen gelassen wird
    /// sie nicht (HUM-120).
    ///
    /// Der Befund gehört zur Sitzung und zu keinem Fluss: Es wurde keine
    /// Anfrage gelesen, es gibt also nichts, was jemand entscheiden könnte. Er
    /// nennt die Zahl der Ablehnungen seit der letzten Meldung, denn die
    /// einzelne Ablehnung sagt wenig und ihre Häufung alles.
    ///
    /// **Er wird bewusst zusammengefasst gemeldet.** Ein Befund je abgelehnter
    /// Verbindung wäre selbst der Angriff: Der Ereignisstrom der Oberfläche hat
    /// `limits.event_buffer` Plätze, und wer ihn überläuft, nimmt dem Menschen
    /// die Sicht auf die Flüsse, die es wirklich gibt. Die Grenze schützt den
    /// Host, und ihre Meldung darf ihn nicht an anderer Stelle wieder öffnen.
    PROXY_010 => "proxy", "Connection limit reached", "#proxy_010",
        "Die Zahl gleichzeitiger Verbindungen aus der Sandbox hat `limits.max_client_connections` erreicht.",
        "`ChangeSetting` auf die doppelte Grenze, höchstens die Obergrenze der Prüfung; steht sie schon dort, kein Fix (HUM-507).";
    /// Der Client hat den Kopf seiner Anfrage vollständig geschickt und im
    /// Rumpf länger als `limits.body_timeout_secs` geschwiegen. Der Proxy
    /// antwortet mit `408` und schließt die Verbindung (HUM-120).
    ///
    /// Gemessen wird die Stille **zwischen zwei Stücken**, nicht die
    /// Gesamtdauer: Ein großer Upload darf so lange dauern, wie er dauert.
    ///
    /// Auch dieser Befund hängt an keinem Fluss. Der Fluss entsteht erst, wenn
    /// der Rumpf vollständig gepuffert ist — vorher gibt es keine Anfrage, die
    /// ein Mensch sehen könnte, und genau das war die Lücke: Die Verbindung
    /// blieb stehen, ohne dass irgendetwas davon sichtbar wurde. Er wird wie
    /// [`PROXY_010`] zusammengefasst gemeldet, aus demselben Grund.
    PROXY_011 => "proxy", "Request body stalled", "#proxy_011",
        "Ein Anfrage-Rumpf ist stehengeblieben und hat die Frist überschritten.",
        "`ChangeSetting` auf die doppelte Frist, höchstens die Obergrenze der Prüfung; steht sie schon dort, kein Fix (HUM-507).";
    // HUM-075: `humanitl doctor`. Ein Code je Prüfung, damit eine Zeile der
    // Ausgabe und ihr Befund nicht auseinanderlaufen können, dazu zwei für die
    // beiden Arten, nicht gemessen zu haben.
    /// `bubblewrap` fehlt oder ist älter als die Untergrenze des Launchers.
    ///
    /// Beide Fälle stehen unter demselben Code, weil derselbe Befehl beide
    /// behebt; welcher von beiden vorliegt, sagt das `why` und der Beleg der
    /// Zeile. Ohne `bwrap` gibt es keine Sandbox, deshalb blockierend
    /// (HUM-075).
    DOCTOR_001 => "doctor", "Sandbox tool missing or too old", "#doctor_001",
        "Die Prüfung dieses Rechners fand kein `bubblewrap` oder ein zu altes.",
        "`CopyCommand` mit dem Installationsbefehl.";
    /// Ein unprivilegierter Nutzer-Namensraum ließ sich nicht aufmachen.
    ///
    /// Gemessen wird mit `bwrap` und nicht mit `unshare`: Auf Ubuntu ab 23.10
    /// schränkt `AppArmor` unprivilegierte Namensräume ein, das ausgelieferte
    /// `bwrap` trägt dafür aber ein Profil. Der Befund nennt, was
    /// `/proc/sys/kernel/apparmor_restrict_unprivileged_userns` und
    /// `/proc/sys/kernel/unprivileged_userns_clone` dazu sagen, und
    /// unterscheidet dabei eine Datei, die es nicht gibt, von einer mit
    /// unbrauchbarem Wert (HUM-075).
    DOCTOR_002 => "doctor", "User namespaces not available", "#doctor_002",
        "Unprivilegierte Namensräume stehen auf diesem Rechner nicht zur Verfügung.",
        "`CopyCommand` mit dem `sysctl`-Aufruf.";
    /// Der Kernel taugt nicht für den seccomp-Filter des Shims.
    ///
    /// Blockierend, wenn `/proc/self/status` gar kein Feld `Seccomp` führt:
    /// Dann ist der Kernel ohne `CONFIG_SECCOMP` gebaut, und der Shim kann
    /// seinen Filter nicht laden. Eine Warnung, wenn der Kernel älter ist als
    /// die Fassung, gegen die der Filter gemessen wurde (HUM-075).
    DOCTOR_003 => "doctor", "Kernel without usable seccomp", "#doctor_003",
        "Der Kernel hat kein brauchbares seccomp; die dritte Garantie wäre nicht zu halten.",
        "`OpenUrl` auf die Dokumentation zu seccomp — ohne den Kernel hilft keine Einstellung.";
    /// `$XDG_RUNTIME_DIR` fehlt, gehört einem anderen oder steht offen.
    ///
    /// Dort liegen der Socket des Hintergrunddienstes und das Session-Token. Ein
    /// Verzeichnis, in das Gruppe oder Welt hineindarf, wäre der bequemste Weg
    /// an jeder Entscheidung vorbei; eines, das einem anderen Nutzer gehört,
    /// ebenso (HUM-075).
    DOCTOR_004 => "doctor", "Runtime directory missing or not private", "#doctor_004",
        "Das Laufzeitverzeichnis fehlt oder ist nicht privat.",
        "`SetEnv` oder der Hinweis auf die Rechte.";
    /// Es gibt keine brauchbare systemd-Nutzersitzung.
    ///
    /// Nur eine Warnung: Ohne systemd startet man `humanitld` von Hand, und
    /// alles Weitere läuft genauso. Was fehlt, ist der Start beim Anmelden
    /// (HUM-075).
    DOCTOR_005 => "doctor", "No systemd user session", "#doctor_005",
        "Es gibt keine systemd-Nutzersitzung, in der der Hintergrunddienst starten könnte.",
        "`CopyCommand` je nach Lage: `humanitld` von Hand, `systemctl --user --failed` oder `loginctl enable-linger`.";
    /// Der Hintergrunddienst antwortet nicht oder spricht einen anderen Vertrag.
    ///
    /// Der Befund des Verbindungsversuchs steht im `why`, mit seinem eigenen
    /// Code davor; der Doctor führt je Zeile genau einen Code, damit Zeile und
    /// Befund zusammenbleiben. Eine andere Major-Version ist blockierend, eine
    /// fehlende Verbindung nur eine Warnung: Der Doctor selbst läuft auch ohne
    /// Hintergrunddienst, und genau dafür ist er da (HUM-075). A background service of the same major
    /// but another version than the client is a warning as well, with the
    /// restart as fix: a package upgrade leaves the running user background service in
    /// place (HUM-277).
    DOCTOR_006 => "doctor", "Background service not reachable or on another protocol", "#doctor_006",
        "Der Hintergrunddienst antwortet nicht oder spricht einen anderen Vertrag.",
        "`CopyCommand` mit dem Startbefehl.";
    /// Das Kommando des Agenten liegt nicht im `PATH` des Hosts.
    ///
    /// Eine Warnung und kein Fehler: Der Pfad in der Sandbox kann ein anderer
    /// sein als der auf dem Host, und ob das `exec` gelingt, entscheidet der
    /// Shim. Ohne das Kommando läuft der Agent aber nicht (HUM-075, HUM-037).
    DOCTOR_007 => "doctor", "Agent command not on PATH", "#doctor_007",
        "Das Agent-Kommando liegt weder im `PATH` des Hintergrunddienstes noch in `~/.opencode/bin`, `~/.local/bin` oder `~/bin` (HUM-278). Geprüft wird nur ein Agent, dessen Programm von diesem Rechner kommt; ein isoliert installierter hat seine eigene Zeile (GitHub #265).",
        "`CopyCommand` mit `humanitl config set agent.command`, der Pfad ist ein Platzhalter, und der Installationsbefehl steht im Text; bei einem Adapter, dessen Programm ein Skript ist (pi, HUM-274), der Installationsbefehl des Adapters selbst, weil der Hintergrunddienst ein Skript nie einbindet.";
    /// Der Endpunkt des Sprachmodells fehlt oder hat nicht geantwortet.
    ///
    /// Steht nur nach einer Messung. Der Befund der Endpunkt-Probe steht mit
    /// seinem Code im `why`. Wurde gar nicht gemessen, ist es `DOCTOR_013`
    /// (HUM-075, HUM-039).
    DOCTOR_008 => "doctor", "Language model not reachable", "#doctor_008",
        "Das Sprachmodell war nicht erreichbar, als jemand danach gefragt hat — oder es ist gar keines eingetragen und der Agent braucht eines. Ein Agent mit eigenem Anbieter, etwa Claude Code, braucht ohne `llm.endpoint` keines; dann ist die Zeile in Ordnung (GitHub #265).",
        "`CopyCommand` mit dem `curl` auf den Endpunkt; ohne Eintrag `ChangeSetting` auf `llm.endpoint`.";
    /// Die Arbeitsumgebung hat keinen Platz für das Anzeigesymbol.
    ///
    /// Entweder fehlt `libayatana-appindicator3`, oder die Sitzung ist GNOME,
    /// das seit 3.26 keinen eigenen Bereich für Anzeigesymbole mehr hat und
    /// die AppIndicator-Erweiterung braucht. Die Anwendung läuft weiter; der
    /// Zähler der wartenden Anfragen steht dann im Fenstertitel (HUM-075,
    /// HUM-034).
    DOCTOR_009 => "doctor", "No room for the tray icon", "#doctor_009",
        "Die Arbeitsumgebung bietet keinen Platz für das Anzeigesymbol.",
        "`CopyCommand` für das fehlende Portal oder die Erweiterung; ohne sie bleibt das Fenster der Weg.";
    /// Renderer und Grafiktreiber vertragen sich voraussichtlich nicht.
    ///
    /// Der bekannte Fall ist Impeller auf einem geladenen NVIDIA-Modul unter
    /// Wayland: Die Oberfläche startet und bleibt schwarz. Der Befund nennt
    /// den Schalter, mit dem sie ohne Impeller startet (HUM-075).
    DOCTOR_010 => "doctor", "Renderer and graphics driver do not agree", "#doctor_010",
        "Renderer und Grafiktreiber vertragen sich nicht; das Fenster bliebe schwarz.",
        "`OpenUrl` auf die Dokumentation zu Impeller und dem Software-Renderer.";
    /// Im Datenverzeichnis ist wenig Platz.
    ///
    /// Die Aufzeichnung legt dort Flows und Bodies ab. Der Vorschlag ist eine
    /// kürzere Aufbewahrung, nicht das Abschalten der Aufzeichnung: Ohne sie
    /// gilt die Zusage „alles wird aufgezeichnet" nicht mehr (HUM-075,
    /// HUM-026).
    DOCTOR_011 => "doctor", "Little space in the data directory", "#doctor_011",
        "Im Datenverzeichnis ist wenig Platz; Aufzeichnung und Blobs wachsen dort.",
        "`ChangeSetting` auf eine kürzere `recorder.retention_days` — oder Platz schaffen.";
    /// Eine Prüfung ließ sich auf diesem Rechner nicht durchführen.
    ///
    /// Der einzige ehrliche Ausgang, wenn die Quelle fehlt oder nicht lesbar
    /// ist: Eine Prüfung, die nicht nachsehen konnte, ist nicht grün. Das `why`
    /// nennt die Prüfung und den Grund, der `fix` den Befehl, den der Doctor
    /// versucht hat und den ein Mensch von Hand nachfahren kann (HUM-075).
    DOCTOR_012 => "doctor", "Check could not run", "#doctor_012",
        "Eine Prüfung ließ sich auf diesem Rechner nicht durchführen; niemand hat sie bestanden oder verfehlt.",
        "Der Fix nennt den Befehl, der sie ausführen würde.";
    /// Der Endpunkt des Sprachmodells wurde nicht angesprochen.
    ///
    /// Nicht `DOCTOR_012`: Dort konnte der Doctor nicht nachsehen, hier wollte
    /// er nicht. Die Erreichbarkeit des Sprachmodells ist die einzige Prüfung,
    /// hinter der eine Verbindung stünde, und sie läuft nie als Nebenwirkung
    /// eines anderen Befehls oder beim Öffnen eines Bildschirms. Der `fix`
    /// nennt den Befehl, der sie auslöst (HUM-075, HUM-039).
    DOCTOR_013 => "doctor", "Language model not contacted", "#doctor_013",
        "Das Sprachmodell wurde nicht angesprochen, weil niemand darum gebeten hat.",
        "`CopyCommand` mit `humanitl doctor --probe-llm`.";
    /// `SetConfig` nimmt diesen Schlüssel oder diesen Wert nicht an.
    ///
    /// Der Schreibweg ist mit Absicht schmal (HUM-151, geweitet in HUM-069):
    /// Er nimmt die Einstellungen des Formulars an (`hold.timeout_secs`,
    /// `hold.ask_mode`, `ui.language`, `ui.theme`, `ui.notifications`,
    /// `sandbox.work_dir`, `llm.endpoint`, `llm.models`) und eine Variable
    /// unter `sandbox.env`, deren Wert das Zertifikat ist, das Humanitl in der
    /// Sandbox einhängt. Alles andere steht von Hand in `config.toml`.
    CONFIG_014 => "config", "Setting cannot be changed through the background service", "#config_014",
        "`SetConfig` bekommt einen Schlüssel außerhalb des Formulars oder eine Variable unter `sandbox.env`, deren Wert nicht das Zertifikat in der Sandbox ist.",
        "Kein Fix: Der Text nennt, was angenommen wird; alles andere steht von Hand in `config.toml` (`humanitl config edit`).";
    /// `config.toml` wurde nicht geschrieben.
    ///
    /// Entweder steht `sandbox` oder `sandbox.env` dort in einer Form, die sich
    /// nicht ändern lässt, ohne mehr als den einen Wert zu ändern, oder die
    /// Datei ließ sich nicht anlegen oder ersetzen. In beiden Fällen ist die
    /// Datei unberührt (HUM-151).
    CONFIG_015 => "config", "config.toml not written", "#config_015",
        "`config.toml` ließ sich nicht ändern, ohne mehr als den einen Wert zu ändern, oder nicht schreiben; sie ist unberührt.",
        "Kein Fix: Der Text nennt die Zeile, die von Hand in den Block `[sandbox.env]` gehört.";
    /// Die letzte Zeile von `audit.jsonl` war unvollständig und liegt jetzt
    /// daneben.
    ///
    /// Ein hart beendeter Hintergrunddienst kann mitten in einer Zeile aufhören. Der
    /// Schreiber legt den Rest beim nächsten Start als
    /// `audit.jsonl.corrupt-<ts>` ab und setzt die Kette am letzten
    /// vollständigen Record fort. Es entsteht keine Lücke; der verlorene
    /// Record fehlt, und das ist die dokumentierte Grenze „nie geschriebene
    /// Ereignisse" (HUM-050).
    AUDIT_002 => "audit", "Incomplete last line set aside", "#audit_002",
        "Beim Start endet `audit.jsonl` nicht mit einem Zeilenumbruch; der Rest hinter dem letzten vollständigen Record wurde in eine eigene Datei verschoben.",
        "Kein Fix nötig: Der Text nennt die Datei mit dem Rest, und das Protokoll läuft weiter.";
    /// Ein Record trug Daten, die sich nicht kanonisch schreiben lassen.
    ///
    /// Ein Programmfehler: Jede Art von Record trägt nur Ganzzahlen, Strings,
    /// Booleans und Listen davon. Im Debug-Build hält der Schreiber an, im
    /// Release-Build schreibt er den Record mit `data: {"error":"non_canonical"}`,
    /// damit die Kette keine Lücke bekommt (HUM-050).
    AUDIT_003 => "audit", "Audit data not canonical", "#audit_003",
        "Die Daten eines Records enthielten eine Zahl, die keine Ganzzahl ist; geschrieben wurde der Record mit einem Platzhalter statt der Daten.",
        "Kein Fix für Nutzer: ein Programmfehler; der Text nennt die Art des Records.";
    /// Ein anderer Prozess hält die Sperre auf `audit.jsonl`.
    ///
    /// Zwei Hintergrunddienste dürfen nie in dieselbe Kette schreiben: Beide hielten
    /// `seq` und Hash des Endes im Speicher, und die Zeilen des einen hingen
    /// an einem Ende, das der andere schon überschrieben hat (HUM-050).
    AUDIT_004 => "audit", "Audit log in use by another background service", "#audit_004",
        "Beim Start hält ein anderer Prozess die exklusive Sperre auf `audit.jsonl`.",
        "`CopyCommand` mit `humanitl daemon status`: den laufenden Hintergrunddienst finden und beenden.";
    /// Der HMAC-Schlüssel des Audit-Logs ist nicht benutzbar.
    ///
    /// Bis HUM-048 den Keyring bringt, liegt er als Datei im Datenverzeichnis
    /// und wird geprüft wie der Schlüssel der CA: reguläre Datei, `0600`, dem
    /// Nutzer gehörend, genau 32 Bytes (HUM-050).
    AUDIT_005 => "audit", "Audit key unusable", "#audit_005",
        "Die Schlüsseldatei ist ein Symlink oder keine reguläre Datei, trägt Rechte für Gruppe oder Andere, gehört einem anderen Nutzer, hat nicht genau 32 Bytes oder lässt sich nicht anlegen.",
        "`CopyCommand`: `rm` für einen verbrannten Schlüssel, sonst `ls -ln` auf die Datei oder `mkdir`/`chmod` auf das Verzeichnis.";
    /// `audit.jsonl` oder die Anker-Tabelle lässt sich nicht öffnen, lesen,
    /// schreiben oder synchronisieren (HUM-050).
    AUDIT_006 => "audit", "Audit log not writable", "#audit_006",
        "Datei, Verzeichnis oder Anker-Tabelle des Audit-Logs lassen sich nicht öffnen, lesen, schreiben oder auf die Platte bringen.",
        "`CopyCommand` mit `ls -ld` und `df -h` auf das Verzeichnis — Rechte oder Platz.";
    /// Das Audit-Log endete beim Start vor einem Anker; die Kette läuft hinter
    /// dem letzten Anker weiter.
    ///
    /// Wer `audit.jsonl` löscht, kürzt oder nach einem `AUDIT_001`
    /// beiseitelegt, lässt die Anker in `audit_anchors` zurück. Der Hintergrunddienst
    /// startet trotzdem: Er schreibt `audit.resumed` unter der Nummer hinter dem
    /// letzten Anker, mit dessen Hash als Vorgänger. Die Lücke bleibt für
    /// `verify` ein Bruch, und die Anker bleiben als Beleg liegen (HUM-050).
    AUDIT_007 => "audit", "Tamper-evident log continued past the last anchor", "#audit_007",
        "Beim Start endet `audit.jsonl` vor einem Anker aus `audit_anchors`; das Protokoll läuft hinter diesem Anker weiter, und die Prüfung meldet die Lücke weiter als Bruch.",
        "Kein Fix nötig: Der Text nennt, wo das Log endete und hinter welchem Anker das Protokoll weiterläuft.";
    /// Die Tabelle `resolver.overrides` ist nicht leer.
    ///
    /// Für die Namen darin antwortet die Konfiguration und nicht der
    /// Namensdienst, und der Verkehr geht an die Adresse, die dort steht. Das
    /// ist ein Testhebel; der Start sagt es, damit er nicht unbemerkt in einem
    /// Alltagslauf steht, so wie `CONFIG_011` es für `resolver.test_ca` tut
    /// (HUM-024).
    CONFIG_016 => "config", "Fixed name mappings set", "#config_016",
        "`resolver.overrides` beantwortet die genannten Namen aus der Konfiguration, statt zu fragen; der Verkehr geht an die Adresse, die dort steht.",
        "`ChangeSetting` auf eine leere Tabelle (`{}`), wenn die festen Adressen nicht gemeint waren.";
    /// Die Sandbox ging erst auf `SIGKILL`, oder danach lag kein Exit-Status
    /// vor.
    ///
    /// Ein Agent darf `SIGTERM` abfangen; ein Vollbild-TUI tut das. Der
    /// Abschied wartet deshalb `KILL_GRACE` auf ihn und schickt danach
    /// `SIGKILL` (`SandboxHandle::terminate`). Dass es so weit kam, steht in
    /// diesem Befund, damit ein Mensch den Unterschied zwischen „der Agent hat
    /// aufgeräumt" und „der Agent wurde erschlagen" sieht.
    ///
    /// Bleibt danach der Exit-Status aus, heißt das zunächst nur das: Der
    /// Status kommt von dem Faden, der die Sandbox gestartet hat, und der
    /// sammelt zuerst die Leser der Ausgabe ein. Ob wirklich ein Prozess
    /// überlebt hat, wird deshalb gefragt (`/proc/<pid>/stat`) und nicht
    /// geschlossen: Nur wenn er noch da ist, ist der Befund blockierend und
    /// nennt den Befehl, der seinen Zustand zeigt; sonst bleibt es bei einer
    /// Warnung über den fehlenden Status (HUM-142).
    SANDBOX_029 => "sandbox", "Sandbox ended only after the deadline", "#sandbox_029",
        "Der Agent hat `SIGTERM` nicht beantwortet, und nach der Frist folgte `SIGKILL`; oder danach lag kein Exit-Status vor.",
        "Kein Fix, wenn `SIGKILL` gewirkt hat oder nur der Status ausblieb; lebt der Prozess weiter, nennt der Text `ps -o stat= -p <pid>`.";
    /// Der Hintergrunddienst hat seine Aufgaben beim Abschied abgebrochen, statt weiter
    /// auf sie zu warten.
    ///
    /// Nach dem Signal beendet der Hintergrunddienst erst die Sandbox und wartet dann
    /// befristet auf seine eigenen Aufgaben. Wer nach der Frist noch läuft,
    /// wird fallen gelassen: Ein Abschied ohne Frist ist kein Abschied,
    /// sondern ein Hänger ohne Meldung (HUM-142).
    DAEMON_009 => "daemon", "Tasks cancelled on shutdown", "#daemon_009",
        "Beim Beenden liefen nach der Frist noch Aufgaben des Hintergrunddienstes; der Prozess endet trotzdem.",
        "Kein Fix für Nutzer: Der Text nennt die Frist; ein Bericht mit dem Log dieses Starts hilft weiter.";
    // HUM-047: Die bearbeitete Anfrage. Jede dieser Prüfungen steht zwischen
    // der Entscheidung eines Menschen und dem Netz; was sie ablehnt, geht
    // nicht hinaus.
    /// Die bearbeitete Anfrage nennt ein anderes Ziel als die gehaltene.
    ///
    /// Die Sicherheitsgrenze von HUM-047 und der Grund, warum die Prüfung im
    /// Hintergrunddienst steht und nicht im gesperrten Eingabefeld der Oberfläche: Ein
    /// Client, der die Oberfläche nicht ist, darf eine freigegebene Anfrage
    /// nicht umlenken.
    EDIT_001 => "edit", "Target of the edited request differs", "#edit_001",
        "Host, Port oder Schema der bearbeiteten Anfrage weichen nach der Normalisierung von der wartenden ab.",
        "Kein Fix: Wer ein anderes Ziel will, stellt eine neue Anfrage; über diese hier hat niemand für dieses Ziel entschieden.";
    /// Die Methode der bearbeiteten Anfrage ist kein Token.
    EDIT_002 => "edit", "Invalid method in the edited request", "#edit_002",
        "Die Methode ist leer, länger als 16 Zeichen oder enthält etwas anderes als Großbuchstaben.",
        "Kein Fix-Knopf: Der Text nennt die abgelehnte Methode; die Oberfläche schreibt sie in Großbuchstaben.";
    /// Pfad und Query der bearbeiteten Anfrage sind keine Origin-Form.
    EDIT_003 => "edit", "Invalid path in the edited request", "#edit_003",
        "Der Pfad beginnt nicht mit `/`, oder er enthält ein Leerzeichen oder ein Steuerzeichen.",
        "Kein Fix-Knopf: Der Text nennt die Stelle; Query-Werte gehören URL-kodiert.";
    /// Der bearbeitete Body liegt über der Grenze, gegen die gepuffert wurde.
    ///
    /// Die Nummer 004 bleibt mit Absicht frei. Sie stand in der Spezifikation
    /// von HUM-047 für eine gesperrte Kopfzeile im Edit; die wird nicht
    /// abgelehnt, sondern still verworfen und im Tracing als
    /// `edit.locked_header_dropped` vermerkt, weil der Hintergrunddienst diese Werte
    /// ohnehin selbst setzt. Ein Code, den niemand auslöst, wäre eine falsche
    /// Aussage über den Vertrag (`backlog/CONVENTIONS.md` 4.13).
    EDIT_005 => "edit", "Edited body over the limit", "#edit_005",
        "Der Body der bearbeiteten Anfrage ist größer als die Grenze, gegen die der Hold gepuffert hat (`limits.hold_body_cap_bytes`).",
        "`ChangeSetting` auf `limits.hold_body_cap_bytes`, oder weniger schicken.";
    /// Eine maskierte Kopfzeile der Bearbeitung gehört zu keinem Wert der
    /// wartenden Anfrage mehr (GitHub #312).
    EDIT_006 => "edit", "Hidden header value changed in the edited request", "#edit_006",
        "Eine Kopfzeile der bearbeiteten Anfrage trägt noch Punkte (`••••`), und sie passen zu keinem Wert der wartenden Anfrage mehr oder zu mehreren. Punkte, die für einen verborgenen Wert stehen, gehen nie hinaus; die Anfrage ist blockiert.",
        "Kein Fix-Knopf: Den gezeigten Text unverändert lassen, dann geht der Wert des Agenten hinaus, oder den ganzen Wert selbst eintragen. Der Agent kann die Anfrage erneut stellen.";
    // HUM-070: `humanitl config`, `humanitl audit` und `humanitl daemon`.
    // `DAEMON_009` gehört HUM-142 (Abschied des Hintergrunddienstes); die Nummern hier
    // folgen darauf.
    /// Es gibt keine systemd-Nutzersitzung, in der ein Nutzerdienst leben
    /// könnte.
    ///
    /// `systemctl --user` und `journalctl --user` brauchen `XDG_RUNTIME_DIR`
    /// und einen laufenden `systemd --user`. Über SSH ohne Linger fehlt
    /// beides, und dann ist der einzig sinnvolle Vorschlag
    /// `loginctl enable-linger` (HUM-070). `DOCTOR_005` sagt dasselbe als
    /// Zeile des Selbsttests; dieser Code ist der Abbruch eines Befehls, der
    /// die Sitzung wirklich gebraucht hätte: `daemon install` bricht damit ab,
    /// bevor es etwas schreibt, und ebenso, wenn `systemctl` den Bus der
    /// Sitzung nicht findet.
    DAEMON_010 => "daemon", "No systemd user session", "#daemon_010",
        "`XDG_RUNTIME_DIR` fehlt, oder `systemctl --user` findet den Bus der Nutzersitzung nicht, und der Befehl braucht die Nutzersitzung.",
        "`CopyCommand`: `loginctl enable-linger $USER`, damit die Nutzersitzung auch ohne Anmeldung steht. Als root endet jedes Unterkommando von `humanitl daemon` außer `install --print` vor dem ersten Schritt mit diesem Code, ohne Vorschlag: Der Grund beginnt mit „Humanitl runs as root; start it as your own user“, denn root hat keine Nutzersitzung für Humanitl, und `enable-linger` legte einen Dienst von root an.";
    /// Die Binaries aus einem `AppImage` ließen sich nicht nach
    /// `~/.local/lib/humanitl/` legen.
    ///
    /// Das Verzeichnis ist ein Verweis, gehört einem anderen Konto oder lässt
    /// sich nicht schreiben, oder im Bild fehlen Domain-Katalog oder
    /// Sandbox-Profil (HUM-165). Die Unit ist dann nicht geschrieben und der
    /// Verweis `current` zeigt, wohin er vorher zeigte (HUM-070).
    DAEMON_011 => "daemon", "Programs from the AppImage cannot be stored", "#daemon_011",
        "`daemon install` aus einem `AppImage` kann Hintergrunddienst, Shim, Katalog und Profil nicht nach `~/.local/lib/humanitl/<version>.<stempel>/` kopieren oder `current` nicht umhängen, oder Katalog oder Profil fehlen im Bild.",
        "`CopyCommand` mit `ls -ln` auf das Verzeichnis; der Text nennt den Grund. Fehlen Katalog oder Profil im Bild, `OpenUrl` auf die Veröffentlichungen: Nur ein vollständiges `AppImage` hilft.";
    /// `journalctl` liegt nicht im `PATH`.
    ///
    /// Das ist kein Fehler der Sitzung, sondern ein fehlendes Programm; der
    /// Vorschlag ist deshalb das Paket und nicht `loginctl` (HUM-070).
    DAEMON_012 => "daemon", "journalctl not found", "#daemon_012",
        "`humanitl daemon logs` findet kein `journalctl` im `PATH`.",
        "`CopyCommand`: `sudo apt-get install systemd`, das Paket, das `journalctl` mitbringt.";
    /// Der Audit-Export ließ sich nicht schreiben.
    ///
    /// Die Zieldatei gibt es schon, ihr Verzeichnis fehlt, oder das Schreiben
    /// scheitert. Ein vorhandener Export wird nie überschrieben: Er ist ein
    /// Beleg, und ein `--force` gibt es aus demselben Grund nicht wie bei
    /// `daemon install`. Ein gescheiterter Export lässt keine halbe Datei
    /// liegen (HUM-070).
    AUDIT_008 => "audit", "Audit export not writable", "#audit_008",
        "Die Zieldatei von `humanitl audit export` liegt schon da, ihr Verzeichnis fehlt, oder das Schreiben scheitert.",
        "`CopyCommand`, das die vorhandene Datei beiseitelegt; sonst nennt der Text den Pfad und den Grund.";
    /// `humanitl config edit` findet keinen Editor oder kann ihn nicht
    /// starten (HUM-070).
    CONFIG_017 => "config", "No editor found", "#config_017",
        "Weder `$VISUAL` noch `$EDITOR` ist gesetzt und weder `nano` noch `vi` liegt im `PATH`, oder der genannte Editor startet nicht.",
        "`SetEnv`: `EDITOR=nano`.";
    /// Ein Schlüssel, der eine Gruppe von Einstellungen benennt, soll einen
    /// Wert bekommen (HUM-070).
    CONFIG_018 => "config", "Key is a group", "#config_018",
        "`humanitl config set` bekommt einen Pfad wie `hold`, unter dem weitere Schlüssel stehen, statt eines einzelnen Werts.",
        "`CopyCommand`: `humanitl config get <gruppe>` zeigt die Schlüssel darunter.";
    /// Eine `Audit`-Anfrage lässt sich so nicht ausführen (HUM-156).
    ///
    /// Keine Operation, ein Exportformat außer `jsonl` und `csv`, ein Zielpfad,
    /// der nicht absolut ist, eine verlangte Host-Schwärzung, die es noch nicht
    /// gibt, oder ein Zeitpunkt oder Cursor, der sich nicht lesen lässt. Eine
    /// abgelehnte Anfrage prüft nichts und schreibt nichts.
    AUDIT_009 => "audit", "Invalid audit request", "#audit_009",
        "Eine `Audit`-Anfrage nennt keine Operation, ein unbekanntes Exportformat, einen relativen Zielpfad, eine Host-Schwärzung oder einen unlesbaren Zeitpunkt oder Cursor.",
        "`CopyCommand` mit `humanitl audit --help`; der Text nennt das Feld, das nicht stimmt.";
    // HUM-049: Die harte Sperre für bestätigte Geheimnisse.
    /// Eine Anfrage trägt ein Geheimnis, das eine Prüfsumme bestätigt, und
    /// `hold.hard_block_checksum_secrets` steht an.
    ///
    /// Gilt für IBAN, Kreditkarte, API-Schlüssel und JWT, sobald der Fund die
    /// Stufe `checksum` hat; ein Muster ohne Bestätigung sperrt nie hart, weil
    /// Muster Fehlalarme haben (HUM-049). Die Sperre sitzt im Hintergrunddienst und nicht
    /// in der Oberfläche: Sie wird an der eingetroffenen Anfrage angesagt, die
    /// gehalten wird, weist dort jedes `Allow` zurück, macht aus einer
    /// Regel-Freigabe eine Sperre (HUM-159) und greift an einer bearbeiteten
    /// Fassung, die nach dem erneuten Scan ein solches Geheimnis noch trägt.
    /// Nummern 001 bis 003 sind nicht vergeben;
    /// der Name stand so in der Spezifikation und in der Oberfläche fest.
    HOLD_004 => "hold", "Confirmed secret locked", "#hold_004",
        "Die Anfrage oder ihre bearbeitete Fassung trägt einen prüfsummen-bestätigten Fund der Art IBAN, Kreditkarte, API-Schlüssel oder JWT, und `hold.hard_block_checksum_secrets` ist an.",
        "`ChangeSetting` auf `hold.hard_block_checksum_secrets = false`; sonst geht die Anfrage nur ohne den Wert hinaus, im Editor ersetzt oder vom Agenten neu gestellt.";
    // HUM-053: Socket-Aktivierung durch `humanitld.socket`.
    /// Den Socket, den systemd übergeben hat, kann der Hintergrunddienst nicht bedienen.
    ///
    /// `LISTEN_PID` nennt diesen Prozess, aber `LISTEN_FDS` ist keine Zahl
    /// oder größer als eins, Deskriptor 3 ist nicht offen, kein lauschender
    /// Unix-Stream-Socket, oder er liegt an einem anderen Pfad als dem, an dem
    /// die Clients suchen. Der Hintergrunddienst
    /// startet dann nicht: Ein Dienst, der auf einem Socket lauscht, den
    /// niemand findet, wäre der Fehler, den ein Paket am spätesten zeigt.
    DAEMON_013 => "daemon", "Handed-over socket unusable", "#daemon_013",
        "systemd übergibt per Socket-Aktivierung mehr als einen Socket, eine Nummer 3, die nicht offen ist, keinen lauschenden Unix-Stream-Socket, oder einen an einem anderen Pfad als `$XDG_RUNTIME_DIR/humanitl/daemon.sock`.",
        "`CopyCommand`: `systemctl --user cat humanitld.socket` zeigt, worauf `ListenStream` zeigt.";
    // HUM-137: Ein Agent, den es nicht gibt, fällt nicht mehr lautlos aus.
    /// Der Agent ist nie gelaufen: Der Shim meldet auf seinem Berichtskanal
    /// ein gescheitertes `exec` (`EXEC fail errno=<n>`), oder das Kommando
    /// endete mit `127` oder `126`, bevor es ein einziges Byte geschrieben
    /// hat.
    ///
    /// Die Sandbox steht und ihre drei Garantien gelten; nur das Kommando
    /// darin ließ sich nicht starten, meist weil es nicht auf dem `PATH` der
    /// Sandbox liegt. Was im Terminal steht, entscheidet nie: Die Zeile des
    /// Shims kann ein Agent nachdrucken, den Bericht nicht, und ohne Bericht
    /// zählt jedes Byte, auch Leerraum. Ein Agent, der schreibt und sich dann
    /// beendet (`--version`), ist kein Fall dieses Codes. Fehler und nicht
    /// blockierend: Die Sandbox ist auch ohne Agenten eine gültige Sitzung
    /// (HUM-137).
    AGENT_005 => "agent", "Agent did not start", "#agent_005",
        "Der Shim meldet auf dem Berichtskanal `EXEC fail`, oder das Kommando endet ohne dieses Signal mit Exit-Code `127` oder `126`, ohne ein einziges Byte geschrieben zu haben. Der Befund nennt das Kommando und den `PATH` der Sandbox; den `PATH` hält er zurück, wenn ein Mensch ihn geschrieben hat (`sandbox.env` oder ein eigenes Profil), wie die Umgebungstabelle.",
        "`CopyCommand` mit `humanitl sandbox run -- /bin/sh -c 'command -v …'`: fragt dieselbe Sandbox, wo das Kommando liegt. Was eingehängt wird, entscheidet das Profil.";
    // HUM-077: `humanitl daemon uninstall`.
    /// `humanitl daemon uninstall` ist nicht ganz durchgekommen.
    ///
    /// Entweder hat `systemctl --user disable --now` den Dienst nicht
    /// abgemeldet, dann ist nichts entfernt worden; oder eine Datei, die
    /// `daemon install` angelegt hat (Unit, Verweis der Aktivierung, Kopie aus
    /// einem `AppImage`), ließ sich nicht entfernen, dann nennt der Befund jede,
    /// die stehen blieb. Ein halb entfernter Dienst wird gemeldet und nicht
    /// verschwiegen (HUM-077).
    DAEMON_014 => "daemon", "Uninstall incomplete", "#daemon_014",
        "`humanitl daemon uninstall` konnte den Dienst nicht abmelden oder eine Datei, die `daemon install` angelegt hat, nicht entfernen.",
        "`CopyCommand` mit dem genauen `systemctl`-Aufruf, der scheiterte, sonst `ls -ld` auf den Pfad, der stehen blieb.";
    // HUM-138: Verweigerte Versuche außerhalb von HTTP werden sichtbar.
    /// Die Sandbox meldet verweigerte `socket(2)`-Aufrufe nicht.
    ///
    /// Der Filter des Agenten legt einen verweigerten Aufruf dem Shim vor
    /// (`SECCOMP_RET_USER_NOTIF`), der ihn zählt und mit `EPERM` beantwortet.
    /// Verweigert der Kernel dafür den Zuhörer, etwa weil schon ein Filter
    /// weiter oben einen hat (`EBUSY`, eine Sandbox in einer Sandbox), lädt
    /// der Shim denselben Filter ohne Zuhörer. Verweigert wird dann genauso,
    /// nur sieht es niemand mehr. Der Befund sagt das, damit eine ruhige
    /// Anzeige nicht als „der Agent hat nichts versucht" gelesen wird. Die
    /// Nummer ist die dritte der freien 017 bis 019 (Nachtrag vom 2026-09-12
    /// in `backlog/sprint-3.md`).
    SANDBOX_019 => "sandbox", "Refused connection attempts are not reported", "#sandbox_019",
        "Der Kernel hat dem Filter des Agenten keinen Zuhörer gegeben; verweigert wird weiter mit `EPERM`, gezählt und gemeldet wird nichts.",
        "Kein Fix-Knopf: Der Text nennt den errno; `EBUSY` heißt, dass Humanitl selbst in einer Umgebung mit eigenem seccomp-Zuhörer läuft.";
    // HUM-069 und HUM-140: Modell-Endpunkt und Zugangsschlüssel im Formular.
    /// Die Konfiguration nennt einen Zugangsschlüssel (`llm.api_key_ref`), und
    /// der Speicher gibt ihn nicht heraus.
    ///
    /// Der Schlüsselbund hält keinen Eintrag unter dem Namen, das Werkzeug
    /// (`secret-tool`, unter macOS `security`) fehlt oder antwortet nicht in
    /// der Frist, der Verweis nennt den Schlüsselbund des anderen Systems,
    /// oder die Datei des Rückfalls
    /// fehlt, ist offen für andere oder gehört einem anderen Konto. Ein Start
    /// bricht dann ab, statt den Agenten ohne den Schlüssel loszuschicken, den
    /// der Mensch eingetragen hat; die Probe schickt dann keinen (HUM-140).
    LLM_009 => "llm", "Access key not available", "#llm_009",
        "`llm.api_key_ref` ist gesetzt, aber der Schlüsselbund oder die Datei unter `$XDG_DATA_HOME/humanitl/keys` liefert keinen Schlüssel dazu.",
        "`CopyCommand`: `humanitl llm key set` hinterlegt ihn neu, wenn der Speicher sagt, dass es ihn nicht gibt oder er nicht taugt; bei offenen Rechten der Datei ein `chmod 600`. Antwortet der Speicher mit einem anderen Fehler, keine.";
    /// Der Zugangsschlüssel liegt in einer Datei und nicht im Schlüsselbund.
    ///
    /// Der Secret Service hat nicht geantwortet (kein `secret-tool`, kein
    /// Sitzungsbus, ein Fehler oder die Frist), oder unter macOS hat
    /// `/usr/bin/security` den Schlüssel nicht genommen (gesperrter
    /// Schlüsselbund in einer Sitzung ohne Bildschirm, ein Schlüssel außerhalb
    /// von ASCII oder zu lang für `security -i`), also liegt der Schlüssel als
    /// Datei mit `0600` unter `$XDG_DATA_HOME/humanitl/keys`. Eine Warnung, kein
    /// Fehler: Der Schlüssel wirkt, nur schützt ihn auf dieser Maschine das
    /// Dateisystem und nicht der Schlüsselbund (HUM-140).
    CONFIG_019 => "config", "Access key not in the system keyring", "#config_019",
        "Beim Hinterlegen des Zugangsschlüssels antwortet der Schlüsselbund des Systems nicht (Secret Service, unter macOS das Keychain über `/usr/bin/security`), und der Schlüssel liegt im `0600`-Rückfall unter `$XDG_DATA_HOME/humanitl/keys`.",
        "`CopyCommand`: fehlt unter Linux `secret-tool`, bringt es `sudo apt-get install libsecret-tools`; ist es da und kein Schlüsselbund antwortet, `sudo apt-get install gnome-keyring`; unter macOS entsperrt `security unlock-keychain` den Schlüsselbund; danach `humanitl llm key set` erneut. Taugt der Schlüssel selbst nicht für `security`, gibt es keinen Vorschlag.";
    /// Der Zugangsschlüssel wurde nicht hinterlegt oder nicht entfernt.
    ///
    /// Der Schlüssel ist leer, länger als 4096 Bytes oder trägt Leerraum oder
    /// Steuerzeichen, oder weder der Schlüsselbund noch die Datei ließ sich
    /// schreiben, oder ein vorhandener Eintrag ließ sich nicht löschen. Die
    /// Konfiguration bleibt dann, wie sie war (HUM-140).
    CONFIG_020 => "config", "Access key not changed", "#config_020",
        "`LlmKey(Set)` oder `LlmKey(Clear)` bekommt einen Schlüssel, der keiner ist (leer, kürzer als 16 Zeichen, länger als 4096 Bytes, mit Leerraum), eine Anfrage ohne Operation, oder weder Schlüsselbund noch Datei lassen sich schreiben oder löschen.",
        "Bei einem zu kurzen Schlüssel `openssl rand -hex 24` zum Kopieren, für einen lokalen Server mit selbst gewähltem Schlüssel; sonst nennt der Text den Grund, und ein Schlüssel ohne Leerraum oder ein beschreibbares Datenverzeichnis behebt ihn.";
    // HUM-057: Ressourcen-Limits. Jede Grenze aus `limits.*`, die eine Anfrage
    // ablehnt, abschneidet oder einen Zuhörer überholt, sagt das mit einem
    // eigenen Code. Neue Einträge des Bereichs `limits` stehen am Ende dieser
    // Gruppe.
    /// Der Rumpf einer Anfrage liegt über `limits.hold_body_cap_bytes`.
    ///
    /// Zwei Fälle unter einem Code, getrennt über die Severity: **`Warning`**
    /// heißt geblockt (`BlockReason::BodyCap`, `413`), weil keine Regel mit
    /// `stream: true` die Anfrage trifft; **`Info`** heißt, eine solche Regel
    /// hat sie getroffen, und der Rumpf geht gestreamt hinaus, ohne Suche nach
    /// Geheimnissen und ohne Vorschau. Am Block hängt der Vorschlag einer
    /// Regel mit `action: ask` und `stream: true` für genau diese Anfrage
    /// (HUM-057). Unter `hold.hard_block_checksum_secrets` greift `stream: true`
    /// nie, und der `fix` zeigt auf das Cap.
    LIMIT_001 => "limits", "Request body over the size limit for a decision", "#limit_001",
        "Eine Anfrage ist größer als `limits.hold_body_cap_bytes`: angekündigt über `Content-Length` oder beim Puffern bemerkt.",
        "`AddRule` mit `action: ask` und `stream: true` für Host, Methode und Pfad der Anfrage; ohne wirksame Regel oder unter `hold.hard_block_checksum_secrets` (dort greift `stream: true` nie) `ChangeSetting` auf `limits.hold_body_cap_bytes`, doppelt so hoch, höchstens so hoch, wie die Prüfung annimmt; darüber kein Fix (HUM-507).";
    /// Die Warteschlange ist voll: `limits.hold_max_flows` gehaltene Flüsse
    /// oder `limits.hold_max_bytes` gehaltene Bytes. Die neue Anfrage wird mit
    /// `503` geblockt (`BlockReason::HoldMaxFlows` oder `HoldMemory`); keine
    /// wartende wird verdrängt. Der `why` nennt, wie viele Flüsse mit wie
    /// vielen Bytes gerade warten (HUM-057).
    LIMIT_002 => "limits", "Queue full", "#limit_002",
        "Eine neue Anfrage müsste auf eine Entscheidung warten, während die Warteschlange schon `limits.hold_max_flows` Flüsse oder `limits.hold_max_bytes` Bytes hält, oder ein Rumpf passt beim Puffern nicht mehr in `limits.hold_max_bytes`.",
        "Kein Fix-Knopf: Die Warteschlange abarbeiten. Eine höhere Grenze hilft nur, wenn die wartenden Anfragen wirklich gebraucht werden.";
    /// Das Entpacken eines Rumpfs für die Suche lief gegen
    /// `limits.max_decompress_ratio`: Aus wenigen gepackten Bytes wären mehr
    /// entpackte entstanden, als das Verhältnis erlaubt. Abgebrochen wird
    /// während des Entpackens, nicht danach; durchsucht ist nur der Anfang.
    /// Der `why` nennt das Verhältnis (HUM-057).
    LIMIT_003 => "limits", "Decompression ratio exceeded", "#limit_003",
        "Ein gepackter Rumpf hätte beim Entpacken mehr als `limits.max_decompress_ratio` mal so viele Bytes ergeben, wie er gepackt groß ist.",
        "Kein Fix: Ein solches Verhältnis ist das Merkmal einer Entpack-Bombe, und eine höhere Grenze wäre der falsche Rat.";
    /// Ein gestreamter Antwort-Rumpf des Ziels hat länger als
    /// `limits.body_timeout_secs` geschwiegen. Der Strom wird abgebrochen, der
    /// Client sieht eine abgeschnittene Antwort, und die Aufzeichnung vermerkt
    /// sie als gekürzt. Gemessen wird die Stille zwischen zwei Stücken, nie
    /// die Gesamtdauer (HUM-057, Spanne aus HUM-120).
    LIMIT_004 => "limits", "Response of the target went silent", "#limit_004",
        "Das Ziel hat nach den Antwort-Kopfzeilen länger als `limits.body_timeout_secs` kein Stück des Rumpfs mehr geschickt, oder bei einem gestreamten Upload kein Stück mehr angenommen (`limits.body_timeout_secs`) beziehungsweise nach dem ganzen Rumpf keine Kopfzeilen geschickt (`limits.header_timeout_secs`).",
        "`ChangeSetting` auf die Grenze, die ablief, mit dem doppelten Wert, höchstens der Obergrenze der Prüfung; steht sie schon dort, kein Fix (HUM-507).";
    /// Ein Client der Sandbox hat seinen Anfrage-Kopf nicht innerhalb von
    /// `limits.header_timeout_secs` vollständig geschickt. Die Verbindung wird
    /// geschlossen; ein Fluss entsteht nicht, weil es keinen Kopf gibt. Der
    /// Befund steht nur in der Protokollzeile des Hintergrunddienstes, nicht im
    /// Ereignisstrom: Ein Ereignis je stummer Verbindung wäre ein Hebel gegen
    /// die Oberfläche (HUM-057).
    LIMIT_005 => "limits", "Request head too late", "#limit_005",
        "Ein Client hat eine Verbindung geöffnet und den Kopf seiner Anfrage nicht innerhalb von `limits.header_timeout_secs` geschickt.",
        "Kein Fix-Knopf: `limits.header_timeout_secs` nur erhöhen, wenn ein Werkzeug auf einer langsamen Leitung wirklich so lange braucht.";
    /// Ein Abonnent des Ereignisstroms war langsamer als der Proxy und hat
    /// mehr als `limits.event_buffer` Ereignisse verpasst. Er bekommt
    /// `Lagged` und lädt mit `ListFlows` nach; der Proxy hat auf ihn nicht
    /// gewartet, keine Anfrage wurde verzögert. Nur `Info`, und nur in der
    /// Protokollzeile (HUM-057).
    LIMIT_006 => "limits", "Event buffer overflowed", "#limit_006",
        "Ein Abonnent des Ereignisstroms hat mehr als `limits.event_buffer` Ereignisse nicht abgeholt.",
        "Kein Fix: Die Oberfläche lädt über `ListFlows` nach.";

    /// Die Aufzeichnung schreibt wieder, nachdem sie mit `RECORDER_001` oder
    /// `RECORDER_003` als gestört gemeldet war. Nur `Info`: Er sagt den
    /// Clients, dass die Hinweise „wird nicht aufgezeichnet" fallen können,
    /// und erinnert daran, dass die Flows dazwischen in der History fehlen
    /// (HUM-250).
    RECORDER_005 => "recorder", "Recording works again", "#recorder_005",
        "Der Schreib-Thread hat nach einer gemeldeten Störung wieder eine Transaktion ohne Fehler geschrieben.",
        "Kein Fix: Was während der Störung geschah, fehlt in der History und wird nicht nachgetragen.";

    /// Zugangsdaten, die eine frühere Fassung in Kopfzeilen aufgezeichnet hat,
    /// ließen sich nicht ganz aus der Datei der Aufzeichnung entfernen. Die
    /// Aufzeichnung läuft weiter, der nächste Start versucht es wieder, und
    /// `humanitl doctor` zeigt es bis dahin (GitHub #312).
    RECORDER_006 => "recorder", "Old sign-in data may still be in the recording", "#recorder_006",
        "Der Hintergrunddienst konnte die Zugangsdaten, die eine frühere Fassung im Klartext aufgezeichnet hat, nicht ganz aus der Datei der Aufzeichnung entfernen, meist weil der Platz fehlt. Angezeigt werden sie nirgends.",
        "`CopyCommand` mit `humanitl daemon restart`, sobald im Datenverzeichnis wieder Platz frei ist.";

    /// Es ließ sich gar kein Ordnerdialog zeigen, auch nicht der eigene der
    /// App. Gebaut im Client, nicht im Hintergrunddienst: Nur die Oberfläche
    /// fragt nach dem Dialog. Kein Befund sind ein abgebrochener Dialog
    /// (HUM-282) und eine Arbeitsumgebung ohne Dialog, denn dann öffnet die
    /// App ihren eigenen (GitHub #319).
    UI_003 => "ui", "The folder dialog did not open", "#ui_003",
        "Die Wahl des Projektordners brach mit einem Fehler ab, der im Text steht. Eine Arbeitsumgebung ohne Ordnerdialog oder eine, die nicht antwortet, löst das nicht aus: Dann öffnet die App ihren eigenen Dialog.",
        "`CopyCommand` mit `humanitl run`, im Projektordner auszuführen.";

    /// Ein Auftrag an die gespeicherten Modellserver änderte nichts, oder
    /// `llm.active` nennt keinen Eintrag aus `llm.servers` (HUM-289).
    ///
    /// Als Fehler: ein Name, der keiner ist (1 bis 32 Zeichen `a-z`, `0-9`,
    /// `-`, `_`), ein Name, den es schon gibt oder nicht gibt, ein Server
    /// ohne lesbaren Endpunkt, das Entfernen des aktiven Servers, ohne einen
    /// Nachfolger zu nennen, solange es andere gibt, oder während eine
    /// Sitzung läuft, ein Schlüssel für einen Server, der sich beim Ablegen
    /// geändert hat oder dessen Verweis ein anderer trägt, und ein Wert des
    /// Formulars für einen Server, der nicht mehr aktiv ist. `config.toml`
    /// bleibt dann, wie sie war. Als Warnung beim Laden: kein gültiger
    /// aktiver Server (dann gelten weder Endpunkt noch Modelle noch
    /// Schlüssel), zwei Server mit demselben Verweis (dann wirkt er für
    /// keinen), oder Endpunkt und Verweis kommen nicht aus einem Eintrag,
    /// etwa ein Endpunkt aus der Umgebung (dann geht kein Schlüssel hinaus).
    /// Seit HUM-400 auch: `llm.server` aus einem Lauf, dem Projekt-Profil
    /// oder einem Profil nennt keinen gespeicherten Server. Beim Laden eine
    /// Warnung, ohne Endpunkt und Schlüssel; der Start einer Sitzung lehnt
    /// damit als Fehler ab, statt auf `llm.active` zurückzufallen.
    CONFIG_021 => "config", "Model servers not changed", "#config_021",
        "`LlmServers` oder `humanitl llm server` bekommt einen ungültigen, doppelten oder unbekannten Namen, einen Endpunkt, der keiner ist, oder soll den aktiven Server ohne Nachfolger oder während einer Session entfernen; `LlmKey` trifft einen Server, der sich beim Ablegen geändert hat oder dessen Verweis ein anderer trägt; `SetConfig` nennt einen Server, der nicht mehr aktiv ist; oder beim Laden gibt es keinen gültigen aktiven Server, einen geteilten Verweis oder einen Endpunkt, der nicht vom aktiven Server kommt; oder `llm.server` aus Session, Projekt oder Profil nennt einen Server, der nicht gespeichert ist, und die Session startet nicht (HUM-400).",
        "`CopyCommand`: `humanitl llm server ls` zeigt die Namen; beim Entfernen des aktiven Servers `--use NAME` mit dem Nachfolger; bei einem nicht gespeicherten `llm.server` `humanitl llm server add NAME URL`, oder den Schlüssel an der genannten Stelle entfernen.";

    // HUM-274: pi is a Node script.
    /// The agent command is a script whose `#!` line asks for Node.js
    /// (`#!/usr/bin/env node` or an absolute `node`), and the sandbox has no
    /// startable `node` where the script looks for it: not on the sandbox
    /// `PATH`, or not under a mount. `env` would end with exit 127 after the
    /// start, although the command itself is reachable. Blocking, like
    /// `AGENT_004`; undecidable lookups produce no finding (HUM-274).
    AGENT_006 => "agent", "Node.js missing in the sandbox", "#agent_006",
        "The command resolves to a script that starts Node.js through its `#!` line, and the sandbox finds no executable `node` on its `PATH` (or at the absolute path the line names). The finding names the script, the sandbox `PATH` and where a `node` lies on the host, if anywhere. The same code says that an agent installed in isolation from an npm package has no Node.js to run on (GitHub #307).",
        "No fix when a mounted `node` is only missing from the path: the sentence names the `PATH` line for `[sandbox.env]` in `config.toml`, since `humanitl config set` writes no entry of that table (HUM-507); `CopyCommand` that installs the host's `node` under `/usr/local/bin` when it is not mounted, the installer of pi when the `#!` line names an absolute `node` outside the mounts, otherwise `OpenUrl` to the Node.js download page. For a copy installed in isolation, `OpenUrl` to that page as well; the sentence names the version its package needs (GitHub #307).";

    // HUM-309: pi's web extension.
    /// `agents.pi.options.web_access = "on"` (before GitHub #199
    /// `agent.pi.web_access`), and the sandbox finds no package
    /// `pi-web-access` where a global npm install puts it (next to pi, under
    /// `/usr/local/lib/node_modules` or `/usr/lib/node_modules`). A warning:
    /// pi starts without the web tools. With `auto` a missing package says
    /// nothing; undecidable lookups produce no finding (HUM-309).
    AGENT_007 => "agent", "pi web extension not installed", "#agent_007",
        "`agents.pi.options.web_access` is `on`, and no directory the sandbox reaches holds the package `pi-web-access`. pi starts without `web_search` and `fetch_content`.",
        "`CopyCommand` with `sudo npm install -g --ignore-scripts pi-web-access`, which puts the package under `/usr/local`, where the sandbox sees it read-only.";

    // HUM-350: the disposable sandbox.
    /// `sandbox.mode = "disposable"` cannot start as asked: bubblewrap is
    /// older than 0.11 (no `--overlay`), the runtime directory is not a
    /// tmpfs, so the upper layer would not live in RAM, the project folder is
    /// mounted read-only (`sandbox.work_mode = "ro"` or the profile), or the
    /// changes of an earlier disposable run still wait for apply or discard.
    /// Blocking: the start would otherwise write to the project folder, which
    /// is exactly what the mode promises not to do (HUM-350).
    SANDBOX_030 => "sandbox", "Working copy not possible", "#sandbox_030",
        "The start asked for a working copy, and one of its conditions is missing: bubblewrap 0.11 or newer, a runtime directory on tmpfs, a writable view of the project folder, or no changes of an earlier session with a working copy still pending. On macOS the project must be clonable: an APFS volume shared with the runtime directory and every file readable. A container-engine backend has no working copy at all: the engine resolves the project path itself, so its lower layer cannot be tied to the checked folder.",
        "`CopyCommand` with the install command for a newer bubblewrap, `ChangeSetting` on `sandbox.work_mode` = `rw`, `SetEnv` for `XDG_RUNTIME_DIR` = `/run/user/<uid>`, `CopyCommand` with `humanitl sandbox changes` for pending changes, on macOS `ChangeSetting` on `sandbox.mode` = `direct`, or under a container-engine backend `ChangeSetting` on `sandbox.backend` to a backend that has one.";
    /// A change of a disposable run was not written to the project folder:
    /// the user changed the file since the start (conflict), the change is a
    /// symbolic link that leaves the project, a device, FIFO or socket, a
    /// path whose parent in the project became a symbolic link, or writing
    /// failed. Nothing of the selection is written when a check fails before
    /// the first write; the upper layer stays for another attempt (HUM-350).
    SANDBOX_031 => "sandbox", "Change from a working copy not applied", "#sandbox_031",
        "Applying the changes of a session with a working copy stopped at a path: the project file changed since the start, the change is not something Humanitl writes to the host (a symbolic link out of the project, a device, FIFO or socket), a parent in the project is a symbolic link now, there are no pending changes, or the write failed.",
        "`CopyCommand` with `humanitl sandbox apply --overwrite` after a look at the conflicting file, `CopyCommand` with `humanitl sandbox apply` and a smaller selection, or `CopyCommand` with `humanitl sandbox discard`.";
    /// The upper layer of a disposable run grew over its cap and the
    /// sandbox was stopped. What the agent wrote before stays in the layer
    /// and can be inspected, applied or discarded (HUM-350).
    SANDBOX_032 => "sandbox", "Working copy full", "#sandbox_032",
        "The changes of a session with a working copy grew over the cap of the upper layer in RAM (bytes or entries), and the background service stopped the sandbox so the agent cannot fill the memory.",
        "No fix for the session; the changes so far wait under `humanitl sandbox changes`. A task that needs more space runs without `--disposable`.";
    // HUM-357: the disposable sandbox as the default.
    /// `sandbox.mode` is `auto` (the default) and the system cannot run a
    /// disposable sandbox: bubblewrap older than 0.11, a runtime directory
    /// off tmpfs, or a project folder mounted read-only. The run starts in
    /// direct mode, as before HUM-350; the sentence names the cause. A
    /// warning, not a refusal: only an explicit `sandbox.mode =
    /// "disposable"` refuses (`SANDBOX_030`). On macOS for a read-only project
    /// or a failed clone (HUM-357, HUM-374).
    SANDBOX_033 => "sandbox", "Working copy not available, writing directly", "#sandbox_033",
        "The default `sandbox.mode = \"auto\"` asks for a working copy where the system allows one, and this system does not: bubblewrap is older than 0.11, the runtime directory is not on tmpfs, the project folder is mounted read-only, or on macOS the project cannot be cloned. This session writes to the project folder directly.",
        "The fix of the cause (install command for a newer bubblewrap, `SetEnv` for `XDG_RUNTIME_DIR`, `ChangeSetting` on `sandbox.work_mode` = `rw`, `ChangeSetting` on `sandbox.backend` to a backend with a working copy under a container-engine backend), or `sandbox.mode = \"direct\"` to choose direct mode and silence this notice.";
    // HUM-382: updates from inside the app.
    /// The background service could not learn the latest release: GitHub did not answer,
    /// answered with an error status, redirected somewhere it may not go, or
    /// sent something that is not a release with an update manifest.
    UPDATE_001 => "update", "Update check failed", "#update_001",
        "Asking `api.github.com` for the latest release, or fetching its manifest and signature from `github.com`, failed: no answer, an error status, a redirect outside GitHub, a body over its cap, or a release without `update-macos.json` and `update-macos.json.sig`.",
        "`OpenUrl` on the releases page, where the newest version can be downloaded by hand; the check repeats on its own the next day.";
    /// The update manifest was refused before anything was downloaded: the
    /// signature is missing or does not match the key built into Humanitl,
    /// or the signed text is not a manifest this background service accepts (HUM-382).
    UPDATE_002 => "update", "Update manifest refused", "#update_002",
        "The manifest of the latest release carries no valid Ed25519 signature of the Humanitl release key, cannot be read, names a version that is not newer than this one or differs from the release tag, names a download outside `https://github.com/nurkert/Humanitl/releases/download/`, or needs a newer macOS than this Mac runs.",
        "No automatic fix: nothing is installed. `OpenUrl` on the releases page; a refused signature is worth a report, because only a release built by the project's pipeline carries one.";
    /// The download did not match the signed manifest, or the app inside it
    /// failed its checks: size, SHA-256, code signature, entitlement or
    /// bundle version (HUM-382).
    UPDATE_003 => "update", "Downloaded update refused", "#update_003",
        "The zip that was downloaded is larger or smaller than the manifest says, its SHA-256 differs, it does not unpack to `Humanitl/Humanitl.app`, the app fails `codesign --verify --deep --strict`, lacks the entitlement `com.apple.security.files.user-selected.read-only`, or its version is not the one the manifest names.",
        "No automatic fix: the download is deleted and the installed app stays as it was. Try again later, or `OpenUrl` on the releases page for the manual download.";
    /// This installation cannot replace itself: not macOS, not running from
    /// an app bundle, a bundle on a disk image or in App Translocation, or a
    /// folder this user may not write (HUM-382).
    UPDATE_004 => "update", "Update cannot be installed here", "#update_004",
        "`Apply` was asked on Linux, where the package manager installs updates, or the background service does not run from a `Humanitl.app`, runs from a disk image under `/Volumes` or from App Translocation, or may not write the folder that holds the app.",
        "Under Linux `CopyCommand` with the upgrade command of the package manager (apt, dnf, AUR); on macOS `OpenUrl` on the releases page, or move Humanitl.app to /Applications first.";
    /// Replacing the app bundle failed; the previous app was put back
    /// (HUM-382).
    UPDATE_005 => "update", "Update could not be installed", "#update_005",
        "Unpacking the zip or moving the new app into place failed after all checks passed, for example on a full disk or a folder that changed meanwhile. The previous app was restored under its old name; if even that failed, the sentence names where it lies.",
        "No automatic fix; the sentence names the step and the path. Try again, or `OpenUrl` on the releases page for the manual download.";
    /// Eine `Intercept`-Anfrage nennt keine Operation (HUM-407). Sie ändert
    /// nichts; die Pause bleibt, wie sie war.
    IPC_007 => "ipc", "Pause request without an operation", "#ipc_007",
        "Eine `Intercept`-Anfrage nennt weder `status` noch `pause` noch `resume`; meist ein Client, der älter oder neuer ist als der Hintergrunddienst.",
        "`CopyCommand` mit `humanitl intercept status`, das den Stand liest; sonst ohne Fix.";
    /// Das Projekt-Profil wählt mit `llm.server` einen gespeicherten Server,
    /// der nicht der Standard (`llm.active`) ist, und für diesen
    /// Projektordner ist diese Wahl noch nicht bestätigt (HUM-405). Die
    /// Datei liegt im Projektordner, den der Agent beschreiben kann; ein
    /// Start lehnt deshalb ab, bis die Wahl einmal bestätigt ist. Gemerkt
    /// wird die Bestätigung je Projektordner und Servername im
    /// Datenverzeichnis des Hintergrunddienstes, nie im Projekt.
    CONFIG_022 => "config", "Server of the project not confirmed", "#config_022",
        "`.humanitl/profile.toml` im Projektordner nennt mit `llm.server` einen gespeicherten Server, der nicht der Standard ist, und für diesen Ordner und diesen Server liegt keine Bestätigung vor. Die Session startet nicht; kein Endpunkt bekommt einen Schlüssel.",
        "`CopyCommand` mit `humanitl llm server confirm NAME --project ORDNER`; die App fragt beim Start einmal nach. Wer den Server nicht will, entfernt `llm.server` aus `.humanitl/profile.toml`.";
    // HUM-431: the choice of the sandbox backend and its isolation floor.
    /// `sandbox.backend` names a backend that this build or this system does
    /// not have, for example `seatbelt` outside macOS. Blocking, and never a
    /// silent fallback to another backend (HUM-431).
    SANDBOX_034 => "sandbox", "Selected sandbox backend not available", "#sandbox_034",
        "`sandbox.backend` (from `config.toml`, a profile, the environment or the start of a session) names a backend this build or this system cannot run, for example `seatbelt` on Linux. The start stops; it never takes another backend instead.",
        "`ChangeSetting` on `sandbox.backend` = `auto`, the backend of this system.";
    /// The chosen backend isolates less than `sandbox.min_isolation` asks
    /// for (`policy` < `namespaces` < `kernel`). The floor is the strictest
    /// value of all layers, so a project profile may have raised it; the
    /// start refuses instead of picking another backend (HUM-431).
    SANDBOX_035 => "sandbox", "Sandbox backend below the isolation floor", "#sandbox_035",
        "The backend chosen by `sandbox.backend` isolates at a lower level than `sandbox.min_isolation` demands. The floor is the strictest value of all layers; the profile from the repository may raise it but never lower it.",
        "`CopyCommand` with `humanitl config get --origin sandbox.min_isolation`, which names the layer that set the floor. Lowering it there, or choosing a backend that reaches it, is the person's decision; there is no button for it.";
    /// The sandbox profile names a backend other than `auto` in its
    /// `[sandbox]` table, and `sandbox.backend` chose another one. The
    /// profile states a requirement, not a second choice (HUM-431).
    SANDBOX_036 => "sandbox", "Sandbox profile requires another backend", "#sandbox_036",
        "The sandbox profile requires the backend it names under `[sandbox] backend`, and the configuration chose a different one. The start stops; the profile does not override the choice, and the choice does not override the profile.",
        "`ChangeSetting` on `sandbox.backend` with the backend of the profile when that one is admitted; otherwise choose a sandbox profile without a fixed backend (`sandbox.profile`).";
    /// `sandbox.backend` names a level that is not admitted yet. Since HUM-449
    /// every level of this build is admitted; the code stays for the next
    /// backend, until its escape suite is green in CI. Every start path
    /// refuses such a level; only the escape suite and tests start it, through
    /// code (HUM-431).
    SANDBOX_048 => "sandbox", "Sandbox backend not admitted yet", "#sandbox_048",
        "`sandbox.backend` names an isolation level that is not admitted yet. A backend becomes selectable only after its mount check and the escape suite against it are green in CI; until then every start refuses it, whether it comes from `config.toml`, the environment, a profile or the start of a session.",
        "`ChangeSetting` on `sandbox.backend` = `auto`, the admitted backend of this system.";
    // HUM-433, HUM-444: what an earlier session left outside its processes.
    /// A sandbox of the isolation level "Own kernel" from an earlier session
    /// was still there: removed, or not removable. A warning.
    SANDBOX_041 => "sandbox", "Sandbox of an earlier session found", "#sandbox_041",
        "A sandbox of the isolation level \"Own kernel\" outlived its session, for example after a crash of the background service: its unit still ran or its runtime directory was still there. The background service removes what is left when it starts; the sentence says whether that worked.",
        "None when it was removed; otherwise `CopyCommand` with the command that removes it by hand.";
    // HUM-436: the probe start of `humanitl doctor --probe`.
    /// The probe start of a sandbox backend failed: `humanitl doctor --probe`
    /// started an empty sandbox with the shim and `true` as its command, and
    /// the start did not succeed or one of the guarantees from the five
    /// `CHECK` lines did not hold. The `why` carries the code and the sentence
    /// of the inner finding (HUM-436).
    DOCTOR_014 => "doctor", "Probe start failed", "#doctor_014",
        "`humanitl doctor --probe` started an empty sandbox with the shim and `true` under an admitted backend, and either the start failed or one of the three guarantees from the shim's five `CHECK` lines did not hold. A real session under this backend would be refused the same way.",
        "The fix of the inner finding when it has one (an install command, a setting); otherwise `OpenUrl` on this page.";
    // HUM-437: the mount table and the checked folders, under every backend.
    /// A mounted folder is not the one the launcher checked: inside the
    /// sandbox its device and inode differ from the pair the launcher saw
    /// when it opened the source (HUM-437). The shim refuses the start.
    SANDBOX_042 => "sandbox", "Mounted folder is not the checked one", "#sandbox_042",
        "Inside the sandbox, the project folder, an entry of `mounts.ro`, `mounts.extra_ro`, `mounts.extra_rw` or the agent program has another device and inode than the one the launcher opened and checked. The folder was swapped between the check and the mount, for example renamed and replaced. The agent did not start; the sentence names the path, the expected and the found pair.",
        "`EditSetting` on `sandbox.work_dir`, the folder choice: check who replaced the named path since the plan, and start the session again once the folder is the one you chose. A folder that keeps changing (a mount point that is mounted while the session starts) cannot be a mount source.";
    /// The mount table inside the sandbox differs from the plan: a mount is
    /// missing, extra, stacked onto a planned one, or of another type,
    /// source or option (HUM-437). The shim refuses the start.
    SANDBOX_049 => "sandbox", "Mount table differs from the plan", "#sandbox_049",
        "The shim compared the mounts inside the sandbox with the table the launcher planned, entry by entry with type, source, read-only and the flags `nosuid`, `nodev` and `noexec`, and found a difference: an extra mount, a missing one, or a second mount stacked onto a planned one. The agent did not start; the sentence names the missing and the extra entries.",
        "The sentence names each extra mount point. Another backend does not help: the sandbox takes such a mount from the mount namespace it starts in. When the mount is the cover that `ProtectKernelModules` in the service unit of the background service of Humanitl 0.4.0 lays over `/usr/lib/modules` (the background service runs as a service and sees a mode `000` directory there, HUM-529): with the package, update it and run `systemctl --user daemon-reload && systemctl --user restart humanitld.service` (`CopyCommand`); without the package (archive, AppImage), `InstallService` (`humanitl daemon install`). Otherwise `OpenUrl` to this entry; find what mounts at the named point and report the sentence.";
    // HUM-434: programs outside the hardened user unit of the background service.
    /// The isolation level "Own kernel" runs each session as a transient
    /// unit of the user's service manager (`systemd-run --user`), outside
    /// the hardened unit of the background service, and that manager does
    /// not answer, is older than systemd 254, or `systemd-run` or
    /// `systemctl` is missing (HUM-434).
    SANDBOX_050 => "sandbox", "User service manager unreachable", "#sandbox_050",
        "The isolation level \"Own kernel\" starts the micro VM as a transient unit of the user's service manager instead of loosening the hardening of the background service. That manager did not answer, is older than systemd 254, or `systemd-run` or `systemctl` is missing. The start stops and never takes another backend.",
        "`CopyCommand` with `systemctl --user status`, which shows whether the user's service manager runs and answers.";
    // HUM-464: the kernel level as its own VM backend (ADR-0021).
    /// A setting is about to be set to a value that an earlier version
    /// accepted and that is gone: `sandbox.backend = "podman"` (GitHub #297).
    /// Setting it is refused; a value an earlier version already saved still
    /// loads, and the start refuses it with `SANDBOX_057`.
    CONFIG_023 => "config", "Setting value retired", "#config_023",
        "`humanitl config set` or the settings tried to store `podman` in `sandbox.backend`. That isolation level was removed: it shared the kernel of this computer like bubblewrap and added a choice without a stronger boundary. Nothing was written.",
        "`ChangeSetting` on `sandbox.backend` with the backend of this system by name, or the one of the isolation level \"Own kernel\" when `sandbox.min_isolation` is `kernel`; `CopyCommand` with `humanitl sandbox backends` where this system has none that meets it.";
    /// A prerequisite of the kernel level is missing on this host: `/dev/kvm`
    /// not readable and writable, a program of the VM backend or one of its
    /// capabilities (read from the program's help, not from a version
    /// number), bubblewrap without `--bind-fd`, an unreadable kernel image or
    /// a missing module directory (HUM-464).
    SANDBOX_045 => "sandbox", "Own kernel: prerequisite missing", "#sandbox_045",
        "The isolation level \"Own kernel\" starts a micro VM with a guest kernel of its own and needs on this host: `/dev/kvm` readable and writable for this user, the machine emulator with the machine type and vsock device it uses, the file system server of the guest with `--readonly`, `--fd` and `--cache`, the vsock device with `--uds-path` and `--groups`, bubblewrap with `--bind-fd` and `--size`, a readable kernel image with virtiofs built in (`CONFIG_VIRTIO_FS=y` in the configuration beside the image, `config-<release>` beside `vmlinuz-<release>`) and the module directory of that kernel. The background service must also be able to inspect the processes of a session before it starts; under the installed service unit it cannot yet, and the sentence says so (#309). The sentence begins with everything that is missing and what to do, the reasons follow after \"Details\", and `humanitl doctor` has one line per prerequisite with its reason. Nothing starts. A refused start also names what to change to start at a lower level, and where, or that only the company can allow one, and `humanitl doctor` does the same while the settings ask for this level.",
        "One `CopyCommand` that installs every missing package and runs the other commands needed, such as the one that adds this user to the group `kvm`; a restart that is needed as well is named in the sentence, never part of the command. It appears only when this distribution has every package in a version that works: the vsock device is in Debian from 14 on, in Ubuntu from 26.10 on and in Fedora, not in Debian 13, Arch or openSUSE. Where one is missing there, the sentence says that this level cannot be used on this version of the system, and there is no command; on a distribution Humanitl does not know, the sentence says so and names the packages. A program the settings name gets no install command either. Or, for a configured kernel image that is not there, `ChangeSetting` that removes `sandbox.qemu.kernel` (`-`, the running kernel's); where only the person knows the right path, the sentence names the setting and there is no fix (HUM-507). When the running kernel's image or modules are gone while those of another kernel are installed, an upgrade removed its package: `CopyCommand` with `systemctl reboot` into an installed kernel, since installing the package again changes nothing. When the module directory is hidden from the background service (its service unit of Humanitl 0.4.0 set `ProtectKernelModules`, HUM-529): with the package, update it and run `systemctl --user daemon-reload && systemctl --user restart humanitld.service` (`CopyCommand`); without the package (archive, AppImage), `InstallService` (`humanitl daemon install`).";
    /// The door of the kernel level could not be set up: the vsock device of
    /// the session or the one listener the background service opens behind it is missing
    /// (HUM-464, built by HUM-444).
    SANDBOX_046 => "sandbox", "Own kernel: door not set up", "#sandbox_046",
        "The only way out of the micro VM is one vsock port that the background service forwards to the proxy socket of the session. The vsock device process of the session did not come up, or the background service could not open its one listener behind it. The session does not start.",
        "No automatic fix; the sentence names the step that failed. `humanitl doctor` checks the prerequisites of the isolation level \"Own kernel\".";
    /// The host-side check of the virtual machine monitor failed: a process
    /// of the session sees more than `lo`, the monitor holds a descriptor or
    /// a socket that the plan does not explain (HUM-464, built by HUM-444).
    SANDBOX_047 => "sandbox", "Host check of the virtual machine failed", "#sandbox_047",
        "After the start the background service checks the processes of the session from the host: each sees only `lo`, the monitor holds only the descriptors of the plan, and the runtime directory of the session holds only the declared sockets. One of these did not hold; the session was stopped.",
        "No automatic fix; the sentence names what was found. `ChangeSetting` on `sandbox.backend` = `auto` and report the sentence.";
    /// The probe start of `humanitl doctor --probe` under the kernel level
    /// failed: the micro VM did not start, ended without a report, or a
    /// guarantee from the guest or from the host check did not hold
    /// (HUM-444).
    DOCTOR_015 => "doctor", "Probe start of the isolation level \"Own kernel\" failed", "#doctor_015",
        "`humanitl doctor --probe` started an empty session at the isolation level \"Own kernel\" with the shim as init of the guest and `true` as the command, and either the micro VM did not start, it ended without the shim's report, or one of the three guarantees did not hold, from the guest's `CHECK` lines or from the host check of the VM monitor. A real session under this level would be refused the same way.",
        "The fix of the inner finding when it has one (a package, a setting of the isolation level \"Own kernel\"); otherwise `OpenUrl` on this page.";
    // HUM-466: writable places of the guest.
    /// The sandbox profile names a writable extension (`mounts.extra_rw`),
    /// and the kernel level has no way to make it writable in the guest: the
    /// project at `/work` is the one folder of the host the guest may change.
    /// Refused before anything starts, never mounted read-only in silence
    /// (HUM-466).
    SANDBOX_051 => "sandbox", "Writable extension not possible at the isolation level \"Own kernel\"", "#sandbox_051",
        "The sandbox profile lists folders under `mounts.extra_rw`, and the backend is the isolation level \"Own kernel\". Its guest gets the folders of the host through a read-only share of the root and one writable share for the project at `/work`; a writable extension would be another writable way to the host that nothing reviews. The start stops instead of mounting the folder read-only without saying so.",
        "`ChangeSetting` on `sandbox.backend` = `auto` for a session that needs the folder writable; otherwise move the entry from `mounts.extra_rw` to `mounts.extra_ro` in the sandbox profile, or put the folder into the project.";
    // HUM-485: memory and task limits of the kernel level's unit.
    /// The unit of a kernel-level session runs with `MemoryMax`,
    /// `MemorySwapMax` and `TasksMax`, and the user's service manager does not
    /// have the cgroup v2 controllers `memory` and `pids`, so systemd would
    /// drop the limits without a word. Refused before the unit starts, and
    /// by the host check when the running unit's cgroup lacks the planned
    /// limits (HUM-485).
    SANDBOX_052 => "sandbox", "Own kernel: limits cannot be enforced", "#sandbox_052",
        "The unit of a kernel-level session binds at most a fixed amount of memory and a fixed number of processes and threads (`MemoryMax`, `MemorySwapMax`, `TasksMax`), and the cgroup v2 controllers `memory` and `pids` are not delegated to the user's service manager, its cgroup cannot be read, or the running unit's cgroup does not carry the planned `memory.max`, `memory.swap.max` and `pids.max` (a slice in between withholds a controller). systemd would ignore the limits without saying so; a session without its limits does not start, and the agent never runs.",
        "`CopyCommand` with the systemd drop-in that delegates `cpu`, `cpuset`, `io`, `memory` and `pids` to user sessions, then a new login.";
    // HUM-511: the decision proxy of the user behind Humanitl (ADR-0022).
    /// The background service could not reach the decision proxy named in `egress.proxy`:
    /// the TCP connection failed or timed out. Nothing left directly
    /// instead; the agent gets `502` (HUM-511).
    PROXY_012 => "proxy", "Decision proxy unreachable", "#proxy_012",
        "`egress.proxy` is set, so every allowed request of the agent leaves through that proxy, and the background service could not open a connection to it within `limits.connect_timeout_secs`. The request did not go out directly instead; the agent got `502`.",
        "`CopyCommand` with `humanitl egress check` once the proxy runs; otherwise set `egress.proxy` to the address it listens on (`humanitl config set egress.proxy URL`), or remove it with `-` to leave without it.";
    /// The decision proxy answered the `CONNECT` for a target with a status
    /// other than `200` (and other than `407`), or with something that is
    /// no HTTP answer (HUM-511).
    PROXY_013 => "proxy", "Decision proxy refused the tunnel", "#proxy_013",
        "Humanitl asked the decision proxy for a tunnel to the target with `CONNECT`, and the proxy answered with another status than `200`, or not with HTTP at all. The sentence names the status; the agent got `502`.",
        "No automatic fix; the sentence names the target and the status. `humanitl egress check` repeats the question.";
    /// The decision proxy demands credentials: `407` on a `CONNECT` or on a
    /// plain `http` request (HUM-511).
    PROXY_014 => "proxy", "Decision proxy wants credentials", "#proxy_014",
        "The decision proxy answered `407 Proxy Authentication Required`. Either `egress.proxy_auth_ref` is empty, or the credentials it names are not the ones the proxy expects. The agent got `502`; it never sees the `407`.",
        "`CopyCommand` with `humanitl egress auth set`, which stores `USER:PASSWORD` in the keyring and sets `egress.proxy_auth_ref`.";
    /// The certificate presented through the decision proxy is not signed by
    /// the CA in `egress.proxy_ca` (nor by the anchors of
    /// `tls.trust_system_store`) (HUM-511).
    PROXY_015 => "proxy", "Certificate does not match the decision proxy CA", "#proxy_015",
        "Through the tunnel of the decision proxy, Humanitl speaks TLS with the name of the target and checks the certificate against the CA in `egress.proxy_ca` and the usual anchors. The certificate came from neither: `egress.proxy_ca` is empty or names another CA than the one the proxy signs with. That CA is trusted only on this way, never on a direct connection.",
        "`EditSetting` on `egress.proxy_ca`: the app opens the field, the command line prints `humanitl config set egress.proxy_ca <value>`; the sentence names the PEM file to put there, for mitmproxy the absolute path of `~/.mitmproxy/mitmproxy-ca-cert.pem` (HUM-507).";
    /// Behind a decision proxy Humanitl refuses names that are local by
    /// definition before any resolution and before the proxy sees them,
    /// with either value of `egress.proxy_resolve` (HUM-511, ADR-0022).
    PROXY_016 => "proxy", "Local name refused before the decision proxy", "#proxy_016",
        "Behind a decision proxy, names that are local by definition (`localhost`, `*.localhost`, `*.local`, `*.internal`, `*.home.arpa`, a name without a dot such as `metadata`) mean the machine where they are resolved or connected to: its own services, its network or the metadata service of a cloud. Humanitl refuses them before any resolution and before forwarding, with either value of `egress.proxy_resolve`, as it refuses private address literals (`PROXY_008`). The agent got `502`.",
        "`AddRule` with `allow_private` for exactly this host, if the agent should reach it.";
    /// The settings of the decision proxy cannot be used: the CA file in
    /// `egress.proxy_ca` is unreadable or holds no certificate, or the
    /// credentials named in `egress.proxy_auth_ref` are not available. Every
    /// request of the agent fails with this finding instead of leaving
    /// without the CA or the credentials (HUM-511).
    PROXY_017 => "proxy", "Decision proxy settings unusable", "#proxy_017",
        "`egress.proxy` is set, and a setting it needs cannot be used: `egress.proxy_ca` cannot be read or holds no certificate, or the keyring does not hand out the credentials `egress.proxy_auth_ref` names. The background service read them at its start; every allowed request fails with this finding and nothing leaves directly.",
        "`EditSetting` on the named key (on `egress.proxy` when there is no decision proxy to check): the app opens the field, the command line prints `humanitl egress auth set` or `humanitl config set KEY <value>` (HUM-507); then restart the background service (`humanitl daemon restart`).";
    /// The TLS handshake through the decision proxy's tunnel failed for
    /// another reason than an unknown CA (a certificate for another name, a
    /// broken handshake) or did not finish in time (HUM-511).
    PROXY_018 => "proxy", "TLS through the decision proxy failed", "#proxy_018",
        "Through the tunnel of the decision proxy, Humanitl speaks TLS with the name of the target. The handshake failed for another reason than an unknown CA, such as a certificate that names another host, or it did not finish within `limits.header_timeout_secs`. The sentence names the proxy, the target and the reason; the agent got `502`.",
        "`CopyCommand` with `humanitl egress check`, and check that the proxy terminates TLS for this host with a certificate for its name.";
    /// Through the decision proxy, the head of the answer did not arrive
    /// within `egress.proxy_response_timeout_secs` (HUM-511).
    PROXY_019 => "proxy", "Decision proxy answered too late", "#proxy_019",
        "The request went through the decision proxy, and the head of its answer did not arrive within `egress.proxy_response_timeout_secs`, also after a streamed upload. A person deciding at the proxy may need longer. The agent got `502`.",
        "`ChangeSetting` on `egress.proxy_response_timeout_secs` with a longer wait.";

    // HUM-516: inference at a provider outside this machine.
    /// The model endpoint of the agent lies outside this machine and its
    /// network: not on the loopback, not a private address, not a name under
    /// `.local`, `.lan`, `.home.arpa` or `.internal`, and not a server of
    /// `llm.servers` marked `local = true`. A notice, never blocking: what
    /// the agent reads goes to the provider as part of its requests to the
    /// model; Humanitl isolates the system and holds every other connection
    /// that no rule allows, and the inference itself is deliberately allowed
    /// (HUM-516).
    LLM_010 => "llm", "Inference goes to a provider outside this machine", "#llm_010",
        "The agent's model endpoint is a provider outside this machine, for example `api.anthropic.com`. Prompts, the files the agent reads and the output of its tools go to that provider as part of its requests to the model. Humanitl isolates the system and holds every other connection that no rule allows; the inference itself is deliberately allowed. The first start with a combination of agent and provider asks for a confirmation, kept by the background service. In `humanitl doctor` it is a warning for a model server outside this machine (`llm.endpoint`) and a notice for the agent's own provider without `llm.endpoint` (GitHub #265).",
        "No fix needed; to keep inference on this machine or in your network, set `llm.endpoint` to a local server, or mark a saved server of your own network with `llm.servers.NAME.local = true`.";
    /// A start whose agent sends its inference to a provider outside this
    /// machine, for a combination of agent and provider nobody confirmed,
    /// and the start request carries neither the confirmation nor the word
    /// that the client showed the notice (HUM-516). The background service decides this
    /// from the fully resolved configuration of the start, flags included,
    /// so a client that skips the notice fails visibly instead of starting.
    LLM_011 => "llm", "Cloud inference not confirmed", "#llm_011",
        "The agent of this start would send its inference to a provider outside this machine (`LLM_010`), this combination of agent and provider was never confirmed, and the start request neither confirms it (`Start.acknowledge_cloud_inference`) nor says that the notice was shown (`Start.cloud_notice_shown`). Nothing started.",
        "`CopyCommand` with `humanitl run --yes`, which confirms and starts; in the app the start asks once. A client of its own shows the notice and sets one of the two fields.";

    // HUM-518: the agent depot (ADR-0023). AGENT_011 is registered by
    // HUM-519 (at the end of the list); AGENT_012, AGENT_014 and AGENT_016
    // belong to HUM-520.
    /// The agent's source is `depot` (by `agents.source`, `agents.<id>.source`
    /// or a company lock), and the depot of this agent holds no installed
    /// version: no `current` link, or one whose version directory or
    /// `manifest.json` is missing. Blocking: the start never falls back to a
    /// program of the host (HUM-518).
    AGENT_008 => "agent", "Agent not installed in isolation", "#agent_008",
        "The source of this agent is the copy installed in isolation, and the isolated installation holds no installed version of it: there is no `current` link, or the version it names has no directory or no `manifest.json`. A session never falls back to a program on the host. In `humanitl doctor` it fails only for a chosen agent: the default agent, the last used one and the agents with their own `agents.<id>.source`, and every agent where the last used one cannot be read; for every other agent it is a notice (GitHub #265).",
        "`CopyCommand` with `humanitl agents install <id>` (HUM-519); or, without a company lock, `CopyCommand` with `humanitl agents source <id> host`.";
    /// The depot holds the agent but no login for it: `credentials/` holds no
    /// credential file. A warning, the agent asks for a login itself; the
    /// login run of HUM-520 stores one for every session (HUM-518).
    AGENT_009 => "agent", "Agent installed in isolation not logged in", "#agent_009",
        "The isolated installation of this agent holds an installed version and no stored login. The agent starts and asks for a login itself; a login made in a session goes back into the isolated installation only through the guard of the write-back, and only where the adapter declares the format of its credential file. `humanitl agents login <id>` logs in once for every session. In `humanitl doctor` it is a warning only for a chosen agent (the default agent, the last used one and the agents with their own `agents.<id>.source`) and a notice for every other (GitHub #265).",
        "`CopyCommand` with `humanitl agents login <id>` (HUM-520).";
    /// The source of the agent is fixed to `depot` by a company policy, and
    /// something asked for `host`: a start with a program of the host, or a
    /// write of `agents.source` or `agents.<id>.source` with `host`, through
    /// `humanitl agents source`, `humanitl config set`, the settings of the
    /// app or `ChangeSetting`. The `why` names the policy as the source; there
    /// is deliberately no fix that goes around it (HUM-518). The same code
    /// refuses a write of any key a company policy fixes to one value, through
    /// `SetConfig` or `humanitl config set` (HUM-534).
    AGENT_010 => "agent", "Agent source fixed by your company", "#agent_010",
        "A company lock fixes the source of this agent to the isolated installation. Starting the program on this computer and setting its source back to `host` (on this computer) are refused, on every way: a start, `humanitl agents source`, `humanitl config set`, the settings of the app and `ChangeSetting`. A lock may only name the isolated installation; one that names the source on this computer is refused itself. The same code refuses a write of any other setting a company lock fixes to one value, through `SetConfig` or `humanitl config set`; such a setting is read only in every client, and the sentence names the key and the lock.",
        "None. Your company decides; ask whoever manages its settings.";
    /// The depot of the agent cannot be used: a directory or file of it is
    /// owned by another user, writable by others, a symbolic link leads out of
    /// the depot, a version directory holds something else than regular files,
    /// directories and relative links inside it, `manifest.json` cannot be
    /// read, or the copy for the session would exceed its cap of 64 MiB
    /// (HUM-518). Also: what the person stored in `config/` cannot be
    /// combined with the files Humanitl manages (GitHub #303).
    AGENT_013 => "agent", "Isolated agent installation unusable", "#agent_013",
        "The background service checks the isolated installation each time it opens it: owner (this user or root), no write permission for other users, no symbolic link out of the isolated installation, in a version directory only regular files, directories and relative links inside it, a readable `manifest.json`, and at most 64 MiB of configuration and credentials to copy into a session. At a start it also reads the stored configuration files Humanitl lays its own settings over, at most 1 MiB each and never through a link out of the isolated installation, and prepares the places of its own files: a file that cannot be read or is no valid TOML, or a link or directory in the way, stops the start. The sentence names the first path that failed, never the content.",
        "`CopyCommand` with `humanitl agents remove <id>` and a new install, or with `chmod go-w` on the named path when only its mode is wrong; `humanitl agents logout <id>` when the stored login is damaged; for a stored configuration file, `mv` that sets it aside and keeps it.";
    /// The source of the agent is `depot`, and the adapter or the sandbox
    /// backend cannot carry it: the adapter declares no depot recipe (the
    /// program's name in the depot, its configuration directory), or the
    /// backend has no way to bind the depot into the session yet (the kernel
    /// level, HUM-518).
    AGENT_015 => "agent", "Agent or sandbox without installing in isolation", "#agent_015",
        "The source of this agent is the copy installed in isolation, and either its adapter declares no recipe for installing in isolation yet, or the chosen sandbox backend cannot bind the isolated installation into a session. The isolation level \"Own kernel\" also refuses a session while another agent installed in isolation has a copy on this computer, because it cannot hide that copy. The setting is valid and kept; loading the configuration says so as a notice, and a start stops here.",
        "Without a recipe: `CopyCommand` with `humanitl agents source <id> host` when no company lock fixes the source. At the isolation level \"Own kernel\" the step changes the value where it is set: the source of the agent when the agent is also on this computer and nothing else is then in the way, otherwise the level, with `sandbox.min_isolation` before `sandbox.backend` when both ask for it. Every layer that asks for the level is changed, the minimum of all projects first. For a value of the project that is `humanitl settings --project FOLDER`, for one of the environment `SetEnv`; where no command changes every place, the sentence names them and there is no step. With a company lock the sentence says what only the company can change.";
    /// The command of the session names a program of the host although the
    /// source of that agent is `depot`, or a company policy fixes it: a host
    /// path, a wrapper or a symbolic link to a program an adapter recognises
    /// as its agent (`claude`, `codex`, `agy`, ...), or a bind of such a
    /// program. One guard checks the final plan request in the sandbox crate
    /// before any backend plans, for every start path (HUM-518).
    AGENT_017 => "agent", "Command names an agent of your computer", "#agent_017",
        "The source of this agent is the copy installed in isolation, or a company lock fixes it there, and the command of the session names a program of the host: a path on the host, a wrapper or a symbolic link whose target an adapter recognises as its agent, or a bind of such a program. A command may add arguments and may name the program installed in isolation by its bare name (`claude --model x`); nothing else of that agent starts.",
        "`ChangeSetting` on `agent.command` with the bare program name, or `CopyCommand` with `humanitl run -- <name>`; without a company lock also `CopyCommand` with `humanitl agents source <id> host`.";
    /// `humanitl agents remove` while the running session has this depot
    /// bound: removing it would take program and configuration from under
    /// the agent (HUM-518).
    AGENT_018 => "agent", "Isolated agent installation in use", "#agent_018",
        "The running session took this agent from the isolated installation; its program directory and its configuration are bound into the sandbox. The isolated installation is removed only when no session uses it.",
        "`CopyCommand` with `humanitl sandbox stop`, then remove again.";

    // HUM-532: the project register and the project choice (ADR-0024).
    /// A start without a project folder: the request names no `work_dir`,
    /// and `sandbox.work_dir` holds no folder a person chose. The background service no
    /// longer falls back to its own working directory or to `$HOME`; a
    /// launcher of the desktop starts it there, and the session would have
    /// run in a folder nobody picked (HUM-532).
    SANDBOX_053 => "sandbox", "Start without a project folder", "#sandbox_053",
        "The start names no project folder: the request carries no `work_dir`, and `sandbox.work_dir` names none. The background service does not take its own working directory or the home directory instead, because a launcher of the desktop starts it there and the agent would see a folder nobody chose. Nothing started, and the project register has no entry for it.",
        "Choose a folder: open the start window of the app (`humanitl app`), run `humanitl go` or `humanitl run` inside the project folder, or pass `--work DIR`; `CopyCommand` with `humanitl run --work <dir>`.";
    /// The project choice names a key outside its fixed allow-list, a value
    /// that a company policy locks, or a `sandbox.min_isolation` below the
    /// floor of the layers beneath it. Refused when it is saved and when it
    /// is loaded for a start, never dropped in silence (HUM-532).
    CONFIG_024 => "config", "Setting for this project not allowed", "#config_024",
        "The setting level This project is the per-project layer the background service keeps on the host, written only through `Projects.save_choice`. It may carry exactly the keys of the first-start screen (`agent.adapter`, `sandbox.mode`, `sandbox.work_mode`, `sandbox.backend`, `sandbox.min_isolation`, `hold.ask_mode`, `llm.server`, `sandbox.profile`); it may not lower `sandbox.min_isolation` below what `config.toml`, a profile or the profile from the repository require, and it may not set a value a company lock locks. The sentence names the key; nothing was saved, or the start stopped.",
        "Save the choice again without the named key (`Projects.save_choice`), or raise `sandbox.min_isolation` instead of lowering it; a locked value is decided by the policy.";

    // HUM-533: cleanup and forgetting through a confirmed plan (ADR-0024).
    /// A cleanup plan cannot run: one of its items is in use (the running
    /// session, changes of a disposable run that wait without the explicit
    /// choice), or the plan changed since it was shown (a new session, a
    /// changed choice, a new flow). Nothing was deleted (HUM-533).
    SANDBOX_054 => "sandbox", "Cleanup plan in use or out of date", "#sandbox_054",
        "Cleanup deletes only a plan the background service listed item by item and a person confirmed. `Projects.cleanup` computes the plan again in the deleting transaction and compares its digest, which binds the identity and version of every item (session and flow ids, blob hashes, the id of the waiting layer, project id with version, the hash of the settings for this project). A difference, a running session or changes that wait without the explicit choice stop it, and nothing is deleted. The project folder and the tamper-evident log are never part of a plan.",
        "Show the plan again (`humanitl projects clean` or `humanitl projects forget`) and confirm the new one; stop the running session first (`humanitl sandbox stop`), or decide the waiting changes (`humanitl sandbox changes`, `apply`, `discard`) or include them explicitly with `--include-waiting-changes`.";

    // HUM-486: the silent vsock device of the kernel level.
    /// The guest of the kernel level said on the door that it listens, so
    /// the vsock device had carried its line, and then a `CONNECT` of the
    /// host stayed without any answer, neither `OK` nor a refusal, for ten
    /// seconds. Version 0.3.0 of the vsock device program does this for
    /// good once its event thread has ended; the process lives on. A missing
    /// report like `SANDBOX_013`, with this cause named (HUM-486).
    SANDBOX_055 => "sandbox", "Own kernel: vsock device silent", "#sandbox_055",
        "The background service reaches the guest of the isolation level \"Own kernel\" only through the vsock device of the session. The guest had said on the door that it listens, a line that travels through the device's queues, and then a `CONNECT` of the background service to the guest's report port got no answer at all for ten seconds; a working device answers within milliseconds, with `OK` or a refusal. Version 0.3.0 of the vsock device program behaves like this after its event thread has ended (a request that reached it while the guest's driver was still setting up its queues; fixed in the upstream repository after 0.3.0); the process lives on and answers nothing. Without the report the guarantees are unproven, and the session does not start. A guest kernel that hangs right after its ready line looks the same from the host; the sentence names the stage and the time waited.",
        "No automatic fix: start the session again. If it repeats, install a vsock device program newer than 0.3.0, or point the setting of the isolation level \"Own kernel\" that names it at a build from the upstream repository that carries the fix, and report the sentence.";

    // HUM-519: install and update of a depot agent (ADR-0023 point 5).
    /// An install or update of a depot agent failed, at the step the `why`
    /// names: the run in the sandbox (a download, an installer that wants
    /// `sudo` or writes into `/usr`), its result, the pinned version, the
    /// vendor's signature as the background service checks it with the host's `gpg`
    /// (no `gpg` on the host, a key other than the one the adapter fixes, a
    /// bad signature), the checksum against the verified manifest, a file
    /// the program tree must not hold (socket, FIFO, device, hard link,
    /// set-ID bit, link out of the tree, a name that is not UTF-8) or its
    /// caps, or the commit. Nothing was taken over (HUM-519). At the step
    /// `run` the `why` carries the exit status and the end of the run's
    /// output, sanitized and bounded (GitHub #188).
    AGENT_011 => "agent", "Agent install or update failed", "#agent_011",
        "Install and update of an agent installed in isolation run in a sandbox, and the background service takes the result over only when every check passes: the version is the one asked for and only an update changes an installed one; where the vendor signs, the background service itself verified its own copy of the vendor's manifest with the host's `gpg` and the key the adapter fixes, and the program's SHA-256 matches that manifest (the session only downloads, and no verdict of it counts); the program tree holds only regular files, directories and relative links inside it, no socket, FIFO, device, hard link, set-ID bit or name that is not UTF-8, within its caps. A missing `gpg` is a failure, never an unsigned install. The sentence names the step that failed; the isolated installation is as it was before. At the step `run` it also carries the exit status of the install and the end of its output: at most the last three lines and 400 characters, without control characters or escape sequences, with the secrets the background service knows masked.",
        "`CopyCommand` with `humanitl agents install <id>` to run again after a failed download; `humanitl agents update <id>` when a version is installed already; install `gnupg` on the host when `gpg` is missing. A failed signature, checksum or tree check has no fix to go around it.";

    // HUM-520: login in the sandbox and the guard of the credential write-back
    // (ADR-0023 points 4, 5 and 7).
    /// The credential file a session or the login run left was not taken back
    /// into the depot: it is a link, a FIFO or no regular file, larger than
    /// 64 KiB, no JSON object, holds a key the adapter's format does not
    /// know, a value of another type or form, misses a required key, has
    /// other keys than the stored file, or the depot could not take it. The
    /// stored file is unchanged; the refusal is in the audit log with the
    /// SHA-256 of both files, never their content (HUM-520).
    AGENT_012 => "agent", "Credential write-back refused", "#agent_012",
        "Only one file goes from a session back into the isolated installation, the credential file the adapter names, and only checked: opened without following a link, a regular file of at most 64 KiB, a JSON object with only the keys of the adapter's format, every value of its type and form, every required key present; after the first login also exactly the keys of the stored file. This file failed a check, and the stored login stays as it was. Nothing else a session writes ever reaches the isolated installation.",
        "`CopyCommand` with `humanitl agents login <id>` when the stored login no longer works; otherwise none, the session keeps its own copy until it ends.";
    /// A login run did not end with a stored login: the agent's login
    /// failed, left no credential file of the adapter's format, the adapter
    /// declares no login run or no credential format yet, or a pasted
    /// callback URL could not be delivered (another host, port or path, or a
    /// backend that shares the host's loopback, where only the device flow
    /// works) (HUM-520).
    AGENT_014 => "agent", "Agent login failed", "#agent_014",
        "The login of an agent installed in isolation runs in a sandbox, and only the credential file it leaves, checked by the guard of the write-back, reaches the isolated installation. The login failed, left no such file, or the adapter declares no login run or credential format yet, so nothing would be taken back. A callback URL pasted from the browser is delivered inside the session only when it is exactly the agent's callback on its own loopback, and only on a backend whose sandbox has a loopback of its own; under Seatbelt on macOS only the device flow works.",
        "`CopyCommand` with `humanitl agents login <id>` to try again, or `humanitl agents logout <id>` first when the stored login is damaged; where the device flow is off at the vendor, the sentence names the setting that turns it on.";
    /// A write-back of the credential file names another account than the
    /// login, carries a token that expires earlier than the stored one, or
    /// comes from a session that started before another session stored a
    /// newer file (formats without an expiry). The stored file stays: an
    /// older login never replaces a newer one, and only a login run changes
    /// the account (HUM-520).
    AGENT_016 => "agent", "Credential of another account or older", "#agent_016",
        "Two sessions can renew the same login, and some vendors swap the refresh token on each renewal. The background service never writes an older token over a newer one: the file of this session expires earlier than the stored one, or, where the format carries no expiry, another session stored a file after this session started. Or the file names another account than the one logged in; only a login run changes the account. The stored login stays as it was.",
        "`CopyCommand` with `humanitl agents login <id>` when the agent asks for a login again.";
    /// A configuration run of a depot agent was not taken over: the run
    /// failed, its copy held something else than regular files and
    /// directories or exceeded its caps (64 MiB, 10 000 entries), no run is
    /// waiting for a confirmation, or replacing `config/` failed. `config/`
    /// of the depot is as it was (HUM-520).
    AGENT_019 => "agent", "Configuration run not taken over", "#agent_019",
        "The configuration of an agent installed in isolation changes only through a configuration run that the person confirms: the agent runs on a writable copy without a project, the background service lists every changed file and highlights the keys that run commands, and only a confirmation replaces `config/` of the isolated installation, in one step. This session, or its confirmation, did not get that far, and `config/` is as it was.",
        "`CopyCommand` with `humanitl agents config <id>` to run it again.";

    // HUM-550: the data locations for `uninstall.sh --purge`.
    /// `humanitl config paths` refuses to print a data location that holds a
    /// line break or another control character: printed one per line, such a
    /// path would read as two locations, and `uninstall.sh --purge` deletes
    /// what this list names (HUM-550).
    CONFIG_025 => "config", "Data location not printable", "#config_025",
        "A data location comes from `XDG_CONFIG_HOME`, `XDG_DATA_HOME` or `HOME`, and one of them holds a line break or another control character. `humanitl config paths` prints one location per line, and `uninstall.sh --purge` deletes exactly the locations it reads there; such a path would split into rows that name other directories. Nothing was printed.",
        "Set the variable the sentence names to a path without control characters, then run the command again. No fix action: the right path is known only to the person.";

    // HUM-523: the credential files of the depot, encrypted.
    /// The encryption of the depot's credential files cannot be used: the
    /// system keyring cannot be reached, so `agents.encrypt_credentials` is
    /// refused (never a key file next to the data), or an encrypted file does
    /// not open with the key from the keyring (another key, a damaged file,
    /// an unknown format version). The files are as they were (HUM-523).
    AGENT_020 => "agent", "Credential encryption not possible", "#agent_020",
        "With agents.encrypt_credentials = true the credential files of the isolated installation lie encrypted with ChaCha20-Poly1305, and the key lies only in the system keyring (Secret Service on Linux, the login Keychain on macOS), never in a file next to the data. Either the keyring did not answer, so the setting was refused, or an encrypted file did not open with the key from the keyring: another key, a damaged file or a format this background service does not know. Nothing was changed, and no file was written in plain text instead.",
        "`CopyCommand` with the package of `secret-tool` when it is missing, or `humanitl agents login <id>` when a file does not open with the stored key; otherwise none, unlock the keyring and try again.";

    // HUM-539: `humanitl app [PATH]`.
    /// `humanitl app` found no desktop app to start, or the start failed:
    /// no app was connected to the background service, and neither `humanitl-app` next to
    /// the own program nor on `PATH` (macOS: `Humanitl.app` through `open`)
    /// could be started. Nothing was started (HUM-539).
    CLI_007 => "cli", "Desktop app not installed or not starting", "#cli_007",
        "`humanitl app` hands the folder to a desktop app that is connected to the background service, and otherwise starts the app: `humanitl-app` next to the own program or on `PATH`, on macOS `open -a Humanitl`. No app was connected, and the app was not found there or did not start; the text names where it looked and what the system said.",
        "`OpenUrl` on the installation guide; the desktop app comes with the package `humanitl` (Linux) or the `Humanitl.app` from the release (macOS).";
    // GitHub #6: the foundation of the terminal screens (ADR-0024 point 6).
    /// A terminal screen of `humanitl` (settings, first start, interceptor,
    /// help of the prefix key) cannot be shown: the terminal is smaller than
    /// the screen's minimum, or it cannot place the cursor (`TERM` unset or
    /// `dumb`). Checked before anything changes; the terminal is as it was
    /// (GitHub #6).
    TERM_003 => "terminal", "Terminal unsuitable for a full-screen view", "#term_003",
        "A full-screen view of `humanitl` needs a terminal that can place the cursor and has at least the minimum size the view names. This terminal is smaller, or `TERM` is unset or `dumb`. Nothing was changed on the terminal; the sentence names the measured and the needed size and the command that does the same without a full-screen view.",
        "`CopyCommand` with the command that needs no full-screen view; otherwise enlarge the window and run the command again.";
    // GitHub #112: where an agent's inference goes.
    /// The agent reaches a model only through the model server Humanitl sets
    /// (`OpenCode`, pi), `agents.<id>.inference` is `model-server`, and no
    /// model server is set (`llm.endpoint` empty). Before GitHub #112 the
    /// adapter wrote the proxy port as the base URL, and every prompt failed
    /// after the start. Blocking for the agent the background service starts itself; a
    /// command of the caller (a shell) starts without a provider.
    LLM_012 => "llm", "No model server set", "#llm_012",
        "The agent sends its inference to the model server Humanitl sets (`agents.<id>.inference = \"model-server\"`), and none is set: `llm.endpoint` is empty and no saved server is chosen. The agent would start and fail at every prompt. Nothing started.",
        "`ChangeSetting` on `llm.endpoint` with the address of a model server (or `humanitl llm server add NAME URL`); for an agent whose adapter knows its own providers (OpenCode) the sentence also names `agents.<id>.inference = \"own\"`, which sends the inference to those providers behind the cloud inference notice (`LLM_010`).";
    /// `agents.<id>.inference` is `own` for an agent whose adapter declares
    /// no own providers in Humanitl (`AgentAdapter::own_inference` is
    /// `None`). Blocking: the start never falls back to the model server or
    /// to an unbounded passthrough (GitHub #112).
    LLM_013 => "llm", "Agent has no own-provider mode", "#llm_013",
        "`agents.<id>.inference` is `own`, and Humanitl knows no own providers for this agent yet: it cannot name the hosts and paths a passthrough would need, so it would hold every request to the model. Nothing started.",
        "`ChangeSetting` on `agents.<id>.inference` with `model-server`, and a model server in `llm.endpoint`.";
    // GitHub #113: the cloud lock.
    /// `llm.cloud = "block"` applies, and inference would go to a provider
    /// outside this machine or network: a start whose agent would send it
    /// there (a model server that is not local, or `agents.<id>.inference =
    /// "own"`), or a saved model server that is not local being added or
    /// chosen. Blocking; no confirmation of the cloud notice lifts it.
    LLM_014 => "llm", "Cloud inference locked", "#llm_014",
        "`llm.cloud` is `block` on some level (Mine, This project, a profile, the session or a company lock; the strictest level wins, so no other level switches it off), and the inference would leave this machine or network: the model server is not local, or the agent uses its own providers. Nothing was done; a confirmation of the cloud inference notice does not lift the lock. The sentence names the level that set the lock.",
        "Choose a model server on this machine or in your network (`humanitl llm server use NAME`, or a saved server marked `local = true`), or `agents.<id>.inference = \"model-server\"`. Only the level that set the lock can switch it off.";
    // GitHub #188: the host programs of an install run.
    /// An install or update of an agent installed in isolation was refused
    /// before any sandbox started: a program of the host the run downloads
    /// and unpacks with (`curl`, `tar`, `gzip`, `unzip`, `sha256sum`, or
    /// `npm` and `node` for an agent the vendor ships as an npm package, as
    /// the recipe declares them), or the host's `gpg`, with which the background
    /// service checks a vendor's signature, is missing where the run or the
    /// background service looks for it. `humanitl doctor` says the same as a
    /// warning in its line `agent_install`.
    AGENT_021 => "agent", "Program for installing an agent is missing", "#agent_021",
        "Installing or updating an agent in isolation runs in a sandbox that downloads and unpacks with programs of this computer (`curl`, `tar` with `gzip` or `unzip`, `sha256sum`, or `npm` and `node` for an agent its vendor ships as an npm package), and where the vendor signs, the background service checks the signature with this computer's `gpg`. Before the sandbox starts, the background service looks each program up the way the install will find it: in the search path of that sandbox, over the folders of this computer that sandbox sees, and `gpg` in the fixed places the background service starts it from. At least one is missing; the sentence names each, and in `humanitl doctor` only the agents whose installation needs it: a warning that names the chosen agents (the default agent, the last used one and those with their own `agents.<id>.source`) that are to come from the isolated installation and are not installed yet, otherwise a notice (GitHub #265). Where the sandbox starts from an image and not from the folders of this computer, only `gpg` is looked up. No sandbox started, and the isolated installation is as it was.",
        "`CopyCommand` with the install command of the system's package manager (`sudo apt install …`, `sudo dnf install …`, `sudo pacman -S …`, `sudo zypper install …`, on macOS `brew install …`) where `/etc/os-release` names the family, on macOS where Homebrew is installed, and the package of every missing program is known; otherwise none, and the sentence says why: install the named programs with the system's own package manager, then run the install again.";
    // GitHub #199: the own key of an agent.
    /// A session's agent has its own key (`agents.<id>.api_key_ref`) and
    /// speaks to its own provider, while a model server was named for this
    /// session (`--llm`, `Start.llm_server`, `Plan.llm_server`, a profile or
    /// the project): the server is not used. A notice, never a stop.
    LLM_015 => "llm", "Model server not used: the agent has its own key", "#llm_015",
        "The agent of this session has an access key of its own (`agents.<id>.api_key_ref`), so its session speaks to the agent's own provider with that key and not to a model server. The model server named for this session is not used, and its key goes nowhere. The sentence names the server and the agent.",
        "`CopyCommand` with `humanitl agents key remove AGENT`, after which the agent takes the model server and its key again.";
    // GitHub #203: the version check of an agent installed in isolation.
    /// The background service asked an agent's vendor for its current
    /// version, on its own (`agents.auto_update`) or on request (`humanitl
    /// agents status --check`, "Check for updates"), and got no version: the
    /// vendor did not answer, answered with an error, redirected to a host
    /// the agent's recipe does not declare, or named no version Humanitl
    /// can read. A notice, never a stop: the installed version stays as it
    /// is and keeps working.
    AGENT_022 => "agent", "Version check of an agent failed", "#agent_022",
        "Humanitl asked the vendor of an agent installed in isolation for its current version, at the same address the installation asks, and got none. The sentence names the address and what went wrong: no answer, a status other than 200, a redirect to a host the agent's recipe does not name, or an answer without a version Humanitl can read. Nothing was installed or changed; the installed version keeps working. With `agents.auto_update` on, the next check comes a day later.",
        "`CopyCommand` with `humanitl agents status --check` to ask again now.";
    // GitHub #231: the first run sets a level that does not start here.
    /// The first-run flow was finished (`Onboarding.finish`, the last
    /// screen of the app or `humanitl setup`) with an isolation level that
    /// no sandbox backend of this computer starts without further setup:
    /// no backend offers it here, or each one that does lacks something
    /// (the kernel level without a usable `/dev/kvm`, for example).
    /// Nothing was written: neither `sandbox.min_isolation` nor the note
    /// that the flow ran.
    SANDBOX_056 => "sandbox", "Setup cannot finish with this isolation level", "#sandbox_056",
        "The first-run setup was to be finished with an isolation level that no sandbox backend of this computer can start right now. Either no backend offers this level here (the kernel policy exists only on macOS), or every backend that does lacks something; the sentence names the level and, where there is one, what the backend lacks. Or the person chose a lower level than the settings ask for: the setup never lowers a setting, and the sentence says where to change it. No isolation setting was changed: the lowest isolation level stays as it was, and the setup counts as not finished.",
        "`CopyCommand` with `humanitl doctor`, which names every requirement of the level on this computer; or choose a level the setup marks as available here. For a level below the settings the step changes every value that asks for more, where one command does.";
    // GitHub #231: why the first run cannot install an agent in isolation.
    /// A notice of the first-run flow (`Onboarding`): this agent cannot be
    /// installed in isolation here, because its adapter has no recipe for
    /// it yet, the system is macOS, or the chosen isolation level "Own
    /// kernel" cannot bind a copy installed in isolation yet. Nothing was
    /// refused; the flow offers the program on this computer instead.
    AGENT_023 => "agent", "Agent cannot be installed in isolation here", "#agent_023",
        "The setup shows this agent without the offer to install it in isolation. The sentence names the reason: the adapter of the agent has no recipe for installing it in isolation yet, the sandbox on macOS cannot give an install a working folder of its own yet, or the isolation level \"Own kernel\" cannot bind a copy installed in isolation yet and starts the agent from this computer. Nothing is wrong with the setup; the agent can still be used from this computer.",
        "`CopyCommand` with the command that installs the agent on this computer, where its adapter names one; otherwise install it as its vendor describes.";
    // GitHub #297: a saved choice of the removed Podman level.
    /// The configuration still chooses the isolation level that an earlier
    /// version offered with Podman: `sandbox.backend = "podman"` from any
    /// layer, a sandbox profile that requires it, or a leftover wish for one
    /// of its runtimes while no backend is chosen. Blocking, and never a
    /// silent move to another level; the configuration itself still loads,
    /// so that the choice can be made again.
    SANDBOX_057 => "sandbox", "Isolation level was removed", "#sandbox_057",
        "The settings still choose the Podman isolation level, which this version no longer has: it shared the kernel of this computer like bubblewrap and added a choice without a stronger boundary. The session does not start until a person has chosen again, because Humanitl never moves a saved choice to another isolation level on its own. The sentence names where the choice is stored.",
        "`ChangeSetting` on `sandbox.backend`: the backend of this system, bubblewrap on Linux and the same level as before, or `qemu` for \"Own kernel\", the stronger one and the only one that meets `sandbox.min_isolation = \"kernel\"`. `SetEnv` when an environment variable holds the old value; `CopyCommand` with `humanitl settings --project` and the folder when the project's own setting holds it, and with a command that shows or removes the old value where this system has no level the settings allow, or where a leftover runtime from the environment asks for an own kernel; `ChangeSetting` on `sandbox.profile` when a sandbox profile requires it.";
    // GitHub #307: the Node.js of this computer and an agent from npm.
    /// The agent comes as an npm package, the package names the versions of
    /// Node.js it runs on (`engines.node`), and the `node` a session finds
    /// on this computer is older than all of them. Said before an install
    /// or update takes anything over, in the status of an agent installed
    /// in isolation, and before a start. Never a version table of
    /// Humanitl's own; a package that names no readable range is not held
    /// up, and neither is a Node.js newer than the range.
    AGENT_024 => "agent", "Node.js is too old for this agent", "#agent_024",
        "The agent runs on the Node.js of this computer, and its own package says that it needs a newer one than a session finds. The sentence names both versions and where the Node.js lies. An installation or update took nothing over and left what was installed as it was; an agent that is installed already does not start, because it would end with a syntax error of its own. Humanitl reads the requirement from the package (`engines.node`) and asks the `node` in the search path of the session for its version.",
        "`CopyCommand` with `humanitl agents install <id> --version VERSION` (or `update`) where an older release of the agent is known to run with the Node.js that is there; otherwise `OpenUrl` to the Node.js download page. Install Node.js for the whole computer, on Linux under `/usr` or `/usr/local`: the sandbox does not see one in your home folder, where nvm puts it. `docs/guides/agent-profiles.md` shows how.";
    // GitHub #343: the AppArmor restriction of Ubuntu.
    /// `AppArmor` restricts user namespaces on this computer
    /// (`kernel.apparmor_restrict_unprivileged_userns = 1`, Ubuntu 23.10 and
    /// later), and no profile that covers the running Humanitl is loaded.
    /// The background service runs; no sandbox starts (GitHub #343).
    SANDBOX_058 => "sandbox", "AppArmor blocks the sandbox", "#sandbox_058",
        "This system gives user namespaces only to programs with an AppArmor profile (`kernel.apparmor_restrict_unprivileged_userns = 1`, the default since Ubuntu 23.10), and the sandbox needs one. The .deb package installs and loads a profile for the programs of Humanitl and what they start. It is missing, turned off or not loaded here, or Humanitl was installed without root (archive, AppImage) and nobody could load one. The background service runs, but no session starts.",
        "`CopyCommand` that loads the profile of the package, or, for an installation without root, writes one for these programs and what they start; the line shows the whole profile. The profile keeps the restriction for programs that do not go through Humanitl. A program that already runs in the same account can reach the right through Humanitl; it gives no root and no way out of a sandbox. Programs in a folder of the person can also be replaced by another program of that account; the files of the package belong to root. Turning the restriction off for the whole system is offered only where AppArmor does not know the rule.";
    /// The loaded unit of the background service does not fit the switch of
    /// `AppArmor`'s restriction: It still asks for a user namespace that is
    /// denied, or it still runs without the hardening that would work again
    /// (GitHub #343).
    DOCTOR_016 => "doctor", "Service does not fit this system", "#doctor_016",
        "AppArmor's restriction of user namespaces (`kernel.apparmor_restrict_unprivileged_userns`) was turned on or off after the background service was set up. Turned on, the service does not start and ends with `218/CAPABILITIES`. Turned off, it runs, but without the part of its hardening that needs a user namespace. The .deb package follows the switch at the next login; the unit of the archive and the AppImage keeps the state of the day it was written.",
        "`InstallService`: `humanitl daemon install` writes and loads the unit for the system as it is now.";
    // GitHub #346: a mount target that is a link on this computer.
    /// A path the sandbox would mount onto is, inside the sandbox, a link
    /// that comes from this computer: it lies below a folder bound from the
    /// host, and the host has a link there. A new sandbox backend refuses to
    /// mount onto a link (`Can't mount on symlink destination`), older ones
    /// followed it to wherever it pointed. The plan follows such a link
    /// itself where that is safe, and names the path before anything starts
    /// where it is not. The certificate bundle of the session never ends up
    /// here: it is mounted onto the target of such a link. As a warning it
    /// says that a mask in the project fell away because its path points
    /// outside the project.
    SANDBOX_059 => "sandbox", "Mount target is a link on this computer", "#sandbox_059",
        "The sandbox would mount a file or folder onto a path that is a link on this computer, and it cannot follow that link safely, so no sandbox started. The sentence names the path and where the link leads. Either a file or folder of the project is a link whose mask cannot be placed: it leads to the project folder itself or to a folder that holds another protected path, such as `.git`, where the mask would hide the work of the agent; or it leads to a place outside the project that the sandbox may write, in whole or in part. Or an entry of the sandbox profile or of `mounts.extra_ro`/`mounts.extra_rw` runs through a link to a place that does not exist, or through links that go in a circle or are more than 40 in a row. As a warning: a masked path of the project is a link to a place outside the project; nothing of the project lies there, the mask is left out, and the path is listed as unprotected. A masked path of the project that is a link to nothing, or a link in a circle, stops nothing: it counts as missing, gets no mask and is listed as unprotected.",
        "For a link in the project: replace it with the file or folder itself, or remove it. For an entry of the settings: name the path the link points to instead; `humanitl sandbox argv` shows every mount of the line.";
    // GitHub #346: the start check of the first run.
    /// Before the first-run setup offers or confirms an isolation level, it
    /// starts one empty sandbox of that level. This is the finding when that
    /// start failed for a reason without a code of its own: bubblewrap ended
    /// before the command, the sandbox sent no report, or a guarantee did not
    /// hold. The sentence carries the original code and the backend's own
    /// line. A specific cause, such as `AppArmor` or a missing user namespace,
    /// keeps its own code.
    SANDBOX_060 => "sandbox", "A sandbox of this level did not start on this computer", "#sandbox_060",
        "Before it offers or confirms an isolation level, the first-run setup starts one empty sandbox of that level, and that start failed. The level is not offered until a start works. The sentence names the original finding (`SANDBOX_012`, `SANDBOX_013` or `DOCTOR_014`) and the line of the sandbox backend, for example bubblewrap's own error message.",
        "`CopyCommand` with `humanitl doctor --probe`, which starts the same empty sandbox again and shows every requirement of the level; report the line of the sandbox backend if it does not say what to change.";
    // GitHub #334: a system keyring that answers and still hands nothing out.
    /// The system keyring is locked: it hands nothing out and takes nothing
    /// in. An entry that was there still is, and nobody is asked to store a
    /// key again.
    CONFIG_026 => "config", "System keyring locked", "#config_026",
        "The system keyring (Secret Service) answers, and its login keyring is locked and was not unlocked: `secret-tool lookup` ends without the entry, and `secret-tool search` without `--unlock` names the entry and says that it cannot get the secret of a locked object; storing ends with \"Cannot create an item in a locked collection\"; `secret-tool clear` ends with 1 and leaves the entry. On a desktop with a password window (`gcr-prompter`) the keyring asks there instead; a window that nobody answers is `CONFIG_030`. A status, a probe and `humanitl doctor` never open the window: they ask `secret-tool search` first and report the locked entry. On macOS `/usr/bin/security` ends with 36 (\"User interaction is not allowed\") when the login Keychain is locked and no window may ask. Under this code the keyring took nothing in: a session reads no key, the key of the encrypted credential files stays where it is and nothing is changed; after removing a key from the file, an earlier entry that stays in the locked keyring is named as a warning.",
        "`CopyCommand` with the program that unlocks the keyring on this desktop, only when it is in the search path: `kwalletmanager6` or `kwalletmanager5` on KDE, otherwise `seahorse`. Without one, the sentence says to unlock the keyring with the keyring program of the desktop. On macOS `security unlock-keychain`. For an earlier entry that stays, `secret-tool clear service humanitl account NAME`. Never `humanitl llm key set`: the entry is still there.";
    /// The system keyring has no login keyring, as on a desktop that does not
    /// unlock the keyring at sign-in, and no window could ask for the
    /// password of a new one. Nothing was stored there.
    CONFIG_027 => "config", "System keyring without a login keyring", "#config_027",
        "The system keyring (Secret Service) answers, and storing ends with the path /org/freedesktop/secrets/collection/login, in English \"Object does not exist at path\" and in the language of gnome-keyring on other systems: there is no login keyring, and gnome-keyring could not show the window in which a person chooses the password of a new one. Under this code the keyring took nothing in: switching on the encryption of the credential files of the isolated installation refuses, and the files stay as they are. An access key goes to a file instead and says so with `CONFIG_029`.",
        "None as an action: the sentence names the step. Create the login keyring with the keyring program of the desktop (on a desktop with a password window, the next attempt opens the window for a new one), or leave the encryption of the credential files off.";
    /// The system keyring is locked or did not answer in time, and the
    /// access key now lies in the file of this account.
    CONFIG_028 => "config", "System keyring locked, key stored in a file", "#config_028",
        "Storing an access key or the token of a sign-in found the system keyring locked, or the keyring asked for its password in a window that nobody answered within 120 s. The key is stored in the fallback file of this account instead (`$XDG_DATA_HOME/humanitl/keys/NAME.key`, mode 0600), and the sentence names the file. An earlier entry of the same name that stays in the locked keyring is named too; it is no longer used.",
        "`CopyCommand` with the program that unlocks the keyring on this desktop, only when it is in the search path (`kwalletmanager6`, `kwalletmanager5` on KDE, otherwise `seahorse`). Storing the key again after unlocking moves it into the keyring and removes the file.";
    /// There is no login keyring, and the access key now lies in the file of
    /// this account.
    CONFIG_029 => "config", "No login keyring, key stored in a file", "#config_029",
        "Storing an access key or the token of a sign-in found no login keyring in the system keyring, and no window could ask for the password of a new one. The key is stored in the fallback file of this account instead (`$XDG_DATA_HOME/humanitl/keys/NAME.key`, mode 0600), and the sentence names the file.",
        "None as an action. Once the desktop has a login keyring, storing the key again moves it there and removes the file.";
    /// `secret-tool` did not answer within the time limit. Most likely the
    /// keyring asked for a password in a window that nobody answered; it does
    /// not prove that an entry lies there.
    CONFIG_030 => "config", "System keyring did not answer in time", "#config_030",
        "A call to the system keyring (Secret Service) ran into its time limit. Most likely the keyring asked for a password in a window that nobody answered, to unlock it or to create its login keyring; the session bus or the keyring may also not run. Where a person stores or removes something (an access key, the token of a sign-in, switching on the encryption of the credential files) Humanitl waits up to 120 s for that window, elsewhere 20 s. Whether an entry lies there is not known under this code: nothing was read, the keyring took nothing in, and nothing was changed. An access key that could not be stored goes to a file instead and says so with `CONFIG_028`. As a warning after a removal, it says that an entry which is no longer used may still lie there.",
        "After a removal, `CopyCommand` with `secret-tool clear service humanitl account NAME`. Otherwise none as an action: answer the window at the next try, otherwise check that the session bus and the keyring run. Never `humanitl llm key set`: nobody knows that the entry is missing.";
}

/// Sucht einen Code im Register.
#[must_use]
pub fn lookup(code: DiagnosticCode) -> Option<&'static CodeInfo> {
    CODES.iter().find(|info| info.code == code)
}

/// Sucht einen Code im Register anhand seiner Textform.
#[must_use]
pub fn lookup_str(code: &str) -> Option<&'static CodeInfo> {
    CODES.iter().find(|info| info.code.as_str() == code)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeSet;

    use super::{AREAS, CODES, DAEMON_001, lookup, lookup_str};

    #[test]
    fn codes_are_unique() {
        let unique: BTreeSet<&str> = CODES.iter().map(|info| info.code.as_str()).collect();
        assert_eq!(unique.len(), CODES.len(), "a code appears twice");
    }

    #[test]
    fn codes_follow_schema() {
        for info in CODES {
            let text = info.code.as_str();
            let Some((prefix, number)) = text.split_once('_') else {
                panic!("{text} has no underscore");
            };
            assert!(!prefix.is_empty(), "{text} has an empty area");
            assert!(
                prefix.chars().all(|c| c.is_ascii_uppercase()),
                "{text} must use A-Z for the area"
            );
            assert_eq!(number.len(), 3, "{text} needs three digits");
            assert!(
                number.chars().all(|c| c.is_ascii_digit()),
                "{text} needs three digits"
            );
        }
    }

    #[test]
    fn anchors_match_the_code() {
        for info in CODES {
            assert_eq!(
                info.docs_anchor,
                format!("#{}", info.code.as_str().to_lowercase()),
                "{} has a stale anchor",
                info.code
            );
        }
    }

    #[test]
    fn codes_stay_inside_their_area() {
        let prefixes: BTreeSet<&str> = AREAS.iter().map(|area| area.prefix).collect();
        assert_eq!(prefixes.len(), AREAS.len(), "an area prefix appears twice");

        for info in CODES {
            let text = info.code.as_str();
            let Some((prefix, number)) = text.split_once('_') else {
                panic!("{text} has no underscore");
            };
            let Some(area) = AREAS.iter().find(|area| area.prefix == prefix) else {
                panic!("{text} has no reserved area in AREAS");
            };
            assert_eq!(area.area, info.area, "{text} names another area");
            let Ok(number) = number.parse::<u16>() else {
                panic!("{text} has no number");
            };
            assert!(
                (area.first..=area.last).contains(&number),
                "{text} is outside {}..={}",
                area.first,
                area.last
            );
        }
    }

    #[test]
    fn lookup_finds_registered_codes() {
        let Some(info) = lookup(DAEMON_001) else {
            panic!("DAEMON_001 must be registered");
        };
        assert_eq!(info.title, "Background service not reachable");
        assert_eq!(lookup_str("DAEMON_001"), Some(info));
        assert_eq!(lookup_str("DAEMON_999"), None);
    }

    /// Deutsche Funktionswörter und Wörter alter Titel, die in keinem
    /// englischen Titel vorkommen.
    const GERMAN: &[&str] = &[
        "nicht",
        "kein",
        "keine",
        "ist",
        "der",
        "die",
        "das",
        "und",
        "oder",
        "mit",
        "ohne",
        "für",
        "ungültig",
        "fehlt",
        "zu",
        "zur",
        "zum",
        "im",
        "ein",
        "eine",
        "bereits",
        "belegt",
        "abgebrochen",
        "fehlgeschlagen",
    ];

    /// Das Wort, an dem ein Titel deutsch liest, oder `None`. Eine Näherung:
    /// Umlaute, ß und die Wörter aus [`GERMAN`].
    fn german_in(title: &str) -> Option<String> {
        if let Some(letter) = title.chars().find(|c| "äöüßÄÖÜ".contains(*c)) {
            return Some(letter.to_string());
        }
        title
            .split(|c: char| !c.is_alphanumeric())
            .find(|word| GERMAN.contains(&word.to_lowercase().as_str()))
            .map(ToOwned::to_owned)
    }

    /// GitHub #265: Titel und Grund eines Befunds stehen in derselben
    /// Sprache, und der Grund (`why`) ist Englisch. Ein deutscher Titel
    /// stünde in `humanitl doctor` über einem englischen Satz.
    ///
    /// Mutationsbeweis: der alte Titel „Agent-Kommando nicht im PATH" für
    /// `DOCTOR_007` lässt diesen Test fallen.
    #[test]
    fn every_title_is_english_like_its_why() {
        for info in CODES {
            assert_eq!(
                german_in(info.title),
                None,
                "{}: {} reads German",
                info.code,
                info.title
            );
        }
    }
}
