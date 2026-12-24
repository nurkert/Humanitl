---
source: guides/agent-depot.md
source-sha256: 240e2fb81bcb48bf58b5e473474741a97c7bcb61270ec43cce3cf8eb8998fc5e
lang: de
---
# Isoliert installierte Agenten

Applies to: Humanitl 0.1

Standardmäßig nimmt Humanitl den Agenten von diesem Rechner: Der Adapter findet sein Programm im
`PATH` des Hintergrunddienstes oder in deinen bin-Ordnern und bindet genau diese eine Datei nur lesbar in die
Sandbox. **Isoliert installieren** ist der andere Weg: Humanitl installiert den Agenten einmal unter
seinem eigenen Datenordner, in einer Sandbox, und jede Session nimmt ihn von dort. Der Agent muss
dann auf diesem Rechner gar nicht vorhanden sein.

Isoliert installiertes Claude Code läuft mit einem Claude-Abo, einem API-Schlüssel oder einem Gateway.
Die Anmeldung mit Abo (GitHub #191) ist ein Token, das der Hintergrunddienst im Schlüsselbund hält, keine
Datei in der isolierten Installation (siehe [Mit einem Claude-Abo](#with-a-claude-subscription)).

Diese Anleitung sagt, wann sich die isolierte Installation lohnt, wie man darauf umschaltet, was es schützt und was
nicht, und was heute geht. Die Entscheidung dahinter ist [ADR-0023](../adr/0023-agent-depot.md); die
Sicherheitsaussage steht in [SECURITY, isoliert installierte Agenten](../SECURITY.md#agents-installed-in-isolation-hum-518-adr-0023)
und [Abschnitt 5.7](../SECURITY.md#57-the-credential-file-of-an-agent-installed-in-isolation), die Bedrohung in
[K-36](../THREAT-MODEL.md#k-36-agents-installed-in-isolation). Jeder Befehl steht in
[`docs/cli.md`](../cli.md#humanitl-agents) und in der [CLI-Referenz](../reference/cli.md).

## Wann sich die isolierte Installation lohnt

Nimm es, wenn:

- **du den Agenten nicht auf diesem Rechner haben willst.** Ein auf dem Host installierter Agent
  kann außerhalb jeder Sandbox laufen, sich selbst aktualisieren und dein ganzes Home-Verzeichnis
  lesen. Isoliert installiert läuft er nur in einer Sandbox von Humanitl; nichts aus seiner isolierten
  Installation wird auf dem Host gestartet, nicht einmal `--version` (Status und `doctor` lesen die
  Version aus dem `manifest.json` der isolierten Installation).
- **du selbst bestimmen willst, wann sich der Agent ändert.** Die Version ist angeheftet. Nur
  `humanitl agents update` ändert sie, eine laufende Session behält die Version, mit der sie
  startete, und in einer Session ist der Programmordner nur lesbar, sodass sich der Agent nicht
  selbst aktualisieren kann.
- **deine Firma es verlangt.** Deine Firma kann die Quelle auf `depot` sperren (siehe
  [Sperre der Firma](#company-lock)).

Bleib beim Host, wenn du den Agenten ohnehin auch außerhalb von Humanitl nutzt, oder wo ein isoliert
installierter Agent noch nicht läuft: Mit der Stufe „Eigener Kernel" wird eine solche Session abgelehnt, und unter macOS
(Seatbelt) wird der Installationslauf abgelehnt, sodass sich dort nichts isoliert installieren lässt
(`AGENT_015`, siehe [Heutige Grenzen](#current-limits)).

## Was heute geht

| Agent | Isoliert installieren | Anmeldung in der isolierten Installation | Session isoliert installiert |
|---|---|---|---|
| Claude Code (`claude`) | ja, von `downloads.claude.ai`, das signierte `manifest.json` des Herstellers geprüft mit dem `gpg` des Hosts | mit Abo: `humanitl agents login claude` startet `claude setup-token`, und der Hintergrunddienst hält das Token im Schlüsselbund (GitHub #191); mit dem echten `claude` noch nicht ausprobiert | ja, mit dem Token des Abos, einem API-Schlüssel oder einem Gateway (unten) |
| Codex (`codex`) | ja, das ganze Paket des Herstellers von `releases.openai.com`, geprüft gegen seine Liste der Prüfsummen (keine Signatur) | erklärt (Geräte-Anmeldung), mit dem echten `codex` nicht erprobt | isoliert installiert, aber siehe [Heutige Grenzen](#current-limits) |
| OpenCode (`opencode`) | ja, das Release-Archiv von GitHub, geprüft gegen den SHA-256, den GitHub für ein unveränderliches Release nennt (keine Signatur, keine Liste des Herstellers) | ja: `humanitl agents login opencode` startet `opencode auth login` in seinem Terminal; Provider wählen und seinen Schlüssel einfügen | ja, mit den in der isolierten Installation gespeicherten Anmeldungen |
| pi | ja, sein npm-Paket über den Installer des Herstellers, nur im Wartungslauf; ohne eigene Prüfung von Humanitl (GitHub #202) | keine, es erreicht ein Modell über den Modellserver | ja, isoliert installiert |
| Antigravity CLI (`agy`) | ja, über das Installationsskript des Herstellers, nur im Wartungslauf; ohne eigene Prüfung von Humanitl, nur die aktuelle Version des Herstellers (GitHub #202) | keine, nur API-Schlüssel: `humanitl agents login agy` antwortet mit `AGENT_014` | ja, mit einem Gemini-API-Schlüssel |

Warum, und was daraus folgt, steht unter [Heutige Grenzen](#current-limits).

Ein Agent, der deinen eingerichteten Modellserver nutzt, braucht keine eigene Anmeldung: Er gilt in der
Einrichtung, in den Einstellungen und in `humanitl agents status` als bereit. Dasselbe gilt für einen Agenten mit
einem hinterlegten Zugangsschlüssel, dem eigenen oder dem gemeinsamen. Einen Agenten, der eine Anmeldung hat,
kannst du trotzdem anmelden. Mit `agents.<id>.inference = "own"` braucht der Agent wie bisher seine eigene
Anmeldung.

Der Server muss die Schnittstelle des Agenten sprechen: die Responses API für Codex, das Format der Anthropic API
für Claude Code, die Gemini API für die Antigravity CLI. Humanitl prüft das nicht. Ohne einen Schlüssel für den
Server bekommt Claude Code das feste Wort `humanitl-no-key` als Token, weil die Adresse allein keine Anmeldung
ersetzt; die Antigravity CLI nutzt einen Server nur, wenn ein Schlüssel dafür gespeichert ist. Steht in
`llm.endpoint` die Adresse des Anbieters selbst, ist das kein solcher Server: Ohne Schlüssel braucht der Agent
seine Anmeldung.

## Claude Code isoliert installiert, Schritt für Schritt

Voraussetzungen neben einem funktionierenden Humanitl unter Linux ([Installation](install.md)):
`gpg` auf dem Host (`/usr/bin/gpg` oder `/usr/local/bin/gpg`), weil der Hintergrunddienst die Signatur des
Herstellers selbst prüft, und `curl` unter `/usr`, weil der Installationslauf mit dem nur lesbar
eingebundenen `/usr` des Hosts lädt. Claude Code selbst braucht der Host nicht, und es stört dort
auch nicht: Mit `depot` als Quelle sind die Installationsorte des Hosts, die das Rezept nennt
(`/usr/bin/claude`, `/usr/local/bin/claude`, `/usr/lib/node_modules/@anthropic-ai/claude-code`,
`/usr/local/lib/node_modules/@anthropic-ai/claude-code`), in jeder Session verdeckt.

### 1. Quelle umschalten

```sh
humanitl agents source claude depot
```

Das schreibt `agents.claude.source = "depot"` in deine `config.toml` (dasselbe wie
`humanitl config set agents.claude.source depot`). `humanitl agents source claude host` schaltet zurück und behält
die isolierte Installation bis `humanitl agents remove claude`. `agents.source` setzt die Vorgabe für jeden Agenten.
Keinen dieser Schlüssel kann ein Profil im Repository setzen.

Für ein einzelnes Projekt hat der Erststart-Bildschirm (`humanitl go` oder „New" im Startfenster der
App) neben dem Agenten ein Feld „Quelle": Es speichert die Quelle in den Projekteinstellungen, über der
`config.toml`. Ist keine Quelle gesetzt, wählt es die isolierte Installation vor, wenn der Agent nur dort installiert
ist; eine gesetzte Quelle bleibt, wie sie ist. Ein Start dieses
Projekts nimmt dann die gespeicherte Quelle und nie die andere. Ohne Projekteinstellungen gilt die
Einstellung oben.

### 2. Installieren

```sh
humanitl agents install claude                  # die aktuelle Version des Herstellers
humanitl agents install claude --version 2.1.90 # oder eine feste
```

Der Befehl fragt vorher (mit `--yes` nicht) und verbindet dann dieses Terminal mit dem
**Wartungslauf**: eine Sandbox mit den drei Garantien und dem Proxy, ohne Projekt. Ohne Halt geht
nur `downloads.claude.ai` hinaus, als Regel dieses Wartungslaufs, die mit seinem Ende geht; jede andere
Anfrage wartet auf eine Entscheidung wie in jeder Session. Der Wartungslauf lädt nur herunter: Manifest, Signatur, den
Schlüssel des Herstellers und das Programm. Der Installer des Herstellers wird nicht ausgeführt,
und in deinem `~/.local/bin` landet nichts. Nach dem Wartungslauf prüft der Hintergrunddienst den geladenen Baum,
prüft die Signatur von `manifest.json` gegen den in Humanitl festen Fingerabdruck, vergleicht den
SHA-256 des Programms mit dem Manifest und schaltet erst dann die isolierte Installation auf die neue Version. Ein
gescheiterter Wartungslauf ändert nichts.

```sh
humanitl agents status claude
```

zeigt Quelle, Version und `verified`.

### 3. Claude Code seinen Zugang geben

Claude Code bekommt seinen Zugang von Humanitl, nie aus einer Datei, die die Session schreibt: ein
Claude-Abo (nächster Abschnitt), einen API-Schlüssel von Anthropic aus der Anthropic Console oder
Adresse und Schlüssel eines Gateways. Einen API-Schlüssel auf demselben Weg wie vom Host:

```sh
humanitl config set agent.adapter claude
humanitl llm key set          # liest den Anthropic-API-Schlüssel von stdin
```

Der Schlüssel liegt im Schlüsselbund des Systems (oder, wo es keinen gibt, in einer Datei `0600`),
nie in der Konfigurationsdatei. Jede Session bekommt ihn als Datei in der Sandbox; ein kleiner
Starter vor `claude` legt ihn in `ANTHROPIC_API_KEY`, sodass er in keiner Kommandozeile steht. Ohne
`llm.endpoint` spricht Claude Code mit `api.anthropic.com`. Für ein Gateway speicherst du es als
Server (`humanitl llm server add NAME URL --model MODELL --use`, danach `humanitl llm key set
--server NAME`): Claude Code bekommt dann `ANTHROPIC_BASE_URL`, den Schlüssel als
`ANTHROPIC_AUTH_TOKEN` und das erste Modell als `ANTHROPIC_MODEL`. So oder so geht der
Inferenz-Endpunkt ohne Halt hinaus ([SECURITY 5.1](../SECURITY.md#51-the-llm-passthrough)).

Zu `api.anthropic.com` gehen zwei weitere Anfragen ohne Halt hinaus: Claude Code prüft
`https://api.anthropic.com/api/hello` und `https://platform.claude.com/v1/oauth/hello`, bevor seine
Anmeldung erscheint, und endet nach 10 Sekunden ohne Antwort. Nur diese beiden `GET`-Anfragen ohne
Query gehen durch; beide Regeln findest du auf der Regelseite, die Anfragen im Verlauf. Mit einem
Gateway oder unter `llm.cloud = "block"` gibt es die Regeln nicht, und eine Sperre von dir geht vor
([SECURITY 5.1](../SECURITY.md#the-connection-checks-of-claude-code-360)). Alles andere, auch die
Schritte einer Anmeldung in der Session, wartet auf deine Entscheidung.

<a id="with-a-claude-subscription"></a>
#### Mit einem Claude-Abo

```sh
humanitl agents login claude
```

Die Anmeldung ist ein Wartungslauf des isoliert installierten Programms, ohne Projekt. Er startet
`claude setup-token`, das laut Hersteller dieselbe Anmeldung im Browser öffnet wie `/login` und ein
OAuth-Token ausgibt, das ein Jahr gilt. Nur die Anmeldehosts (`claude.ai`, `claude.com`,
`platform.claude.com`, `sso.claude.com`) gehen ohne Halt hinaus, als Regeln dieses Anmeldelaufs. Aus der
Sandbox öffnet sich kein Browser: Die Adresse steht als Text zum Kopieren im Terminal des Anmeldelaufs
(`--open` öffnet sie auf diesem Rechner), und einen Code, den der Browser zeigt, fügst du dort ein.

Der Hintergrunddienst liest die Ausgabe des Anmeldelaufs mit, erkennt genau ein Token und legt es im
Schlüsselbund des Systems ab (oder, wo es keinen gibt, in einer Datei `0600`), unter einem eigenen
Eintrag (`humanitl/agent-claude-signin`). Das Terminal zeigt das Token ab dem ersten Zeichen nach
seinem Präfix `sk-ant-oat01-` maskiert; es steht in keiner Log-Zeile, keinem Befund, keinem Eintrag
des Audit-Logs und keiner Konfigurationsdatei. Ein Anmeldelauf, der kein Token, zwei verschiedene oder eines
außerhalb seiner Form ausgibt, speichert nichts und antwortet mit `AGENT_014` samt Ursache. Das
Terminal des Anmeldelaufs ist breit genug für jedes Token und behält seine Breite; kommt ein Token
trotzdem über Zeilen oder durch eine Steuerfolge des Terminals geteilt, bleibt auch der Rest
maskiert und nichts wird gespeichert, weil das Token abgeschnitten sein kann: Melde dich erneut an
oder hinterlege einen API-Schlüssel mit `humanitl agents key set claude`.

```sh
humanitl agents status claude   # sign-in: signed in with a subscription, until 2027-12-13
humanitl agents logout claude   # entfernt das Token; die nächste Session startet ohne es
```

Jede Session von Claude Code bekommt das Token dann wie einen API-Schlüssel: als Datei in der
Sandbox, die der Starter vor `claude` in `CLAUDE_CODE_OAUTH_TOKEN` legt; es steht in keiner
Kommandozeile und nicht im Konfigurationsordner der Session. Ein Gateway (`llm.endpoint`) oder ein
API-Schlüssel, den du hinterlegt hast, `agents.claude.api_key_ref` oder `llm.api_key_ref`, geht vor:
Dann bekommt die Session diesen und nicht das Token, und `agents status` sagt es. Der Status zählt
das Jahr ab dem Tag der Speicherung und nennt das Datum 30 Tage vor dem Ablauf; dann meldest du
dich erneut an. Laut Hersteller kann ein solches Token keine Remote-Control-Sessions starten und
keine claude.ai-Konnektoren holen.

Das Token gilt ein Jahr, und eine Session, die es hält, kann es kopieren und so lange außerhalb von
Humanitl benutzen; `logout` entfernt es aus Humanitl, nicht beim Hersteller
([SECURITY 5.7](../SECURITY.md#57-the-credential-file-of-an-agent-installed-in-isolation)). Unter
macOS wird der Anmeldelauf wie jeder Wartungslauf abgelehnt (`AGENT_015`); dort nimmt Claude Code
einen API-Schlüssel (`humanitl agents key set claude`). Unter `llm.cloud = "block"` wird die
Anmeldung abgelehnt (`LLM_014`).

### 4. Starten, zweimal

```sh
cd ~/projects/example
humanitl go
```

Der erste Start von Claude Code mit einem Anbieter außerhalb dieses Rechners fragt einmal, ob das
gewollt ist (Cloud-Inferenz); die Antwort gilt für diesen Agenten und Anbieter. Dann startet Claude
Code isoliert installiert, in einer Session mit Arbeitskopie. Starte es noch einmal: Humanitl fragt nicht erneut
nach dem Hinweis und gibt jeder Session den Schlüssel aus seinem Schlüsselbund, sodass für den
Zugang keine Anmeldung nötig ist. Belegt ist das in der CI mit einem Stellvertreter-Programm für
den Weg mit API-Schlüssel und Gateway (siehe [Was die CI belegt](#what-ci-proves)); was ein echtes
Claude Code bei einem Start mit leerem Konfigurationsordner von sich aus fragt, ist noch nicht
gemessen (siehe unten).

Jede Session arbeitet auf ihrer eigenen Kopie der Konfiguration der isolierten Installation; was der Agent dort
schreibt, geht mit der Session. Eine Einstellung, die bleiben soll, geht über `humanitl agents
config claude`: Der Agent läuft auf einer Kopie, du siehst jede geänderte Datei mit den
hervorgehobenen Schlüsseln, die Befehle ausführen (`hooks`, `apiKeyHelper`, `statusLine`,
`mcpServers`, `env` und weitere), und erst deine Bestätigung übernimmt sie. Eine
Datei, die weder JSON noch TOML ist oder sich nicht lesen oder auswerten lässt, steht als nicht
geprüft in der Liste.

Was ein echtes Claude Code beim allerersten Start mit API-Schlüssel und leerem
Konfigurationsordner zeigt, und ob sich das in jeder frischen Kopie wiederholt, ist noch nicht
gemessen; das macht der gemeinsame Probedurchgang (HUM-553). Die CI belegt den ganzen Weg mit einem
Stellvertreter-Programm an Stelle von Claude Code (unten).

### 5. Aktualisieren, zurück, entfernen

```sh
humanitl agents update claude                   # die aktuelle Version des Herstellers
humanitl agents update claude --version 2.1.90  # zurück auf eine Version, die die isolierte Installation noch hält, ohne Wartungslauf
humanitl agents remove claude                   # die ganze isolierte Installation: Programm, Konfiguration, Anmeldung
```

Ein Wartungslauf zur Zeit, und nur, solange keine Session im Hintergrunddienst läuft (`CLI_005`). `remove`
fragt vorher und wird abgelehnt, solange eine Session oder ein Wartungslauf die isolierte Installation nutzt
(`AGENT_018`); die Einstellung der Quelle bleibt, wie sie ist.

**Aktuell halten (GitHub #203).** `humanitl agents status --check` (oder „Nach Updates suchen" im Abschnitt
Agenten und in der geführten Einrichtung) fragt den Anbieter jedes installierten Agenten einmal nach seiner
aktuellen Version, an derselben Adresse, die seine Installation fragt, nur nach der Version, und zeigt
`version: 2.1.0, newer: 2.2.0`. Von sich aus geht nichts hinaus, bis du es einschaltest:

```sh
humanitl config set agents.auto_update notify   # höchstens einmal am Tag je installiertem Agenten, nur angezeigt
humanitl config set agents.auto_update install  # installiert auch, nur solange keine Session läuft
humanitl config set agents.claude.auto_update off   # je Agent
```

Mit `install` startet der Hintergrunddienst denselben Wartungslauf wie `humanitl agents update`, genau auf die
Version, die die letzte Prüfung nannte, und nur, solange keine Session läuft und keine den Agenten hält. Eine
laufende Session behält ihre Version; die nächste startet die neue; die vorige Version bleibt für
`agents update --version`. Ein fertiges Update ist eine ruhige Zeile im Startfenster und in `agents status`; ein
gescheitertes zeigt seine Ursache und „Erneut versuchen", und die alte Version läuft weiter. Der Agent
aktualisiert sich nie selbst. Die Antigravity-CLI nennt keine eigene Version und wird nicht geprüft.

## Was die isolierte Installation schützt

- **Kein Agent auf dem Host.** Das Programm liegt unter `$XDG_DATA_HOME/humanitl/agents/<id>/`, im
  Besitz des Nutzers des Hintergrunddienstes, Ordner `0700`, Dateien `0600` oder `0700`, geprüft bei jedem
  Öffnen (`AGENT_013`). Es läuft nur in einer Sandbox.
- **Eine geprüfte, angeheftete Version.** Für Claude Code prüft der Hintergrunddienst die Signatur des
  Herstellers mit dem `gpg` des Hosts und den SHA-256 des Programms. Codex signiert nichts; dort
  prüft der Hintergrunddienst seine eigene Kopie der Prüfkette des Herstellers: Die Release-Metadaten nennen den
  SHA-256 von `codex-package_SHA256SUMS`, diese Liste den SHA-256 des Paketarchivs. Für diese Prüfkette
  bürgt TLS zu `releases.openai.com`, dasselbe Vertrauen wie beim Installer des Herstellers.
  OpenCode veröffentlicht beides nicht; dort prüft der Hintergrunddienst die Release-Metadaten von GitHub: Das
  Release muss unveränderlich sein, und das Archiv muss den SHA-256 haben, den GitHub dafür nennt.
  Dieser Anker ist schwächer: Der SHA-256 ist der von GitHub, beim Hochladen berechnet, nicht der
  des Herstellers (ADR-0023, Nachtrag 2026-11-27). Die
  Session bindet den aufgelösten Versionsordner nur lesbar ein, nie den Verweis `current`, sodass
  ein Update nie eine laufende Session ändert.
- **Aus einer Session bleibt nichts in der isolierten Installation.** Eine Session bekommt eine
  schreibbare Arbeitskopie der Konfiguration der isolierten Installation, die mit ihrem Ende
  gelöscht wird. Zurück in die isolierte Installation darf nur die
  eine Zugangsdatei, die der Adapter erklärt, und nur über den Wächter der Rückschrift (nächster
  Punkt). Claude Code erklärt keine: Seine Anmeldung mit Abo ist ein Token, das der
  Hintergrunddienst hält (GitHub #191), also geht gar nichts in seine isolierte Installation zurück.
- **Der Wächter der Rückschrift.** Wo ein Adapter das Format seiner Zugangsdatei erklärt, liest
  der Hintergrunddienst genau diese Datei mit `O_NOFOLLOW`, höchstens 64 KiB, prüft jeden Schlüssel gegen das
  Format, lehnt ein Token ab, das älter ist als das gespeicherte, lehnt **ein anderes Konto** ab
  (nur ein Anmeldelauf, den du startest, kann das Konto ändern), schreibt seine eigene
  Serialisierung atomar und protokolliert jedes Ergebnis nur mit SHA-256
  (`agent.credential_writeback`). `agents.<id>.credential_writeback = false` schaltet die
  Rückschrift ab.
- **Ein Weg zum Agenten.** Mit `depot` wird eine Session abgelehnt, die eine Host-Kopie des
  Agenten nennt, über einen Pfad, einen Wrapper oder eine Einbindung (`AGENT_017`), und die
  bekannten Installationsorte des Hosts sind in der Sandbox verdeckt.

## Was die isolierte Installation nicht schützt

- **Dein Projekt.** Die isolierte Installation umfasst Programm und Konfiguration des Agenten, nicht `/work`. Was
  der Agent ins Projekt schreibt, bleibt dort wie in jeder Session; eine Session mit Arbeitskopie lässt dich
  es prüfen, bevor es übernommen wird
  ([SECURITY 5.2](../SECURITY.md#52-the-project-folder-work)).
- **Dein eigener Nutzer auf dem Host.** Die isolierte Installation besteht aus Dateien deines Nutzers. Jeder andere
  Prozess, der als du läuft, kann sie ändern wie jede Datei in deinem Home
  ([SECURITY 5.6](../SECURITY.md#56-other-known-limits),
  [außerhalb des Umfangs](../SECURITY.md#out-of-scope)). Die isolierte Installation hält den Agenten vom Host
  fern; sie hält den Host nicht von der isolierten Installation fern.
- **Ein Seitenkanal über die Zugangsdatei.** Innerhalb ihres Formats gehört die Zugangsdatei der
  Session: Eine kompromittierte Session kann ein Token desselben Kontos schreiben, das nicht
  funktioniert, oder eines, das ein paar Bytes für die nächste Session trägt. Das ist ein
  verdeckter Kanal zwischen Sessions desselben Agenten, begrenzt durch das Format und 64 KiB,
  sichtbar im Audit-Log und geschlossen mit `credential_writeback = false`, um den Preis einer neuen
  Anmeldung, wenn das Token abläuft
  ([SECURITY 5.7](../SECURITY.md#57-the-credential-file-of-an-agent-installed-in-isolation)).
- **Das Konto, das ein Anmeldelauf speichert.** Der Wächter vergleicht Konten nur mit der
  gespeicherten Datei: Eine Session, die ein anderes Konto schreibt, wird abgelehnt (`AGENT_016`),
  aber ein Anmeldelauf, den du startest, darf jedes Konto speichern, weil eine Anmeldung genau dafür
  da ist.
- **Parallele Sessions mit wechselndem Token.** Zwei Sessions, die dieselbe Anmeldung bei einem
  Anbieter erneuern, der sein Refresh-Token bei jeder Nutzung tauscht, können einander das Token
  ungültig machen; dann meldest du dich neu an.
- **Die Zugangsdatei auf der Platte.** Sie liegt unverschlüsselt in der isolierten Installation, `0600`, wie die eigene
  Datei des Herstellers auf dem Host. Verschlüsselung mit einem Schlüssel aus dem Schlüsselbund ist
  geplant (HUM-523).
- **Eine absichtliche Kopie.** Die Sperre der Firma hält Humanitl davon ab, einen Host-Agenten zu
  starten. Gegen jemanden, der ein Agenten-Programm an einen Pfad kopiert, den kein Rezept nennt,
  schützt sie nicht.
- **Inferenz.** Die isolierte Installation ändert, woher das Programm kommt, nicht, wohin seine Anfragen gehen.
  Alles, was der Agent an sein Modell schickt, geht wie bisher über die Durchreiche hinaus.

## Sperre der Firma

ADR-0023 lässt deine Firma die Quelle auf `depot` sperren, je Agent oder für alle; eine
Sperre darf nur `depot` nennen, nie `host` (`AGENT_010`). Solange gesperrt ist, lehnen `humanitl
agents source`, `humanitl config set`, die Einstellungen in der App und jeder andere Weg, die Quelle
zu schreiben, `host` gleichermaßen ab, App und CLI zeigen die Einstellung als von der Firma
festgelegt, und die Installationsorte des Hosts sind in jeder Session verdeckt. Der Auflöser und
jeder Schreibweg nehmen die Sperre schon als Eingabe. **Die Vorgabedatei selbst gibt es noch nicht**
(BACKLOG Abschnitt 9, Punkt 21): Bis dahin ist keine Sperre aktiv, und `depot` ist nur, was du
wählst.

## Heutige Grenzen

- **Anmeldung von Claude Code.** Der Hersteller dokumentiert weder die Schlüssel von
  `.credentials.json` noch, welche Felder von `.claude.json` eine Session braucht, um angemeldet zu
  starten, und Humanitl rät nie ein Format; aus keiner Session geht eine Anmeldedatei zurück. Die
  Anmeldung ist stattdessen das Token von `claude setup-token` (GitHub #191). Alles daran ist aus
  der Doku des Herstellers übernommen und nur mit einem Stellvertreter-Programm ausprobiert: Ob
  `setup-token` ohne Browser die Adresse als Text zeigt, die genaue Form des Tokens und was ein
  echtes Claude Code beim ersten Start mit dem Token und leerem Konfigurationsordner fragt, misst
  der gemeinsame Probedurchgang (HUM-553, Punkt 7).
- **Codex.** `humanitl agents install codex [--version V]` übernimmt das Paket des Herstellers
  (`codex-package-<target>.tar.gz`) ganz: `bin/codex` neben seinen Helfern, gestartet über den
  Verweis `codex -> bin/codex`, wie es der Installer des Herstellers tut (HUM-566). Der Wartungslauf prüft
  das Archiv gegen die Liste, bevor `tar` es auspackt, und der Hintergrunddienst prüft die Prüfkette noch einmal
  an seiner eigenen Kopie; die Bindung zwischen Archiv und ausgepacktem Baum ruht auf dem Wartungslauf, der
  nichts Heruntergeladenes ausführt. Ob das echte `codex` von dort läuft, und die
  Geräte-Anmeldung, misst der gemeinsame Probedurchgang (HUM-553, Punkt 4). Eine Session des isoliert
  installierten Codex liest die `config.toml`, die du mit `humanitl agents config codex` gespeichert hast,
  und darüber die Einstellungen von Humanitl: Deine eigenen gelten, und wo beide denselben Schlüssel
  setzen, gewinnt Humanitl. Humanitl setzt den Modellserver (`model_provider`, den eigenen Anbieter und mit
  `llm.models` auch `model`), `sandbox_mode = "danger-full-access"`, weil Codex' eigene Sandbox in der von
  Humanitl nicht startet, das Vertrauen des Projekts, die Datei als Ablage der Anmeldung, keinen Hintergrunddienst, dessen Unix-Socket die
  Sandbox verweigert, und keine Suche nach Updates, keine Analyse, kein Feedback. Die Einstellungen eines gewählten `profile` zählen als deine eigenen;
  `default_permissions` fällt weg, weil es `sandbox_mode` ersetzen würde. Das Ergebnis ist in der Session nur
  lesbar, und deine gespeicherte Datei ändert sich nie: Codex' eigenes „save as default" (`/model`) meldet,
  dass es nicht schreiben kann; speichere deine Einstellungen mit `humanitl agents config codex`. Eine gespeicherte Datei, die kein gültiges TOML
  ist, hält den Start des Agenten mit `AGENT_013` an (GitHub #303); ein anderer Befehl, etwa `bash`, startet mit
  einer Warnung und ohne deine gespeicherten Einstellungen. Mit eingestelltem Modellserver nutzt Codex ihn auch
  dann, wenn eine Cloud-Anmeldung gespeichert ist. Unter macOS, wo die Einweisung den Platz von `AGENTS.md`
  (Codex) und `CLAUDE.md` (Claude Code) einnimmt, steht die von dir gespeicherte in derselben Datei darunter.
  Codex liest eine `AGENTS.override.md` anstelle von `AGENTS.md`: Hast du eine gespeichert, erreicht die
  Einweisung Codex dort nicht.
- **Antigravity CLI.** Der Adapter ist da (HUM-517). `agy` legt seine Anmeldung im Schlüsselbund
  des Systems ab, und der Schlüsselbund des Hosts kommt nie in eine Sandbox; isoliert installiert läuft es
  deshalb nur mit einem Gemini-API-Schlüssel (`humanitl llm key set`), und `humanitl agents login
  agy` antwortet mit `AGENT_014`. Ein geprüftes Rezept gibt es nicht (entschieden in HUM-566): Das
  Manifest des Herstellers nennt die aktuelle Version, und nichts holt eine gewählte; es zeigt auf
  das Programm unter `storage.googleapis.com`, einem Host aller Cloud-Storage-Buckets; und die
  einzige Prüfung ist ein SHA-512 in demselben unsignierten Manifest. Seit GitHub #202 führt
  `humanitl agents install agy` stattdessen das Installationsskript des Herstellers im Wartungslauf
  aus, über TLS vertraut wie die Anleitung des Herstellers; `--version` wird abgelehnt, weil das
  Skript nur die aktuelle Version des Herstellers installiert. Ein Konfigurationslauf antwortet ebenfalls mit
  `AGENT_015`: Keine Variable verlegt `~/.gemini` von `agy`, also trägt die isolierte Installation nur das Programm,
  und jede Session schreibt ihre Einstellungen neu.
- **OpenCode.** `humanitl agents install opencode [--version V]` übernimmt das Release-Archiv
  (`opencode-<ziel>.tar.gz`, unter macOS `.zip`) von `github.com/anomalyco/opencode/releases` und
  behält das eine Programm `opencode` von dessen oberster Ebene (#110). Installiert werden
  OpenCode 1.x und 2.x; ohne `--version` nimmt der Wartungslauf das neueste Release, nie eine
  Vorabversion. Eine Fassung ab 3 beendet den Wartungslauf vor jedem Download mit einer Meldung, die die
  Fassung und den unterstützten Bereich nennt; dann mit `--version` ein Release 1.x oder 2.x
  wählen (#266). Unter x86_64 nimmt er den Build `baseline`, der auf jeder
  x86_64-CPU läuft. Geprüft wird gegen den Digest, den GitHub für ein unveränderliches Release
  nennt, einen schwächeren Anker als Signatur oder Liste des Herstellers. OpenCode hält seine
  Anmeldungen in `auth.json` in seinem Datenverzeichnis, also ist die Kopie der isolierten Installation sein
  `XDG_DATA_HOME` und die Zugangsdatei `opencode/auth.json`; die eigene Konfiguration des Adapters
  (`XDG_CONFIG_HOME/opencode`, `OPENCODE_CONFIG`) wird wie bei einer Installation auf dem Host
  geschrieben. **Anmeldungen:** `humanitl agents login opencode` startet `opencode auth login`
  im Terminal des Anmeldelaufs; wähle einen Provider und füge seinen Schlüssel ein (die eigene
  Browser-Anmeldung eines Providers erreicht Hosts, die das Rezept nicht nennt, und sie warten wie
  jede Anfrage auf eine Entscheidung). Nur dieser Anmeldelauf speichert `auth.json` und fügt einen Provider hinzu.
  Eine Session erneuert, was gespeichert ist (ein aufgefrischtes OAuth-Token geht über den Wächter
  zurück), fügt aber nie einen Provider hinzu und entfernt keinen: Ein `/connect` in einer Session
  gilt nur für diese Session, und an ihrem Ende lehnt der Wächter die Datei ab (`AGENT_012`, „the
  file holds other entries than the stored one … a new provider comes only through a login
  run"), die gespeicherten Anmeldungen bleiben, wie sie waren. Füge den Provider stattdessen mit
  `humanitl agents login opencode` hinzu. Der Wächter prüft `auth.json` gegen das Schema von
  OpenCode: jeder Eintrag ein Provider mit `type` `oauth`, `api` oder `wellknown` und genau den
  Schlüsseln dieser Art; jede andere Art und jeder andere Schlüssel wird abgelehnt. **OpenCode 2**
  (#266) hält seine Anmeldungen in seiner Datenbank `opencode.db`, nicht in `auth.json`, und liest
  `auth.json` nur einmal, wenn es eine neue Datenbank anlegt. Ein Anmeldelauf ab Version 2 startet
  deshalb `opencode auth login` und danach `opencode auth export` mit der Ausgabe in eine Datei der
  Kopie (Modus `0600`, nie im Terminal sichtbar); Humanitl liest diese Datei einmal, entfernt sie
  und schreibt `auth.json` in der Form oben, die der Wächter wie gewohnt prüft. Von mehreren
  Zugängen zu einem Provider bleibt der aktive, also ersetzt eine zweite Anmeldung mit neuem
  Schlüssel den gespeicherten. Ein Zugang, den `auth.json` nicht tragen kann (einer, den OpenCode
  nicht selbst verwaltet, eine OAuth-Anmeldung mit eigener Anmeldemethode oder eigenen Metadaten),
  behält den gespeicherten Eintrag seines Providers unverändert, wenn es einen gibt; sonst lässt er
  die Anmeldung mit `AGENT_014` scheitern, das den Provider nennt, und gespeichert wird nichts. Jede Session beginnt mit einer frischen Datenbank, die das gespeicherte `auth.json`
  übernimmt. Mit eingestelltem Modellserver bietet OpenCode 1.x nur dessen Modelle an: Eine gespeicherte
  Anmeldung bei einem Provider bleibt gespeichert und bringt keine eigenen Modelle mit (#304).
  Die Ausnahme ist GitLab: Mit dessen gespeicherter Anmeldung fragt OpenCode beim Start bei GitLab nach
  Modellen, und diese Anfrage wartet auf deine Entscheidung. Die Namen der gespeicherten Anmeldungen liest
  Humanitl nur beim Start; eine Vorschau (`humanitl sandbox argv`) zeigt die Datei mit ihnen deshalb nicht. Ohne
  Modellserver hält eine Session mit `LLM_012` an, bevor OpenCode startet; mit `humanitl config set
  agents.opencode.inference own` nutzt OpenCode seine eigenen Provider, und eine Anfrage an einen anderen als
  OpenCode Zen wartet auf deine Entscheidung. Ein Token, das OpenCode 2 in einer Session auffrischt, und ein Provider, den es dort
  hinzufügt, bleiben in der Datenbank dieser Session und gehen nicht zurück. **Kein
  Konfigurationslauf:** `humanitl agents config opencode` antwortet mit `AGENT_015`, weil die
  Kopie das Datenverzeichnis von OpenCode ist (Sessions, Logs, der Cache des Modellkatalogs), nicht
  seine Konfiguration. Quellen, gelesen am
  2026-11-27: `install`, `packages/core/src/global.ts`, `packages/opencode/src/auth/index.ts` und
  `packages/core/src/flag/flag.ts` und `packages/opencode/src/cli/cmd/providers.ts` des
  Herstellers beim Tag `v1.19.6`
  (`github.com/anomalyco/opencode`, Commit `f4e363c`) und die REST-Dokumentation von GitHub zu
  Releases (`immutable`, `assets[].digest`).
- **pi** installiert über sein npm-Paket im Wartungslauf (GitHub #202), ohne eigene Prüfung von
  Humanitl; die Version ist die aus der `package.json` des Pakets.
- **Das Installationsskript des Herstellers für die anderen.** `agents.<id>.install = "vendor-script"`
  (`humanitl config set`, im Profil im Repository gesperrt) lässt Claude Code, Codex oder OpenCode
  über den eigenen Installer des Herstellers statt über das geprüfte Rezept installieren. Er läuft nur
  im Wartungslauf, mit eigenem leerem Home; die Profildateien der Shell, die er ändert, werden nie
  übernommen, und `humanitl agents status` nennt, woran jede Installation hängt („Signatur geprüft",
  „Prüfsummen geprüft", „Release-Digest geprüft" oder „Installationsskript des Herstellers, über TLS
  vertraut wie die Anleitung des Herstellers").
- **Backends.** Die Stufe „Eigener Kernel" lehnt die Session eines isoliert installierten Agenten ab; Seatbelt (macOS) und die
  Stufe „Eigener Kernel" lehnen Installations-, Update-, Anmelde- und Konfigurationsläufe ab (`AGENT_015`).
- **Ein Wartungslauf zur Zeit**, und nur, solange keine Session im Hintergrunddienst läuft (`CLI_005`).

## Was die CI belegt

`daemon/crates/ipc/tests/depot_maintenance.rs` fährt den ganzen Weg in einer echten Sandbox hinter dem
echten Proxy, ohne dass etwas den Rechner verlässt: die Quelle über den RPC umgeschaltet,
`install claude --version 2.1.90` mit dem eigenen Rezept von Humanitl für Claude Code gegen einen
Stellvertreter von `downloads.claude.ai` (ein Stellvertreter-Programm und ein Manifest, signiert
mit einem Schlüssel des Tests, geprüft vom `gpg` des Hosts; nur der Fingerabdruck unterscheidet
sich vom echten Rezept), zwei Sessions nacheinander, die
über `ANTHROPIC_BASE_URL` mit dem gespeicherten Schlüssel einen Stellvertreter-Endpunkt erreichen
und nie bei der Anmeldeabfrage des Stellvertreters landen, jede auf einer frischen Kopie der
Konfiguration, danach `remove claude`, nach dem keine Datei namens `claude` mehr unter dem Home des
Tests liegt und die Ordner seines `PATH` halten, was sie vorher hielten. Die Anmeldung mit Abo läuft
dort mit einem Stellvertreter für `claude setup-token`, der eine Adresse zeigt, auf eine eingefügte
Zeile wartet und ein Token ausgibt: Zwei verschiedene Tokens speichern nichts, eines wird
gespeichert und von `agents status` genannt, und die nächste Session findet `CLAUDE_CODE_OAUTH_TOKEN`
gesetzt, während das Token in keiner Kommandozeile des Rechners, keiner anderen Variable, keiner
Datei ihres Konfigurationsordners, keiner Log-Zeile und keinem Eintrag des Audit-Logs steht; nach
`agents logout claude` startet die nächste Session ohne es. Ein echtes Release, seine echte Signatur
und eine echte Abo-Anmeldung gehören nicht zur CI.

### Jeder Agent, und eine frische Maschine

`daemon/crates/ipc/tests/agent_contract.rs` geht jeden Agenten, den das Register der Adapter kennt,
nie eine Liste von Hand, mit einem Stellvertreter in seiner Form
(`tests/agent-contract/stand-ins/<id>.sh`): die Installation in Isolation über das
Installationsskript des Anbieters unter der Adresse des echten Rezepts, die Anmeldung in der
erklärten Form (ein eingefügter Code mit Token für Claude Code, ein Gerätecode für Codex, Anbieter
und Schlüssel im Terminal der Anmeldung für OpenCode), zwei Sessions nacheinander ohne neue Anmeldung,
die jede das Briefing, den Zugang oder Schlüssel, den Ordner der Kopie und die Schalter gegen das
Selbst-Update finden, danach eine Session mit dem eigenen Schlüssel des Agenten und eine mit seinen
eigenen Anbietern, wo er sie erklärt, und eine nach `humanitl agents logout`, die keine Anmeldung
findet. Jeder Stellvertreter meldet, was er an der Stelle des echten Agenten gelesen hat, als
Prüfsumme; Schlüssel, Code der Anmeldung, die Markierung in der Kopie und die Entscheidungsfrist,
die das Briefing nennt, sind bei jedem Testgang zufällig, ein Stellvertreter, der nur behauptet,
fällt durch. Ein Agent im Register ohne Stellvertreter oder mit einer erklärten Fähigkeit, die sein Stellvertreter nicht abdeckt, lässt den Test scheitern.

Der Job `clean-machine` installiert das Paket desselben Commits auf einem frischen Debian stable
und einem frischen Ubuntu LTS, ruft `humanitl doctor` als gewöhnlicher Nutzer und geht denselben
Vertrag durch Hintergrunddienst und Kommandozeile des Pakets, mit echtem `npm` für die Agenten,
deren Anbieter ein npm-Paket ausliefert (`tests/agent-contract/clean-machine/`). Er läuft in
Containern, deren seccomp-, AppArmor- und `/proc`-Masken von Docker aufgehoben sind, weil sie die
Nutzer-Namensräume verbieten, die die Sandbox braucht; der Kernel ist der des CI-Läufers.

### Was der Vertragstest belegt und was der Durchgang misst

Die Stellvertreter antworten so, wie die Dokumentation der Anbieter es von den echten Agenten
sagt; keiner ist ein echter Agent, und zur Testzeit wird nichts geladen. Was ein echter Agent beim
ersten Start fragt, ob eine zweite Session ohne diese Fragen startet und ob seine echte Anmeldung
so endet wie die seines Stellvertreters, misst der Durchgang mit dem Eigentümer (HUM-553, Punkt 8):
je Agent ein Gang mit dem echten Programm. Seine Ergebnisse kommen mit Datum und Version hierher;
wo ein echter Agent anders antwortet, ändern sich sein Stellvertreter und der Test mit ihm. Bis
dahin behauptet hier nichts mehr, als die Stellvertreter zeigen.
