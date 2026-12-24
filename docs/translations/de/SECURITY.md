---
source: SECURITY.md
source-sha256: 3c3e8ab74c365b5ac98cf44ebced0dfad894fc4df5e9003799161e9fa6f40595
lang: de
---
# Sicherheit

Applies to: Humanitl 0.1

Dieses Dokument erklärt, warum ein Agent unter Humanitl das Netzwerk nicht unbemerkt erreichen
kann, wo diese Aussage endet und wie du beides selbst prüfst. Es richtet sich an zwei Leser: an
Fachleute ohne Sicherheitshintergrund, die wissen wollen, worauf sie sich verlassen können, und
an Prüfer, die jede Behauptung an einem Befehl oder einer Datei nachprüfen. Wer was angreift,
beschreibt [`THREAT-MODEL.md`](THREAT-MODEL.md); dieses Dokument beschreibt die Mechanismen.

Wo dieses Dokument und der Code sich widersprechen, hat der Code recht und dieses Dokument einen
Fehler. Die seccomp-Regeltabelle, das Sandbox-Profil und das Konfigurationsschema sind die
Quellen; die Stellen, die sie zitieren, werden durch Tests geprüft (`security_doc_mentions_syscalls` in
`daemon/bin/humanitl-shim/src/seccomp.rs`, die erzeugte [`CONFIG.md`](CONFIG.md)).

## 1. Die Aussage

> Die Sandbox hat kein Netzwerk-Interface, es gibt keinen Weg nach draußen, und der Kernel
> verweigert jede Socket-Familie außer Loopback-TCP. Ihre einzigen Wege hinein und hinaus sind
> der Projektordner `/work` und genau ein Unix-Socket zum Proxy. Jedes Byte auf diesem
> Socket ist entweder eine HTTP-Anfrage, die du freigegeben hast, oder ein Aufruf an den
> erklärten LLM-Host, und beides wird aufgezeichnet.

„Die du freigegeben hast" heißt: du, in dem Moment, in dem die Anfrage auf deine Entscheidung wartete, oder
vorab durch eine Regel in deinem Regelwerk (deine eigenen Regeln oder die mitgelieferten, die
du eingeschaltet gelassen hast). Die Freigabe bestimmt, was der Proxy zum Ziel weiterleitet.
Anfragen, auf die eine `allow`-Regel passt, und Aufrufe an den erklärten LLM-Host gehen hinaus,
ohne auf eine Entscheidung zu warten. „Beides wird aufgezeichnet" gilt, solange der Recorder arbeitet: Während eines
Ausfalls der Aufzeichnung (HUM-250) läuft der Verkehr unaufgezeichnet weiter, und jeder Client
erfährt das ([Abschnitt 5.6](#56-other-known-limits), Punkt 12). In den Wartungssessions isoliert
installierter Agenten (Installation, Update, Anmeldung, Konfiguration) heißt „aufgezeichnet" ohne
Bodies: Methode, Host, Pfad, Kopfzeilen, Status, Größen und Zeiten, aber kein Body von Anfrage
oder Antwort (#281, [Wartungssessions in der Aufzeichnung](#wartungssessions-in-der-aufzeichnung-281)). Die Aussage ruht auf
drei Garantien. Sie stehen wörtlich in der Isolationsanzeige der Anwendung (ARB-Schlüssel
`isolationCheck1` bis `isolationCheck3`) und in `BACKLOG.md` 4.1:

| # | Garantie | Geprüft durch |
|---|---|---|
| 1 | **Kein Netzwerk-Interface. Es gibt keinen Weg nach draußen.** | [Abschnitt 2](#2-guarantee-1-no-network-interface), ESC-1, ESC-3 |
| 2 | **Genau eine Tür: ein Socket, der zu Humanitl führt.** | [Abschnitt 3](#3-guarantee-2-exactly-one-door), ESC-2 |
| 3 | **Der Kernel öffnet keine neue Tür (seccomp).** | [Abschnitt 4](#4-guarantee-3-no-new-doors), ESC-1 |

Unter macOS ist die Sandbox Seatbelt statt bwrap, und die drei Garantien lauten dort anders;
[Abschnitt 12](#12-macos-seatbelt-instead-of-bubblewrap) nennt sie und was sich ändert.

### Was die Aussage nicht sagt

Sie sagt **nicht** „der Agent kann keine Daten ausleiten". Zwei Kanäle sind bewusst offen,
in der Anwendung angezeigt und in [Abschnitt 5](#5-declared-side-channels) beschrieben:

1. **Der Projektordner.** Der Agent schreibt nach `/work`. Was er dort hinterlässt, liegt
   danach auf deiner Platte, auch etwas, das später ein Mensch selbst hinausträgt.
2. **Die Verbindung zum Sprachmodell.** Der Agent schickt Code an das Modell, ohne dass jede
   Inferenz bestätigt wird. Wer den Modell-Host kontrolliert, sieht diesen Verkehr.

Die genaue Aussage lautet: Der Agent kann **über das Netzwerk** nichts ausleiten, außer durch
Anfragen, die freigegeben wurden, von einem Menschen oder durch eine Regel, und über den
erklärten LLM-Host. Der Satz „der LLM-Host gehört zur vertrauenswürdigen Basis" ist die
Bedingung, unter der alles andere gilt.

Garantie 3 heißt **nicht** „gar keine Sockets". Der Filter muss TCP über IPv4 und IPv6
erlauben, denn so erreicht der Agent den Proxy auf `127.0.0.1:3128`. Dass ein erlaubter
TCP-Socket trotzdem nirgendwohin führt, leistet der leere Netzwerk-Namespace aus Garantie 1,
nicht der Filter: Dort gibt es nur `lo`, und die Routing-Tabelle ist leer. Die drei Garantien
gelten zusammen; keine gilt allein.

### Die eigenen Erlaubnisabfragen des Agenten (HUM-308)

Agenten bringen eigene Erlaubnisabfragen mit: OpenCode fragt „allow webfetch?", bevor es eine Seite
abruft, und kann vor einem Shell-Befehl oder einer Bearbeitung fragen. In der Sandbox schaltet
Humanitl diese für das Abrufen und das Ausführen von Befehlen ab (`"webfetch": "allow"`,
`"bash": "allow"` in der mitgelieferten `opencode.json`, ebenso in `OPENCODE_PERMISSION`);
`edit` bleibt auf der eigenen Vorgabe von OpenCode, die es ohnehin ohne Erlaubnisabfrage erlaubt.
pi 1.4.0 hat keine solchen Erlaubnisabfragen. Keine der Garantien oben ruht auf diesen Erlaubnisabfragen,
und sie abzuschalten schwächt keine davon:

- **Sie sind keine Grenze.** Die Erlaubnisabfrage läuft im Prozess des Agenten, der auf der nicht
  vertrauenswürdigen Seite von B1 sitzt ([`THREAT-MODEL.md`](THREAT-MODEL.md#trust-boundaries)).
  Ein gesteuerter oder kompromittierter Agent fragt nicht; eine Anfrage, die er trotzdem
  schickt, wartet am Proxy genauso auf eine Entscheidung.
- **Die Netzwerkfrage wird einmal gestellt, an der Tür.** Jede Anfrage geht nur durch den
  Proxy hinaus und wird dort freigegeben, durch eine Regel oder durch dich. Eine zweite
  Erlaubnisabfrage vor derselben Anfrage würde dich zweimal nach einer Entscheidung fragen und dir
  beibringen, durchzuklicken.
- **Shell und Bearbeitungen bleiben in der Sandbox.** Befehle laufen unter denselben Namespaces
  und demselben Filter; Schreibzugriffe, die die Session überdauern, erreichen nur `/work`
  ([Abschnitt 5.2](#52-the-project-folder-work)), das du danach in der Zusammenfassung der
  Session prüfst, dazu jedes `mounts.extra_rw`, das ein Profil erklärt, und eingerichtete
  Paket-Caches ([Abschnitt 5.5](#55-package-caches)). `/tmp` und das Home des Agenten sind ein
  `tmpfs` und enden mit der Session. Die Berechtigungen `websearch` und `external_directory`
  bleiben verboten. Unter Linux, mit OpenCode 2.0.29 oder neuer, setzt die verwaltete Konfigurationsdatei
  beide Verbote für jeden Agenten durch. In OpenCode 1 und unter macOS sind die Berechtigungen eine
  Vorgabe, keine Sperre. In jeder
  Version sind die Sandbox und der Proxy die Grenze.

Was beim Agenten bleibt, ist die Frage, die er zu seiner eigenen Arbeit noch stellen darf, etwa
die Erlaubnisabfrage von OpenCode, bevor es eine `.env`-Datei liest oder nachdem derselbe Aufruf
dreimal wiederholt wurde. Keine davon ist eine Netzwerkentscheidung, und beide bleiben auf der
Vorgabe von OpenCode.

### Erweiterungen von Drittanbietern für Agenten (HUM-309)

Mit `agents.pi.options.web_access` (vor GitHub #199 `agent.pi.web_access`, ein Name, der weiter
wirkt) auf `auto` (der Vorgabe) oder `on` lädt pi das npm-Paket
`pi-web-access`, wenn du es mit `npm install -g` installiert hast. Das ist Code von Drittanbietern, der im
Prozess des Agenten läuft. Er sitzt also wie der Agent selbst auf der nicht vertrauenswürdigen
Seite von B1 und bekommt kein Recht, das der Agent nicht hat: dieselben Namespaces, derselbe
seccomp-Filter und dieselben Mounts; sein Verzeichnis liegt in einem schreibgeschützten Mount
(normalerweise `/usr`); er geht nur durch den Proxy hinaus, und über jede Anfrage, die er
stellt, entscheidet eine Regel, oder sie wartet, wenn keine Regel entscheidet, auf deine Entscheidung wie jede andere (gemessen: ein Abruf kam am Proxy als `CONNECT` an). Sein eigener
SSRF-Schutz ist angewiesen, die Namensauflösung dem Proxy zu überlassen (`ssrf.trustEnvProxy`),
weil die Sandbox keinen Resolver hat; das ändert keine Garantie, denn der Proxy ist ohnehin die
einzige Tür. Kein API-Schlüssel eines Suchanbieters erreicht die Sandbox. Was die Aussage nicht
abdeckt, ist das, was du installierst: Humanitl prüft das Paket nicht, eine bösartige Version
kann also in der Sandbox tun, was ein gesteuerter Agent dort tun könnte.
`agents.pi.options.web_access = "off"` hält es draußen, und ein Profil im Repository kann das
unter keinem der beiden Namen umschalten.

### Isoliert installierte Agenten (HUM-518, ADR-0023)

Ohne Opt-in kommt der Agent vom Host: Der Adapter findet sein Programm im `PATH` des Hintergrunddienstes oder in
den Programmordnern des Nutzers, und der Hintergrunddienst bindet diese eine native Datei nur lesbar ein
(HUM-278). Mit `agents.source = "depot"` oder `agents.<id>.source = "depot"` (beide im
Profil im Repository gesperrt; die Projekteinstellungen dürfen `agents.<id>.source` je Projekt setzen, nie an einer
Sperre der Firma vorbei), und immer, wenn deine Firma die Quelle auf `depot` sperrt, kommt
der Agent stattdessen aus seiner **isolierten Installation**: einer Ablage je Agent unter dem Datenordner des
Hintergrunddienstes (`$XDG_DATA_HOME/humanitl/agents/<id>/`, Ordner `0700`, Dateien `0600` bzw. `0700`, Besitzer
der Nutzer des Hintergrunddienstes), die der Hintergrunddienst bei jedem Öffnen prüft (Besitzer, Rechte, kein Symlink nach
außen; sonst `AGENT_013`). Nichts aus einer isolierten Installation läuft je auf dem Host: Status, Doctor und
Vorprüfung lesen die Version aus `manifest.json` und starten nichts.

**Einhängungen.** Eine Session mit einem isoliert installierten Agenten bekommt zwei Einhängungen des Hintergrunddienstes, die
kein Adapter hinzufügen kann: den aufgelösten Versionsordner `program/<version>/`, nie den Verweis
`current`, nur lesbar unter `/run/humanitl/agent/`, jeder Eintrag unmittelbar vor dem Einhängen mit
den Vertrauensregeln aus `locate.rs` geprüft (Besitzer, kein Schreibrecht für andere, kein Symlink
aus dem Baum); und eine Arbeitskopie von `config/` und der Zugangsdatei der isolierten Installation unter dem
Laufzeitordner der Session (höchstens 64 MiB), schreibbar unter `/run/humanitl/agent-config`, am
Ende der Session gelöscht und nach einem Absturz beim nächsten Start. Nichts, was eine Session
schreibt, bleibt in der isolierten Installation, außer der einen Zugangsdatei, und die nur über den Wächter der
Rückschrift ([Abschnitt 5.7](#57-die-zugangsdatei-eines-isoliert-installierten-agenten)). Die Stufe „Eigener Kernel" trägt isoliert
installierte Agenten noch nicht und lehnt eine solche Session mit `AGENT_015` ab.

**Ein Wächter.** Der Plan jedes Backends prüft zuerst das endgültige Kommando und die Einhängungen
der Session: ein Pfad auf dem Host, ein Wrapper oder ein Symlink auf ein Programm, das ein Adapter
als isoliert installierten Agenten erkennt, oder das Einhängen eines solchen Programms vom Host ist `AGENT_017`; der
bloße Name startet das isoliert installierte Programm. Eine Einhängung, die einen Ort des Hosts unter einen anderen
Pfad legt (`--tests-dir`, eine Einhängung der Session, das Projekt unter `/work`), darf keine solche
Host-Installation sein, enthalten oder in einer liegen; das Backend prüft das noch einmal am
geöffneten Deskriptor, so dass ein nach dem Wächter getauschter Symlink keine Einhängung erreicht.
Eine Reservierung je Agent (`agents/<id>.lock`) gilt vom Start, bis die Sandbox weg
ist; `humanitl agents remove` lehnt bis dahin ab (`AGENT_018`).

**Masken.** Eine Startprüfung hält keine Shell auf, und das Standardprofil hängt `/usr` des Hosts nur
lesbar ein. Mit `depot`, und unter der Sperre immer, legt der Launcher deshalb unter Linux über jeden
Ort, den das Rezept des Agenten als Host-Installation nennt (Claude Code: `/usr/bin/claude`,
`/usr/local/bin/claude`, `/usr/lib/node_modules/@anthropic-ai/claude-code`), eine leere, nur lesbare
Einhängung, **nur wo der Ort auf dem Host besteht** (ein fehlender wird übersprungen: dort ist nichts
zu erreichen, und unter dem nur lesbaren `/usr` lässt sich kein Einhängepunkt anlegen). Seatbelt
(macOS) kennt keine Einhängungen: dort sind die Masken ausdrückliche Verbotsregeln `file-read*` und
`process-exec` für dieselben Pfade, hinter der Regel, die Lesen außerhalb der privaten Bäume
erlaubt, denn in SBPL gewinnt die letzte passende Regel.

**Grenze der Sperre.** Die Sperre verhindert, dass Humanitl einen Agenten des Hosts startet oder in
die Sandbox bringt; gegen einen Nutzer, der ein Agentenprogramm absichtlich an einen ungelisteten Ort
kopiert, schützt sie nicht, auf seinem eigenen Rechner bestimmt er das.

**Wartungsläufe (HUM-519, HUM-563).** `humanitl agents install` und `update` laufen nie auf dem
Host. Der Hintergrunddienst startet eine eigene Sandbox mit den drei Garantien und dem Proxy, aber ohne Projekt:
Schreibbar ist nur ihr eigener Arbeitsordner neben den isolierten Installationen (`agents/.maintenance/`), eingehängt
als ihr `HOME` unter `/run/humanitl/agent-home`; ein `/work` gibt es nicht, das Sandbox-Profil gilt
ohne `mounts.extra_ro` und `mounts.extra_rw`, keine Einhängung der Session, keine isolierte Installation und
kein Programm des Hosts kommen mit, und die Host-Installationen des Agenten sind maskiert. Die
Einhänge-Politik lehnt diesen Ordner als Projekt ab wie den ganzen Datenordner; der Wächter lässt
genau den eigenen Ordner des Wartungslaufs zu, aufgelöst, und nur für eine Session, die der Hintergrunddienst als
Wartungslauf gekennzeichnet hat (sonst `SANDBOX_006`). Was der Wartungslauf ohne Halt erreichen darf: die
Hosts aus dem Rezept des Agenten, jeder mit der Doku des Anbieters als Beleg (Claude Code:
`downloads.claude.ai`, `GET` und `HEAD` über HTTPS auf Port 443), als Regeln dieser Session, die mit
dem Ende des Wartungslaufs gehen; die gespeicherten Regeln werden nie geschrieben. Für den Wartungslauf ist die
mitgelieferte Gruppe nur `rules/default.yaml`, ohne Durchreiche zum Sprachmodell und ohne Regeln
eines Profils; jede andere Anfrage wartet auf eine Entscheidung wie in jeder Session, und die eigenen Regeln des
Menschen gelten wie immer. Was der Wartungslauf nicht darf: etwas anderes als den Programmbaum übergeben,
etwas Heruntergeladenes ausführen (ein geprüftes Rezept lädt nur, der Installer des Anbieters läuft
nicht; das Installationsskript des Anbieters unten ist die eine Ausnahme)
oder sein eigenes Urteil sprechen: Der Hintergrunddienst prüft den Baum an seiner eigenen Kopie (reguläre
Dateien, Ordner, relative Verweise innerhalb, keine Sockets, FIFOs, Geräte, harten Links oder
Set-ID-Bits, höchstens 2 GiB und 50 000 Einträge), prüft das Manifest eines signierenden Anbieters mit
dem `gpg` des Hosts gegen den im Adapter festen Fingerabdruck, vergleicht die SHA-256 des Programms
damit und legt erst dann `program/<version>/` an und schaltet `current` mit einem Journal um. Wo
ein Anbieter nichts signiert, aber eine Liste von Prüfsummen veröffentlicht (Codex, HUM-566),
prüft der Hintergrunddienst stattdessen seine eigene Kopie der Prüfkette: Die Release-Metadaten nennen das
Release und den SHA-256 der Liste, die Liste den des Archivs; der Wartungslauf vergleicht das Archiv, bevor
`tar` es auspackt, und ein Baum ohne eine Datei, die das Rezept erwartet, wird abgelehnt. Das
Programm eines solchen Pakets startet über einen Verweis `<programm> -> <pfad>`, den nur der Hintergrunddienst
anlegt. Wo ein Anbieter weder Signatur noch Liste veröffentlicht, aber auf GitHub als
unveränderliches Release herausgibt (OpenCode, #110), prüft der Hintergrunddienst seine eigene Kopie der
Release-Metadaten von GitHub: Sie nennen das Release der Version, sagen `"immutable": true` und
nennen für das Archiv genau einen SHA-256, den das Archiv haben muss; ein Release, das nicht
unveränderlich ist, wird abgelehnt, und der Wartungslauf prüft dasselbe, bevor er das Archiv lädt oder
`tar` es auspackt. Ein
Wartungslauf, der mit einem Status ungleich 0 oder einer roten Garantie endet, ändert nichts. Die Version
ist angeheftet: nur `update` ändert sie, oder, wenn der Mensch `agents.auto_update = "install"` setzt
(Vorgabe `off`, im Profil im Repository gesperrt, GitHub #203), das automatische Update des
Hintergrunddienstes; es ist derselbe Wartungslauf mit denselben Prüfungen, startet nur, solange keine
Session läuft und keine die isolierte Installation des Agenten hält, und geht genau auf die Version, die
der Anbieter bei der letzten Prüfung nannte. Sessions behalten die Version, mit der sie starteten, und
die vorige Version bleibt. In
einer Session ist der Programmordner nur lesbar; ein Selbst-Update des Agenten scheitert dort mit
Absicht. *Grenzen:* Die Version eines Rezepts ohne Signatur ist das Wort des Wartungslaufs, nur auf ihre
Form geprüft; eine Liste von Prüfsummen bindet Version und Archiv an die Release-Metadaten des
Anbieters, für diese bürgt aber nur TLS zum Host des Anbieters, und an das Archiv bindet den
ausgepackten Baum der Wartungslauf, der nichts Heruntergeladenes ausführt, keine Prüfung des Hintergrunddienstes;
der Release-Digest von GitHub ist ein noch schwächerer Anker: Der SHA-256 ist der von GitHub,
beim Hochladen berechnet, keine Aussage des Anbieters; wer ein Release in das Repository des
Anbieters hochladen kann, steht dafür ein wie der Anbieter, und für die Metadaten bürgt nur TLS
zu GitHub (ADR-0023, Nachtrag 2026-11-27);
Stufe „Eigener Kernel" und Seatbelt lehnen einen Wartungslauf vorerst ab (`AGENT_015`); ein Wartungslauf
zur Zeit, und nur, solange keine andere Session läuft.
Scheitert eine Installation oder ein Update, behält der Befund `AGENT_011` das Ende der Ausgabe des
Wartungslaufs, höchstens die letzten drei Zeilen und 400 Zeichen, ohne Steuerzeichen und Escape-Sequenzen und
mit maskierten Geheimnissen, die der Hintergrunddienst kennt; derselbe Text, genauso bereinigt und
maskiert, steht im Log des Hintergrunddienstes, in der Zeile, die den gescheiterten Wartungslauf
meldet. Ein Geheimnis, das die Ausgabe selbst über zwei Zeilen bricht, wird nicht erkannt und
erscheint als zwei Stücke. Die Ausgabe einer Anmeldung oder eines Konfigurationslaufs wird nie
behalten, in keinem Befund und in keiner Log-Zeile (GitHub #188).

**Das Installationsskript des Anbieters (GitHub #202).** Wo ein Anbieter keine Prüfung anbietet, die der
Hintergrunddienst vornehmen kann (pi, die Antigravity CLI), und für jeden anderen Agenten nur, wenn der Mensch
`agents.<id>.install = "vendor-script"` setzt (im Profil im Repository gesperrt, Vorgabe `verified`),
führt der Wartungslauf das eigene Installationsskript des Anbieters aus, oder
`npm install --global --ignore-scripts` mit dem Paket des Anbieters. Es läuft nur in demselben Wartungslauf: die drei Garantien, kein
Projekt, das `/usr` des Hosts nur lesbar, ohne Halt nur die Hosts, die der Adapter dafür nennt, als
Regeln nur dieses Wartungslaufs. Es bekommt ein eigenes leeres Home im Ordner des Wartungslaufs; was es dort
schreibt, ist der Baum, den der Hintergrunddienst übernimmt, mit denselben Prüfungen wie jeder Baum, ein
relativer Verweis nur innerhalb des Baums, ein absoluter nur auf einen Ort in diesem Home, der dann
relativ wird. Die Profildateien der Shell, die es geändert hat, werden nie übernommen. Nichts davon läuft
auf dem Host, nicht einmal `--version`: Die Version kommt aus der Versionsdatei des Anbieters oder aus
der Antwort des Programms im Wartungslauf und ist, wie bei einem Rezept ohne Signatur, das Wort des
Wartungslaufs, nur auf ihre Form geprüft. Ein Skript, das `sudo` über seinen `PATH` ruft, scheitert, und die Ursache sagt
es; ruft es `sudo` über einen absoluten Pfad, scheitert es ebenso, weil im Wartungslauf nichts ein Recht hat, und seine eigene Ausgabe nennt den Grund. Status, `--json` und die geführte Einrichtung nennen, woran jede Installation hängt: „Signatur geprüft",
„Prüfsummen geprüft", „Release-Digest geprüft" oder „Installationsskript des Anbieters, über TLS vertraut wie
die Anleitung des Anbieters". *Grenzen:* Der Hintergrunddienst prüft am Download selbst nichts; was das
Programm an seinen Anbieter bindet, ist TLS zu den genannten Hosts, dasselbe Vertrauen, das die Anleitung des
Anbieters verlangt, und was diese Hosts ausliefern, läuft im Wartungslauf. Die Sandbox begrenzt, was es
erreichen und schreiben kann, nicht, was es installiert, und das installierte Programm läuft in späteren
Sessions wie jeder andere Agent.

**Anmelde- und Konfigurationslauf (HUM-520).** `humanitl agents login` und `humanitl agents config`
sind Wartungsläufe derselben Art, die statt eines Rezepts das isoliert installierte Programm starten: der
Programmordner nur lesbar, eine schreibbare Kopie von `config/` und der Zugangsdatei als
Konfigurationsordner des Agenten, der eigene Arbeitsordner als `HOME`, kein Projekt. Der Wächter
lässt in einem Wartungslauf eine Einhängung der isolierten Installation nur für den Agenten zu, den der Hintergrunddienst dafür
gekennzeichnet hat, und nur mit genau diesem Programm als Kommando. Die einzige Ausnahme ist die
Anmeldung von OpenCode 2 (#266), das seine Anmeldungen in einer Datenbank statt in der Zugangsdatei
hält: Dort darf vor dem Programm ein fester Starter von Humanitl stehen, zugelassen nur als die eigene
Konstante des Rezepts, mit dem Namen des Programms, dem Programm und genau den Anmeldewörtern, also nur
für einen Anmeldelauf. Nach der Anmeldung schreibt der Starter den Export der Zugänge von OpenCode in
die Kopie, als neue Datei mit Modus `0600`, deren Platz nichts schon belegen darf, nie über das
Terminal, und entfernt sie, wenn der Export scheitert. Der Hintergrunddienst liest sie einmal, ohne
einem Link zu folgen, nur als private Datei mit einem Link und höchstens 1 MiB, löscht sie, bevor er
sie beurteilt, und wandelt sie in `auth.json` um, das der Wächter wie jede Zugangsdatei prüft; ein
Eintrag, den die Datei nicht tragen kann, behält den gespeicherten Eintrag seines Providers oder lässt
die Anmeldung scheitern (`AGENT_014`). Zurück geht weiterhin nur die Zugangsdatei. Eine Anmeldung erreicht ohne
Halt nur die Anmeldehosts des Adapters, als Regeln dieses Anmeldelaufs; danach geht nur die Zugangsdatei
zurück, über den Wächter der Rückschrift ([Abschnitt 5.7](#57-die-zugangsdatei-eines-isoliert-installierten-agenten)), und,
wo der Adapter sie nennt, einzelne Schlüssel einer anderen Datei, die der Hintergrunddienst selbst ausliest,
gegen ihre erklärte Form prüft (zusammen höchstens 64 KiB, aus einer Datei von höchstens 4 MiB, über
die auch das Zusammenführen nicht hinauswachsen darf) und erst in seine eigene Kopie schreibt, wenn
Zugangsdatei und Schlüssel alle bestanden haben; scheitert das Schreiben der Schlüssel, kommt die
frühere Anmeldung unter derselben Sperre zurück, eine Anmeldung gilt ganz oder gar nicht (ein Agent, der Kontozustand
neben `mcpServers` in einer Datei hält, bekommt diese Datei nie übernommen). Jede andere Änderung
des Anmeldelaufs geht mit seiner Kopie. Die URLs, die eine Anmeldung ausgibt, werden gezeigt; ein
Client öffnet eine auf dem Host nur nach Klick oder `--open`, und nur, wenn ihr Host ein
Anmeldehost des Adapters ist. Wo ein Agent auf seinem eigenen Loopback auf den Rückruf des Browsers
wartet, wird kein Port des Hosts in die Sandbox weitergeleitet: Der Mensch fügt die URL aus dem
Browser ein, der Hintergrunddienst nimmt genau `http://localhost:<port><pfad>?<query>` an und stellt sie mit
einem Prozess im Anmeldelauf zu, und nur auf einem Backend, dessen Sandbox ein eigenes Loopback hat; unter
Seatbelt teilt die Sandbox das des Hosts, dort geht nur der Geräte-Fluss, und eine gescheiterte
Anmeldung nennt die Einstellung beim Anbieter (`AGENT_014`). Ein Konfigurationslauf legt seine
geänderte Kopie beiseite, listet jede geänderte Datei, zuerst die mit Schlüsseln, die Befehle
ausführen, und diese Schlüssel hervorgehoben (für Claude Code `hooks`, `apiKeyHelper`, `statusLine`, `mcpServers`, `env`), und
ersetzt `config/` in einem Schritt erst, wenn der Mensch bestätigt (sonst `AGENT_019`); die
Zugangsdatei reist nie auf diesem Weg. Durchsucht werden JSON- und TOML-Dateien, und was ein
Schlüssel tut, sagt sein Name: die Liste des Agenten und Wörter wie `command` oder `plugin`. Jede
andere Datei, etwa ein Skript oder Markdown, und eine, die sich nicht lesen oder auswerten lässt,
steht als nicht geprüft in der Liste; einen ungewöhnlichen Namen für einen Schlüssel, der einen
Befehl ausführt, erkennt Humanitl nicht. Ein neuer leerer Wert oder eine bloße Zahl steht ohne
Hervorhebung in der Liste. Eine Bestätigung nennt die Änderungen, die gezeigt wurden: Hat ein anderer
Konfigurationslauf sie ersetzt, oder sagt das Programm nicht, welche es gezeigt hat, wird nichts übernommen. Eine zu
lange Liste nennt jede Datei mit Schlüsseln, die Befehle ausführen, solange Platz ist, und sagt,
wie viele Dateien und Schlüssel sie auslässt; fehlt auch nur eine solche Datei darin, oder hat eine
Datei mehr als 200 dieser Schlüssel und die Liste zeigt sie nicht alle, übernimmt der
Hintergrunddienst nichts, wer auch immer zustimmt. Solange der Hintergrunddienst noch in einer
Version vor Protokoll 1.80 läuft, übernehmen auch Kommandozeile und App nichts: Sie sagen es und
nennen den Weg zum Neustart.

#### Wartungssessions in der Aufzeichnung (#281)

Die Wartungssessions isoliert installierter Agenten (Installation, Update, Anmeldung und
Konfiguration, dazu der Export der Zugangsdaten nach einer Anmeldung) behalten keine Bodies in der
Aufzeichnung. Ihre Anfragen gehen an die Download-, Anmelde- und Token-Endpunkte der Hersteller;
was sie austauschen, sind Kontodaten und zeigt nichts von der Arbeit eines Agenten. Jeder ihrer
Flows steht mit Methode, Host, Pfad (maskiert wie überall), Kopfzeilen, Status, Größen und Zeiten
in der Aufzeichnung; `body_inline` und der Verweis in den Blob-Speicher bleiben leer, und keine
Body-Datei entsteht, auch keine vorläufige. Ein Fund im Body behält Art, Ort und den Hash des
Werts, aber nicht den Anfang des Werts, den andere Funde zeigen. Das entscheidet der Proxy, wenn er einen Flow seiner
Session zuordnet, aus der Art der Session, die der Hintergrunddienst gestartet hat, nie aus einem
Host-Namen; eine Session mit Projekt zeichnet Bodies auf wie bisher. Bodies, die eine frühere
Fassung für solche Sessions aufgezeichnet hat, entfernt einmal eine Migration der Aufzeichnung beim
nächsten Start des Hintergrunddienstes, zusammen mit dem Anfang des Werts in ihren Funden im Body
und den Body-Dateien, die keine andere Zeile mehr nennt. Die Datenbank der Aufzeichnung
überschreibt, was sie löscht (`secure_delete`), und nach dieser Migration schreibt der
Hintergrunddienst sein Write-Ahead-Log in die Datenbank und kürzt es, damit die entfernten Bodies
weder in freien Seiten noch im Log liegen bleiben. *Grenze:* Die Aufzeichnung hält nicht fest, aus
welcher Sandbox ein Flow kam. Ein alter Flow einer Wartung wird deshalb nur erkannt, wenn der
Hintergrunddienst zwischen seinem Start und seinem Ende kein Projekt gestartet hat. Alte Flows
einer Wartung aus einer Zeit, in der er auch ein Projekt startete, behalten ihre Bodies, ebenso
die von Versionen vor 0.6.0, die den Ordner jeder Session festhielten. Sie bleiben, bis die
Aufbewahrungsfrist (`recorder.retention_days`) sie entfernt oder der Nutzer sie mit
`humanitl projects clean` löscht (etwa `--older-than DAYS`; siehe `docs/cli.md`) oder mit
„Aufräumen" im Startfenster der App.

<a id="credentials-in-headers-312"></a>
#### Zugangsdaten in Headern (#312)

Ein Agent mit einer eigenen Anmeldung schickt Zugangsdaten, die Humanitl nicht kennt. Verborgen
wird ihr Wert deshalb nach dem Namen des Headers: Bei jedem Host und in jeder Session werden die
Werte von `authorization`, `proxy-authorization`, `cookie`, `set-cookie`, `x-api-key`,
`x-goog-api-key`, `api-key`, `x-amz-security-token`, `private-token`, `job-token`,
`cf-aig-authorization`, `cf-access-client-secret`, `cf-access-jwt-assertion`, `cf-access-token`,
`x-auth-token`, `x-access-token`, `x-csrf-token`, `x-xsrf-token`, `x-vault-token`,
`x-gitlab-token`, `x-registry-auth`, `ocp-apim-subscription-key`, `x-functions-key` und
`x-forwarded-authorization` zu `••••`, bevor sie in die Aufzeichnung gelangen oder den Hintergrunddienst zur App, zur Kommandozeile, in einen Export oder in
die Zwischenablage verlassen. Die Liste steht in
`daemon/crates/core-types/src/credential_header.rs`. Groß- und Kleinschreibung des Namens spielen
keine Rolle. Ein bekanntes Anmeldeverfahren bleibt stehen (`Bearer ••••`), ein Cookie behält seinen
Namen (`sid=••••`), und `set-cookie` behält Attribute wie `Path`. Im Audit-Log standen Header nie.

Was in einem solchen Header steht, bestimmt der Agent. Ein verborgener Wert kann also etwas anderes
enthalten als Zugangsdaten, etwa den Inhalt einer Datei, und du kannst ihn vor der Freigabe nicht
lesen. Du siehst, wie lang der verborgene Wert ist, in der App und auf der Kommandozeile neben den
Punkten, etwa `•••• (43 Zeichen)`; ein Wert, der länger ist, als Zugangsdaten in diesem Header es
üblicherweise sind, ist als ungewöhnlich lang gekennzeichnet. Im Zweifel blockiere die Anfrage.

Die Anfrage selbst bleibt unverändert: Das Ziel, oder dein Entscheidungs-Proxy, bekommt die Bytes,
die der Agent geschickt hat, und die Suche nach Funden liest den echten Wert. Ein Fund in einem
solchen Header behält seinen Ort und den Hash des Werts, aber nicht dessen Anfang, den andere Funde
zeigen. Mit dem gespeicherten Hash kann, wer die Aufzeichnung lesen kann, prüfen, ob er richtig
geraten hat. Wer eine wartende Anfrage bearbeitet, arbeitet in der App und auf der
Kommandozeile mit der verborgenen Form; wo die Punkte unverändert sind, setzt der Hintergrunddienst
den Wert des Agenten wieder ein, und wo sie zu keinem einzelnen Wert mehr passen, blockiert er die
Anfrage mit `EDIT_006`. Punkte, die für einen verborgenen Wert stehen, gehen nie hinaus. Ein `curl`-Befehl aus dem Verlauf läuft erst,
wenn du den fehlenden Wert setzt.

Header, die eine frühere Fassung aufgezeichnet hat, zeigt Humanitl sofort verborgen, und nach der
Aktualisierung entfernt es sie einmal aus der Datei der Aufzeichnung. Das geschieht im Hintergrund,
während der Hintergrunddienst schon arbeitet: Er geht die Aufzeichnung zwischen neuen Anfragen in
kleinen Schritten durch, und endet er, macht der nächste Start dort weiter. Eine Aufzeichnung bis
64 MiB schreibt er danach als Ganzes neu; die Kopie entsteht im Arbeitsspeicher, nicht in einem
temporären Verzeichnis. In einer größeren überschreibt er stattdessen die freien Seiten; Reste von
Zeilen, die eine Fassung vor 0.10 gelöscht oder verschoben hat, können dort im ungenutzten Platz noch
benutzter Seiten bleiben. Am Ende kürzt er das Write-Ahead-Log. Lässt sich die Arbeit nicht
abschließen, etwa weil der Datenträger voll ist, sagen es `humanitl doctor` und der
Einrichtungsbildschirm und nennen den nächsten Schritt.

*Grenzen.* Es entscheidet der Name. Zugangsdaten in einem Body, in einer URL oder in einem Header mit
einem anderen Namen verbirgt diese Regel nicht; dort sucht der Scanner nach Secrets
([der Zugangsschlüssel des Modells](#der-zugangsschlüssel-des-modells-hum-140) ist überall verborgen,
wo Humanitl ihn kennt). Exporte, Sicherungen und Schnappschüsse des Dateisystems von früher behalten,
was sie enthalten, ebenso der Verlauf eines Entscheidungs-Proxys.

### Vertrauenswürdige Basis

Die vertrauenswürdige Basis (Trusted Computing Base, TCB) ist die Menge der Bauteile, deren
Versagen die Garantien aufhebt. Sie ist bewusst klein und besteht aus Bauteilen, die viele
andere Projekte ebenfalls nutzen.

| Bauteil | Rolle | Anforderung | Warum wir ihm vertrauen |
|---|---|---|---|
| Linux-Kernel | Namespaces, seccomp-BPF, Capabilities | 5.4 oder neuer (das Minimum, das `humanitl doctor` prüft), getestet ab 5.10; `CONFIG_SECCOMP_FILTER`, unprivilegierte User-Namespaces erlaubt | dieselben Mechanismen tragen Container, Flatpak und die Sandboxen von Claude Code und der OpenAI Codex CLI |
| `bubblewrap` | baut die Sandbox | 0.8 oder neuer (`min_bwrap_version` in `profiles/sandbox/default.toml`); 0.10 oder neuer für das Binden über Deskriptoren | klein, im rootless-Modus ohne setuid, von Debian und Fedora paketiert, seit Jahren unter Beobachtung |
| seccomp-BPF-Filter | verweigert weitere Socket-Familien und gefährliche Syscalls | erzeugt von `seccompiler` plus einem handgeschriebenen Vorspann, Quelle `daemon/bin/humanitl-shim/src/seccomp.rs` | ein paar Dutzend Regeln, von einem Test vollständig aufgezählt |
| `humanitl-shim` | hält die Bridge, forkt, installiert den Filter im Kindprozess, `exec` | Rust, kein tokio, nur `libc` und `seccompiler` | das Prozessmodell ist sein ganzer Inhalt; sechs Dateien |
| `humanitld` | Proxy, Warteschlange der Anfragen, die auf eine Entscheidung warten, Regeln, Aufzeichnung, Steuerung der Sandbox | Rust; `unsafe` ist in den Bibliotheks-Crates verboten außer an einem Pre-exec-Hook in `humanitl-sandbox/src/inherit.rs`, und im Binary nur in `bin/humanitld/src/systemd.rs` (Entfernen der `LISTEN_*`-Variablen) | speichersicher, kein Interpreter, kein Paketbaum zur Laufzeit |
| `hyper` 1, `tokio-rustls`/`rustls`, `rcgen`, mit eigener Accept-Schleife (`daemon/crates/proxy/src/core.rs`) | TLS-Terminierung und HTTP-Verarbeitung | Versionen in `daemon/Cargo.lock` festgelegt, regelmäßig aktualisiert | ein TLS-Stack in Rust ohne die OpenSSL-Klasse von Speicherfehlern; die Geschichte von Rapid Reset und CONTINUATION-Flood wird verfolgt |
| Zertifikatsspeicher des Systems | Vertrauensanker für die eigenen Verbindungen des Hintergrunddienstes zu Zielen (HUM-257) | `/etc/ssl/certs`, nur von root beschrieben; `webpki-roots`, wenn er keine brauchbare Wurzel enthält | der Speicher, dem `curl`, `apt` und der Browser vertrauen; wer ihn ändert, ist root und außerhalb des Modells |
| der LLM-Host | sieht jeden Prompt | muss dem Nutzer gehören | ein erklärter Seitenkanal, keine technische Absicherung ([Abschnitt 5.1](#51-the-llm-passthrough)) |
| Audit-Schlüsseldatei | HMAC-Schlüssel des manipulationserkennbaren Protokolls | `$XDG_DATA_HOME/humanitl/keys/audit.key`, `0600` in `0700` | schützt gegen andere Konten, nicht gegen dasselbe Konto |
| Schlüsselbund des Systems (Secret Service, unter macOS der Anmelde-Schlüsselbund) | der Zugangsschlüssel für das LLM (HUM-140, HUM-349) | `secret-tool` aus `libsecret-tools`, unter macOS `/usr/bin/security`; ohne Antwort `$XDG_DATA_HOME/humanitl/keys/llm.key`, `0600` in `0700` | schützt gegen andere Konten, nicht gegen dasselbe Konto; der Agent liest den Schlüssel in der Sandbox, weil er ihn braucht |

**Nicht Teil der Isolations-TCB: die Flutter-Anwendung.** Sie ist ein gRPC-Client wie die
Kommandozeile und kann die Sandbox nicht schwächen. Für die *Entscheidung* wird ihr aber
vertraut: Sie zeigt dem Menschen, worüber er entscheidet. Eine Anwendung, die einen Body falsch
darstellt, führt zu einer falschen Freigabe; deshalb werden Bodies als Text dargestellt und nie
in einer Web-Ansicht.

**Ebenfalls nicht Teil der TCB: das Profil im Repository** `<project>/.humanitl/profile.toml`. Es
liegt im geklonten Repository. Ein Schlüssel, der einen Schutz des Nutzers aufheben würde, wird
dort mit `CONFIG_003` verweigert, und der Hintergrunddienst startet nicht. Das betrifft
`hold.hard_block_checksum_secrets` (HUM-208) und `limits.recorder_max_body_bytes` (HUM-209):
Vorher konnte ein Profil im Repository die harte Sperre für IBANs und Kartennummern abschalten oder
die Aufzeichnung jedes Bodys auf 1 KiB verkleinern, während eine Freigabe den ganzen Body
schickte. Die vollständige Liste ist die Spalte „Projekt" in
[`CONFIG.md`](CONFIG.md). Unter `llm` darf ein Profil im Repository genau einen Schlüssel setzen,
`llm.server` (HUM-400): Er wählt einen der Modellserver, die der Nutzer gespeichert hat, und kann
nie einen Endpunkt, ein Modell oder einen Schlüssel festlegen (Abschnitt 5.1). Sein `name` wählt
nur unter den mitgelieferten Profilen (`CONFIG_009` für jedes andere), und ein Profil, das es
wählt, lädt seinen eingebetteten Text, Schlüssel und Regeln: Die eigene Datei des Nutzers gleichen
Namens unter `profiles/` gilt nur, wenn der Mensch das Profil wählt (`--profile`, das Profil der
Session). Für ein Profil, das das Profil im Repository wählt, gelten die Grenzen des Profils im Repository:
Ein Schlüssel, den das Profil im Repository nicht setzen darf, und jede Regel außer `block` und `ask`
werden übergangen, je mit einer Warnung (`CONFIG_003`), und der Start läuft weiter. Wählt der
Mensch dasselbe Profil, gilt es ganz.

Toolchain für reproduzierbare Builds: Rust 1.95.0 (festgelegt in `daemon/rust-toolchain.toml`,
mindestens 1.89), Flutter 3.47.2 (festgelegt in `app/.fvmrc`), `bubblewrap` 0.8 oder neuer.
`socat` wird **nicht** gebraucht: Die Bridge lebt im Shim, damit kein weiteres Programm in der
Sandbox läuft.

## 2. Garantie 1: Kein Netzwerk-Interface

**Mechanismus.** Die Sandbox wird mit `bwrap` gestartet, mit den im Profil ausgeschriebenen
Namespaces von `--unshare-all` (`unshare = ["user", "pid", "net", "ipc", "uts", "cgroup"]`; ein
Profil, das einen davon weglässt, wird verweigert). Bubblewrap ist ein kleines, weit verbreitetes
Programm, das ohne root neue *Namespaces* anlegt: getrennte Sichten des Kernels auf Netzwerk,
Prozesse, Mounts, IPC und Hostname. Im neuen Netzwerk-Namespace gibt es genau ein Gerät, das
Loopback-Interface `lo`, das bwrap hochfährt, damit die Bridge zum Proxy auf `127.0.0.1` lauschen
kann. Es gibt keine Adresse nach außen, keine Route, keinen DNS-Server, kein ICMP, kein QUIC,
keinen Raw-Socket. bwrap läuft mit `--cap-drop ALL` und `--disable-userns` (`bwrap_args.rs`):
Der Agent hält keine Capabilities und kann keinen weiteren User-Namespace anlegen, in dem er sie
zurückbekäme. Also kann niemand ein Gerät hinzufügen: `CAP_NET_ADMIN` fehlt.

Was das im Kernel bedeutet: Ein Netzwerk-Namespace ist ein vollständiger, getrennter
Netzwerk-Stack. Ein darin angelegter Socket kann nur Interfaces dieses Namespaces erreichen. Mit
nur `lo` und einer leeren Routing-Tabelle endet `connect()` zu jeder Adresse, die nicht Loopback
ist, mit `ENETUNREACH`. Ein abstrakter Unix-Socket braucht keinen Pfad im Dateisystem, aber
abstrakte Sockets sind an den Netzwerk-Namespace gebunden, und dieser Namespace ist leer.

**Prüfung (in der Sandbox).**

```sh
ip link                 # only "lo"; without iproute2: cat /proc/net/dev
ip route                # empty
cat /proc/net/route     # only the header line
capsh --print           # Current: = (empty)
```

**Automatisiert.** `tests/escape/esc-1-sockets.sh` (ESC-1) und `tests/escape/esc-3-egress.sh`
(ESC-3). Zur Laufzeit meldet der Shim dasselbe als `IsolationCheck::NoNetworkInterface`
(`CHECK no_interfaces`); schlägt die Prüfung fehl, hält der Rechner die Sandbox an, meldet
`SANDBOX_014` und behandelt sie nie als laufend. Das heißt **nicht** „der Agent startet nicht":
siehe [das Fenster zwischen `exec` und `SIGKILL`](#the-window-between-exec-and-sigkill).

**Was ein Angreifer versuchen würde.** Ein `veth`-Paar oder ein TUN-Gerät anlegen: scheitert
ohne `CAP_NET_ADMIN`. Ein UDP-Paket an einen DNS-Server schicken: scheitert schon am Filter,
spätestens an der fehlenden Route. Einen vom Rechner geerbten Deskriptor benutzen: Der Hintergrunddienst gibt
nur die Deskriptoren in `LaunchPlan::fds` weiter, und der Shim schließt zusätzlich alles, was
ein Starter ohne `CLOEXEC` vererbt hat, bevor er forkt.

## 3. Garantie 2: Genau eine Tür

**Mechanismus.** Der Hintergrunddienst legt seinen Proxy-Socket auf dem Rechner unter
`$XDG_RUNTIME_DIR/humanitl/proxy/proxy.sock` an, in einem eigenen Verzeichnis mit Modus `0700`.
Die **Datei** wird unter `/run/humanitl/proxy.sock` in die Sandbox gebunden, nie das Verzeichnis.
Der Unterschied zählt: Ein gebundenes Verzeichnis würde jede später dort angelegte Datei zeigen,
und der Agent könnte selbst Sockets darin anlegen. Der gRPC-Socket des Hintergrunddienstes
(`$XDG_RUNTIME_DIR/humanitl/daemon.sock`, Modus `0600`) existiert in der Sandbox nicht; nur die
Anwendung und die Kommandozeile auf dem Rechner steuern den Hintergrunddienst darüber.

In der Sandbox lauscht der Shim auf `127.0.0.1:3128` und leitet jede angenommene TCP-Verbindung
an diese eine Socket-Datei weiter. Die Umgebung des Agenten lässt `HTTP_PROXY`, `HTTPS_PROXY`
und `ALL_PROXY` dorthin zeigen und setzt `NO_PROXY` leer; `NODE_USE_ENV_PROXY=1` lässt das
eingebaute `fetch` von Node und die Standard-Agents (`globalAgent`) von `node:http` und `node:https` denselben Variablen folgen. Das Profil erlaubt genau eine Bridge: Eine zweite
wäre ein zweiter Listener zu einem zweiten Unix-Socket und wird mit `CONFIG_003` verweigert,
eine Bridge in Richtung `out` mit `SANDBOX_007`.

Alles andere, was der Agent braucht, kommt aus einer Erlaubnisliste, deren vollständige Form die
Argumentliste von bwrap ist (`humanitl sandbox argv`). Kurz gefasst, aus
`profiles/sandbox/default.toml`:

- schreibgeschützte Binds von `/usr`, `/etc/ssl`, `/etc/alternatives`, `/etc/ld.so.cache`,
  `/etc/localtime` und die Symlinks `/lib`, `/lib64`, `/bin`, `/sbin` nach `/usr`;
- das CA-Zertifikat von Humanitl als `/etc/humanitl/ca.crt`, erzeugte minimale `/etc/passwd`,
  `/etc/group` und `/etc/hosts` (aus dem Speicher des Hintergrunddienstes, nicht vom Rechner) und der Shim unter
  `/run/humanitl/humanitl-shim`;
- frisch angelegt: ein eigenes `/proc`, ein minimales `/dev`, `tmpfs` auf `/tmp`, `/var/tmp`,
  `/dev/shm` und ein leeres `/home/agent`; ein `HOME` oder `XDG_CONFIG_HOME` aus `sandbox.env` oder
  dem Profil, das unter keiner beschreibbaren Einhängung liegt, bekommt ein eigenes `tmpfs`, und
  eines an einem Ort, den die Sandbox nur lesbar hält (`/etc`, `/usr`, `/run` und die anderen
  Systemverzeichnisse, unter einem nur lesbaren Bind oder über einer anderen Einhängung), beendet
  den Start mit `SANDBOX_006`;
- die Wurzel selbst, ein `tmpfs` mit den Einhängepunkten, nur lesbar neu eingehängt, sobald alles
  eingehängt ist: außerhalb der beschreibbaren Einhängungen lässt sich nichts anlegen, ändern oder
  umbenennen, auch `/etc` nicht;
- das Projekt unter `/work`, mit den Masken aus [Abschnitt 5.2](#52-the-project-folder-work);
- die Proxy-Socket-Datei;
- das Programm des Agenten, wenn es außerhalb dieser Binds liegt (HUM-278): eine native
  ausführbare Datei, schreibgeschützt unter `/run/humanitl/agent/<name>` gebunden, siehe unten.

Es gibt keine `/etc/resolv.conf`. Was **nicht** gebunden wird, steht im Code als Sperrliste,
die der Argument-Builder durchsetzt: `$XDG_RUNTIME_DIR`, `/run`, das `/tmp` des Rechners, `/home`,
`~/.ssh`, `~/.gitconfig`, `~/.netrc`, X11-, Wayland-, D-Bus- und Docker-Sockets. Ein Profil, das
eines davon nennt, wird mit `SANDBOX_006` verweigert. Der Shim und der Proxy-Socket liegen unter
`/run/humanitl`, dem einen Verzeichnis, das nie vom Rechner kommt.

**Das Programm des Agenten (HUM-278).** Agenten werden pro Nutzer installiert
(`~/.opencode/bin`, `~/.local/bin`, `~/bin`), und das sieht die Sandbox nicht. Ist der Befehl
in der Sandbox nicht startbar, durchsucht der Hintergrunddienst seinen `PATH` und diese Verzeichnisse und
bindet die gefundene Datei schreibgeschützt unter `/run/humanitl/agent/<name>`; der Befehl nennt
dann diesen Pfad. Nur der eingerichtete Agent (`agent.command` oder die Vorgabe des Adapters)
wird so gebunden, nie ein Befehl, der nach `--` angegeben wird. Dieser Bind wird nach eigenen
Regeln geprüft, nicht nach der Mount-Sperrliste von `SANDBOX_006`, die alles unter `/home`
verweigern würde: Gebunden wird eine reguläre Datei, nie ihr Verzeichnis, und nur, wenn sie eine
native ausführbare ELF-Datei vom Typ `EXEC` oder `DYN` ist (ein Skript bräuchte Dateien daneben),
dem Nutzer oder root gehört und weder sie noch ihr Verzeichnis für jemand anderen beschreibbar
ist. Schreibrecht für die Gruppe zählt nur bei der privaten Gruppe des Nutzers: benannt wie der
Nutzer, ohne eingetragene Mitglieder und ohne ein anderes Konto, das sie als primäre Gruppe hat;
wo sich das nicht zeigen lässt, wird Schreibrecht für die Gruppe verweigert. Wie die Quellen von
`mounts.extra_ro` (HUM-263) wird die Datei einmal mit `O_PATH | O_NOFOLLOW` geöffnet, über
diesen Deskriptor geprüft (Eigentümer, Modus, ELF-Kopf) und über den Deskriptor gebunden
(`--ro-bind-fd`, oder `/proc/self/fd/N` bei bubblewrap älter als 0.10). Ein Austausch des Pfads nach der
Prüfung erreicht die Sandbox also nicht. Der Agent ist ohnehin nicht vertrauenswürdig; er
bekommt Lesezugriff auf den Code, den er schon ausführt, mehr nicht. Ein absolutes
`agent.command` folgt denselben Regeln.

**Eine Session mit dem Befehl des Aufrufers (HUM-280).** `humanitl run -- bash` bekommt dieselben
Adapter-Dateien und dieselbe Umgebung wie ein vom Hintergrunddienst gestarteter Agent, und der
eingerichtete Agent wird nach genau den Regeln oben gebunden, neben dem Befehl des Aufrufers;
`/run/humanitl/agent` steht dann als erstes im `PATH` der Sandbox, sodass die Shell ihn über
seinen Namen findet. Der eigene Befehl des Aufrufers wird weiterhin nie gebunden: Er bleibt, wie
er geschrieben ist, und muss aus den Mounts des Profils startbar sein. Auf diesem Weg erreicht
nichts Neues die Sandbox. Der Bind ist dieselbe eine Datei, die ein vom Hintergrunddienst gestarteter Agent
bekäme, die Schlüsseldatei ist die, die dieser Agent lesen würde, und das Verzeichnis im `PATH`
enthält diesen einen Bind und sonst nichts. `PATH` bekommt dieses Verzeichnis genau einmal und
als erstes, sodass ein gleichnamiges Programm in einem Verzeichnis wie `/work/bin` nicht vor dem
Bind stehen kann. Gibt der Schlüsselspeicher den Schlüssel nicht heraus (`LLM_009`), startet eine
Session mit dem Befehl des Aufrufers ohne ihn und meldet `LLM_009` als Warnung; dann wird keine
Schlüsseldatei geschrieben. Eine Session ohne Befehl verweigert den Start weiterhin.

**Gebunden wird, was geprüft wurde (HUM-263).** Der Projektordner und jeder Eintrag von
`mounts.extra_ro` und `mounts.extra_rw` werden beim Planen genau einmal geöffnet
(`O_PATH | O_NOFOLLOW`, der Projektordner zusätzlich mit `O_DIRECTORY`). Die Mount-Richtlinie
prüft dann den Ort, den `/proc/self/fd/N` für den geöffneten Deskriptor nennt, und bwrap bindet
genau diesen Deskriptor: ab bubblewrap 0.10 mit `--bind-fd` und `--ro-bind-fd`, darunter über
`/proc/self/fd/N` mit einem geerbten Deskriptor. Vorher prüfte der Starter den Pfad, und bwrap
löste ihn beim Einhängen ein zweites Mal auf; wer in ein Elternverzeichnis schreiben konnte,
konnte das Verzeichnis dazwischen gegen einen Symlink auf `~/.ssh` austauschen. Ein Austausch
nach dem Öffnen erreicht die Sandbox nicht mehr; ein Austausch zwischen Auflösen und Öffnen
scheitert am Vergleich und hält den Start mit `SANDBOX_006` an. Eine Profilquelle, die beim
Planen fehlt, wird auf dieselbe Weise verweigert.

Der Deskriptor selbst darf den Agenten nie erreichen: `openat(fd, "..")` von einem Deskriptor
eines Verzeichnisses des Rechners würde den Baum des Rechners an jedem Mount-Namespace vorbei hinaufgehen.
Mit `--bind-fd` schließt bwrap ihn. Im Ausweichweg über `/proc/self/fd/N` schließt ihn der Shim,
bevor er den Agenten startet, zusammen mit allem anderen, was er ohne `CLOEXEC` geerbt hat; der
Starter des Escape-Harness (`escape-launch`) verweigert deshalb den Start ohne brauchbaren Shim,
wenn bwrap älter als 0.10 ist. Im Hintergrunddienst trägt der Deskriptor die ganze Zeit `FD_CLOEXEC`; nur
der bwrap-Kindprozess verliert es, zwischen `fork` und `exec`. Die Vorschau
(`humanitl sandbox argv`) hat keine Deskriptoren und zeigt weiter Pfade.

**Die Mounttabelle gleicht dem Plan (HUM-437).** Die Suche nach Sockets sieht eine zweite Tür,
keine zweite Einhängung: Ein Ordner mit Geheimnissen, den eine Konfigurationsquelle der Sandbox
hinzufügt, trägt keinen Socket. Jedes Backend gibt dem Shim deshalb als versiegelten memfd hinter
`--pins-fd` die Mounttabelle, die der Plan erwartet, und Gerät und Inode jedes geprüften Ziels mit.
Vor allem anderen des Starts vergleicht der Shim `/proc/self/mountinfo` mit dieser Tabelle als
Multimenge: Eintrag für Eintrag mit Einhängepunkt, Dateisystemtyp, Quelle, nur lesbar oder
schreibbar, `nosuid`, `nodev` und `noexec`. Die Quelle eines Binds ist Gerät und Inode des
Geprüften, gelesen mit `lstat` auf dem Einhängepunkt und gezählt nur für die oberste Einhängung
dort; die Quelle jeder anderen Einhängung ist ihr Typ. Die Tabelle enthält jeden Bind, jedes tmpfs
und jede Maske des Plans und die eigenen Einträge des Backends (Wurzel, `/proc` und `/dev` von
bwrap). Ein zusätzlicher, ein fehlender, ein
abweichender Eintrag oder eine zweite, auf einen geplanten Punkt gestapelte Einhängung ist
`CHECK mounts_match fail`, und der Start endet mit `SANDBOX_049`, bevor es den Agenten gibt.
Danach muss `lstat` von `/work`, jedem Eintrag aus `mounts.ro`, `mounts.extra_ro`,
`mounts.extra_rw` und dem Agentenprogramm Gerät und Inode ergeben, die der Starter beim Öffnen der
Quelle sah; ein anderes Paar ist `CHECK mounts_pinned fail` und `SANDBOX_042` mit Pfad, erwartetem
und gefundenem Paar. Beide Zeilen gehören zur zweiten Garantie: Genau eine Tür heißt auch, dass
nichts außerhalb des Plans eingehängt ist. Ein Shim unter Linux, der keine der beiden Zeilen
schreibt, lässt die Garantie unbelegt. Eine Quelle des Hosts, unter der selbst etwas eingehängt
ist, besteht die Prüfung ebenfalls nicht: bwrap bindet rekursiv, und was mitkommt,
steht nicht im Plan. Masken und tmpfs unter `/work` werden nur auf Pfaden geplant und eingehängt,
die es im Projekt gibt.

**Prüfung (in der Sandbox).**

```sh
find / \( -path /proc -o -path /sys -o \( -path '/dev/*' ! -path /dev/shm ! -path '/dev/shm/*' \) \) -prune -o -xtype s -print 2>/dev/null
                                                    # exactly one line: /run/humanitl/proxy.sock
cat /proc/self/mountinfo                            # no /run/user, no X11, no docker.sock
hostname                                            # "sandbox"
```

**Automatisiert.** `tests/escape/esc-2-mounts.sh` (ESC-2). Zur Laufzeit `IsolationCheck::SingleSocket`,
dessen Beleg aus der Sandbox selbst kommt: Vor `exec` durchläuft der Shim das Dateisystem der
Sandbox nach Unix-Sockets und meldet jeden, den er findet (`CHECK single_socket`), neben
`CHECK bridge_listening`, das zeigt, dass die eine Tür offen ist und antwortet. Der Durchlauf hat
ein Budget (ohne `/proc`, `/sys` und `/dev` außer `/dev/shm`, keinen Symlinks folgend, Tiefe 3,
2000 Einträge; wird eine Grenze erreicht, sagt der Beleg das). ESC-2 führt den unbegrenzten
`find`-Befehl oben aus (`esc_find_sockets` in `tests/escape/lib.sh`). `-xtype s`, nicht `-type s`: bwrap bindet den Proxy-Socket über eine leere reguläre Datei, und `find` vertraut bei einem bloßen `-type` dem Verzeichniseintrag; und kein `-xdev`, weil `/work`, `/tmp`, `/dev/shm` und `/home/agent` eigene Mounts sind, in denen ein eingeschleuster Socket auftauchen muss.
Zwei Fälle von ESC-2 laufen auf dem Host gegen jedes Backend (`tests/escape/mount-proof.sh`,
HUM-437): der Projektordner, zwischen Plan und Start getauscht (`esc-2/swapped_folder`: Der Start
wird mit `SANDBOX_042` abgelehnt, oder die Sandbox sieht unter bwrap weiter den geprüften Ordner),
und eine Einhängung in der Zeile, die der Plan nicht erwartet (`esc-2/unplanned_mount`: abgelehnt
mit `SANDBOX_049`).

**Was ein Angreifer versuchen würde.** Den D-Bus- oder Docker-Socket suchen: nicht da. Über
`/proc/<pid>/root` einen anderen Mount-Namespace erreichen: Der eigene PID-Namespace zeigt nur
Prozesse der Sandbox. Neben dem Proxy-Socket einen zweiten Socket anlegen, um zwei Prozesse der
Sandbox an der Aufzeichnung vorbei zu verbinden: Das Verzeichnis ist nicht gebunden, und nach
dem Filter wird `AF_UNIX` ohnehin verweigert.

## 4. Garantie 3: Keine neuen Türen

**Mechanismus.** `humanitl-shim` ist ein kleines Programm ohne Laufzeitumgebung (nur `libc` und
`seccompiler`), das als PID 1 der Sandbox startet: Der Starter ruft bwrap mit `--as-pid-1` auf,
sodass kein Init von bwrap darüber sitzt (HUM-203). Sein Prozessmodell ist der eigentliche Kniff
(HUM-012): Die Bridge lebt im Elternprozess, der Agent ist ein Kindprozess, der den Filter vor
`exec` trägt. Beide tragen einen Filter; der des Elternprozesses erlaubt genau eine Familie mehr,
`AF_UNIX`, weil die Bridge sie braucht. Als PID 1 sammelt der Elternprozess jede Waise der
Sandbox ein (`waitpid(-1)`), zählt nur den Status seines eigenen Kindprozesses und leitet
`SIGTERM` und `SIGHUP` an den Agenten weiter; ohne Handler würde der Kernel sie bei einem
Namespace-Init verwerfen.

Die Reihenfolge, wie `daemon/bin/humanitl-shim/src/main.rs` sie ausführt:

1. **Bridge starten.** Für jede `in`-Bridge des Profils bindet der Elternprozess den TCP-Listener
   auf `127.0.0.1:3128` selbst, ohne `socat`, und verbindet sich einmal damit (`bridge_listening`).
   Der Listener existiert vor dem Fork, sodass der Agent nie `ECONNREFUSED` sieht, und trägt
   `CLOEXEC`, sodass der Agent ihn nicht erbt. Dann liest er die Interface-Liste
   (`no_interfaces`) und durchläuft das Dateisystem nach Sockets (`single_socket`).
2. **Schließen und forken.** Er schließt jeden geerbten Deskriptor außer 0, 1, 2, dem Bericht,
   dem Exec-Tor, den Listenern der Bridge und, wenn der Hintergrunddienst sie mitgab, seiner Tür für weitere
   Shells und seiner Lebensleine (HUM-430), legt das `socketpair` an, über das der Listener des
   Filters reisen wird (HUM-138), und forkt. Der erste Schritt des Elternprozesses nach dem Fork
   ist `prctl(PR_SET_DUMPABLE, 0)`, mit `PR_GET_DUMPABLE` gegengeprüft, bevor das Tor aufgeht;
   danach installiert er seinen eigenen Filter, die Richtlinie des Agenten plus `AF_UNIX`.
3. **`PR_SET_NO_NEW_PRIVS` im Kindprozess.** Der Kindprozess stirbt mit dem Elternprozess
   (`PR_SET_PDEATHSIG`), schließt jeden geerbten Deskriptor außer 0, 1, 2, dem Bericht, dem Tor
   und seinem Ende des Kanals und setzt `PR_SET_NO_NEW_PRIVS`. Ab dann kann kein späteres `exec`
   Privilegien gewinnen, etwa über ein setuid-Programm; ohne das Flag darf ein unprivilegierter
   Prozess überhaupt keinen seccomp-Filter installieren.
4. **seccomp.** Der Kindprozess lädt den Filter mit einem Listener
   (`SECCOMP_FILTER_FLAG_NEW_LISTENER`): Ein verweigerter `socket()`-Aufruf wird an den
   Elternprozess übergeben, der ihn zählt und mit `EPERM` antwortet (siehe [was sichtbar wird](#what-becomes-visible-and-what-does-not)).
   Der Kindprozess reicht den Listener an den Elternprozess weiter und schließt seine eigene
   Kopie, bevor der Agent startet. Dieses Laden läuft ohne `TSYNC`, weil Kernel vor 5.7 `TSYNC`
   zusammen mit einem Listener verweigern und der Kindprozess direkt nach dem Fork genau einen
   Thread hat. Verweigert der Kernel den Listener (etwa mit `EBUSY`, weil Humanitl selbst in
   einer Sandbox läuft, die einen hat), lädt der Kindprozess denselben Filter ohne Listener und
   **mit** `SECCOMP_FILTER_FLAG_TSYNC`, und der Rechner meldet `SANDBOX_019`: genauso verweigert,
   nur zählt niemand mit. So oder so erbt jeder Thread und jeder Prozess, den der Agent später
   startet, den Filter.
5. **`exec`.** Der Kindprozess meldet `seccomp_applied` und `families`, wartet am Tor, bis der
   Elternprozess nicht mehr dumpbar und gefiltert ist, und ruft dann `execvp` auf den Agenten
   auf. Der Agent erbt den Filter und kann ihn nicht entfernen.

Der Elternprozess trägt seine eigene Fassung des Filters, weil ein Filter Threads abdeckt, keine
Elternprozesse: Der Agent kann seinen Filter nicht nach oben weitergeben, und der Elternprozess
kann den engeren Filter des Agenten nicht tragen, weil er `AF_UNIX` braucht. Beide Filter
verweigern dieselben Syscalls, also trägt jeder Prozess in der Sandbox einen Filter, PID 1
eingeschlossen (ESC-1 `seccomp_every_process`, `seccomp_parent_mode_2`). Bis HUM-203 war PID 1
das Init von bwrap: ungefiltert, dumpbar und unter der UID des Agenten. Mit
`kernel.yama.ptrace_scope = 0` konnte der Agent `/proc/1/mem` zum Schreiben öffnen und dort Code
ohne Filter ausführen (Sicherheitsdurchgang vom 2026-09-23, Befund M1).

### Weitere Shells in einer laufenden Sandbox (HUM-299)

`humanitl sandbox exec` öffnet eine Shell neben dem Agenten, wie `docker exec`. Niemand betritt
die Sandbox von außen: Es gibt kein `setns`, kein `nsenter`, und der Hintergrunddienst startet selbst keinen
Prozess in den Namespaces der Sandbox. Er bittet PID 1, den Elternprozess des Shims, der die
Shell von innen forkt. Die Shell erbt deshalb, was jeder Prozess der Sandbox trägt:
`PR_SET_NO_NEW_PRIVS`, den Filter des Elternprozesses, dieselben Mounts, Namespaces, dieselbe
Umgebung (ohne die eigenen Variablen des Shims) und `/work` als Verzeichnis. Vor `exec`
installiert der Kindprozess der Shell zusätzlich den Filter des Agenten, in der Variante, die
selbst mit `EPERM` antwortet, und beweist ihn: `socket(AF_UNIX, SOCK_STREAM)`, das der Filter des
Elternprozesses für die Bridge noch erlaubt, muss mit `EPERM` antworten, sonst startet die Shell
nie. Filter stapeln sich nur, also trägt die Shell mindestens alles, was der Agent trägt. Sie
läuft auf einem eigenen Pseudo-Terminal, das der Hintergrunddienst geöffnet hat, nimmt es wie der Agent als
steuerndes Terminal (`setsid`, `TIOCSCTTY` mit Argument 0), schließt jeden Deskriptor über
2 und setzt Signalmaske und Signalbehandlung zurück. Ihre Ausgabe läuft durch denselben
`FullScreen`-Filter wie die des Agenten ([Abschnitt 5.3](#53-the-agents-terminal-output)).

**Die Tür, und wer sie hält.** Die Bitte reist über ein `SOCK_SEQPACKET`-Paar, das der Starter
nur für einen Start am eigenen Pseudo-Terminal des Hintergrunddienstes anlegt. Der Hintergrunddienst behält ein Ende
(`CLOEXEC`); bwrap erbt das andere und gibt es dem Shim als `--control-fd`. Das ist ein neuer
Weg in die Sandbox, also gehören seine Grenzen zur Aussage:

- Nur der Hintergrunddienst kann bitten. Das Paar hat in keinem Dateisystem einen Namen, es gibt also
  nichts, womit man sich verbinden könnte, und `single_socket` findet weiterhin nur den
  Proxy-Socket. In der Sandbox hält nur PID 1 sein Ende: Der Kindprozess des Agenten schließt es
  vor seinem Filter, das Ende trägt `CLOEXEC`, jede weitere Shell schließt alle Deskriptoren über
  2, und PID 1 ist nicht dumpbar, sodass weder `/proc/1/fd` noch `pidfd_getfd(2)` (das die Grundsperre
  ohnehin verweigert) es erreicht. Auf der Seite des Hintergrunddienstes ist der einzige Aufrufer der
  `Exec`-RPC auf dem gRPC-Socket, der das Token des Hintergrunddienstes braucht und nie in die Sandbox
  gebunden wird.
- Eine Shell-ID ist `<session>-<n>`: die Zahl, die der Shim pro Sandbox ab 1 zählt, mit acht
  Hex-Zeichen der Sandbox-ID davor, sodass eine ID aus einer früheren Session nichts erreicht.
- Eine Bitte trägt einen Befehl und genau einen Deskriptor, die Follower-Seite des
  Pseudo-Terminals der Shell; alles andere wird verweigert. Zurück kommen Antworten von neun
  Byte (gestartet, verweigert, beendet) für IDs, nach denen der Hintergrunddienst gefragt hat; der Hintergrunddienst
  liest sie ohne Kontrollpuffer, sodass der Kernel einen in die andere Richtung geschickten
  Deskriptor schließt, nie annimmt.
- Höchstens vier weitere Shells leben gleichzeitig; der Shim zählt, und der Hintergrunddienst zählt noch
  einmal (`TERM_002` für die fünfte).
- Eine Shell endet, wenn ihr Prozess endet, und mit der Sandbox: PID 1 beendet jede Shell, wenn
  der Agent endet oder der Hintergrunddienst sein Ende des Paars schließt, die Shells sterben mit PID 1,
  dessen Hauptschleife sie geforkt hat (`PR_SET_PDEATHSIG`, HUM-430), und mit dem PID-Namespace,
  und der Hintergrunddienst beendet ihre Terminals, wenn sein Ende des Paars sich schließt.
- Eine ohne das Pseudo-Terminal des Hintergrunddienstes gestartete Sandbox (`humanitl sandbox run`, die
  Escape-Suiten) hat keine Tür.

*Was es kostet.* Ein verweigerter `socket()`-Aufruf in einer weiteren Shell wird verweigert wie
der des Agenten, aber nicht gezählt: Der Listener des gemeldeten Tors gehört zum Filter des
Agenten, und die Filter verweigern einen zweiten. Die Shell startet außerdem mit dem Filter des
Elternprozesses darunter, der `AF_UNIX` erlaubt; der Filter des Agenten darüber verweigert es,
und die Shell startet nicht, solange diese Verweigerung nicht bewiesen ist.

*Nicht vertraulich gegenüber dem Agenten.* Eine weitere Shell läuft mit der UID des Agenten im
selben PID-Namespace, und das `/proc` der Sandbox ist nicht mit `hidepid` eingehängt. Der Agent
kann deshalb die Prozesse der Shell sehen, lesen, was die Programme der Shell von ihrem Terminal
lesen (die dort getippten Tasten), und Ausgaben in dieses Terminal schreiben, die den Menschen
durch denselben Filter erreichen wie die eigene Ausgabe des Agenten. Die Shell schützt den Rechner
vor dem Agenten, nicht die Eingaben des Menschen vor dem Agenten: Tippe nie ein Secret hinein.
Die Vorgabe-Shell startet ohne Startdateien (`bash --norc --noprofile -i`, oder `sh -i` mit
nicht gesetztem `ENV`), sodass ein `~/.bashrc` oder `~/.profile`, das der Agent im Home der
Sandbox abgelegt hat, beim Öffnen nicht läuft; ein Befehl, den der Aufrufer nach `--` nennt,
entscheidet das selbst.

**Der Strom-Modus (HUM-443).** In einer micro-VM überquert kein Deskriptor die Grenze, also trägt
die Stufe „Eigener Kernel" die Terminals auf einem anderen Weg, und unter bwrap kann ein Aufrufer dasselbe
verlangen (`TerminalTransport::Stream`), damit beide Modi dieselben Terminal-Tests bestehen. Der
Shim öffnet dann das Pseudo-Terminal des Agenten und das jeder weiteren Shell selbst, und der
Hintergrunddienst spricht mit ihnen über einen Strom-Socket in Rahmen (`daemon/bin/humanitl-shim/src/frame.rs`,
von beiden Seiten übersetzt): Terminal-Bytes je Kennung, Größen, Öffnen und Schließen einer Shell,
Exit-Codes, Unterbrechungen und Lebenszeichen. Unter bwrap ist der Socket ein unbenanntes Paar,
das der Launcher anlegt und als `--control-stream-fd` übergibt; im Gast öffnet ihn der Host mit
`CONNECT` am vsock-Gerät als zweite Verbindung am einen lauschenden Port des Shims, nach dem
Bericht, und der Gast öffnet keine. Die Zusagen der Tür gelten unverändert, und diese kommen dazu:

- Der Strom trägt Terminal-Bytes und Steuerung, nie ein Byte an den Proxy oder von ihm; die Bridge
  bleibt der einzige Weg nach draußen.
- Nur PID 1 hält den Socket und die Herrscherseiten, alle mit `CLOEXEC`; das Kind des Agenten
  schließt sie vor seinem Filter, jede weitere Shell schließt jeden Deskriptor über 2. Der Filter
  des Agenten, und der, den jede weitere Shell vor `exec` setzt und belegt, verweigert `AF_VSOCK`
  und `AF_UNIX` mit `EPERM`; ESC-1 prüft das im Strom-Modus.
- Jeder Rahmen hat einen Kopf von neun Bytes (Art, Kennung, Länge) und höchstens 16 KiB Nutzlast.
  Beide Seiten zählen einen längeren Rahmen weg, ohne ihn zu behalten, überspringen unbekannte
  Arten, verwerfen Rahmen falscher Form oder Richtung und Antworten für Kennungen, die niemand
  geöffnet hat; nichts davon beendet den Strom, und kein Leser hält mehr als einen Rahmen
  (Fuzz-Target `control_stream_reader`).
- Das Ende des Stroms beendet die Sandbox wie die Lebensleine. PID 1 schreibt nie in ein
  Terminal und signalisiert vor jeder Meldung, also kann ein volles Terminal das Ende nicht
  aufhalten; einen Rahmen, den der Shim nicht binnen zehn Sekunden nimmt, beantwortet der Hintergrunddienst
  mit dem Schließen des Stroms. Unterbrechungen kommen vom Shim (`SIGINT` an die
  Vordergrundgruppe des Terminals), weil kein Signal des Hosts einen Gast erreicht.
- Kein Kanal hält einen anderen auf, und keine Eingabe geht verloren, während der Schreiber
  hört, sie sei angekommen, außer der Prozess des Terminals endet in dem Moment zwischen einem
  gesendeten Stück und der Meldung seines Endes an den Hintergrunddienst (wie beim Schreiben auf ein pty
  kurz vor dem Ende seines Prozesses). Eingaben für ein Terminal reisen unter Guthaben (HUM-497): Der Hintergrunddienst
  schickt je Terminal höchstens 64 KiB, die der Shim noch nicht hineingeschrieben hat, und der
  Shim gibt neues Guthaben, sobald das Terminal Bytes nimmt. Ein Schreiben an ein Terminal, dessen
  Prozess nicht liest, wartet wie ein Schreiben auf eine volle Herrscherseite und scheitert mit
  `TERM_002`, wenn binnen zehn Sekunden kein Guthaben kommt; der Strom bleibt offen. Einen Rahmen
  über das Guthaben hinaus verwirft der Shim und zählt ihn. Das Guthaben schützt Eingaben vor
  einem Agenten, der nicht liest, nicht vor einem feindlichen Gast: Ob sie den Agenten
  erreichen, hängt am PID 1 des Gasts, und Root im Gast besitzt das Terminal und kann seine
  Eingaben ohnehin verlieren oder verändern. Ausgaben einer weiteren Shell, deren Leser stockt,
  werden über 256 Stücke hinaus verworfen, gezählt.

### Die Lebensleine und die Umgebung über Deskriptoren (HUM-430)

Zwei Dinge, die bwrap mit Flags erledigt, brauchen einen Deskriptor, sobald ein Backend die
Sandbox vom Hintergrunddienst abgekoppelt startet oder jeden Wert seiner Kommandozeile auf die Platte schreibt.
Der Shim übernimmt beide, unter jedem Backend gleich; bwrap selbst behält seine Flags. Der Deskriptor
der Umgebung entstand für die entfernte Isolationsstufe mit Podman (ADR-0031), und kein
verbliebenes Backend benutzt ihn; der Shim prüft ihn weiter so streng, wie es hier steht.

- **Die Lebensleine** (`--lifeline-fd`). Das Leseende einer Pipe, deren einziges Schreibende der
  Hintergrunddienst hält, mit `CLOEXEC`, sodass kein Kind des Hintergrunddienstes es erbt. Der Shim, PID 1, wartet
  darauf in derselben `poll`-Schleife wie auf seine Kinder und die Tür für weitere Shells. Endet
  der Hintergrunddienst, auch durch `SIGKILL`, schließt der Kernel das Schreibende, das Leseende meldet
  `POLLHUP`, und der Shim beendet die Sandbox wie bei `SIGTERM`: `SIGTERM` an den Agenten, nach
  `KILL_GRACE` (5 s) `SIGKILL` an den Agenten, jede weitere Shell und jeden Prozess des
  PID-Namespace. Sie tritt an die Stelle von `--die-with-parent`. Das Leseende darf auch in
  anderen Prozessen offen sein; entscheidend ist allein, dass
  das Schreibende nur im Hintergrunddienst liegt. Eine Nummer, die keine Pipe nennt, lehnt den Start ab.
- **Die Umgebung** (`--env-fd`). Die Umgebung des Agenten als ein JSON-Objekt, `String` zu
  `String`, in einem memfd, versiegelt gegen Schreiben, Wachsen und Schrumpfen. Der Shim liest
  ihn vor allem anderen des Starts, macht ihn zur ganzen Umgebung des Agenten (was ein Backend von
  sich aus hineinlegte, kommt nicht durch) und schließt ihn. Kein Wert steht in einem
  Argumentvektor, in der Prozessliste oder in einer gespeicherten Konfiguration. Es
  gelten die Regeln von `--setenv`: Die fünf Variablen des Launcher-Vertrags und die
  Lader-Variablen `LD_PRELOAD`, `LD_AUDIT` und `LD_LIBRARY_PATH` werden abgelehnt, ebenso ein
  Deskriptor, der nicht vollständig versiegelt ist; eine Ablehnung ist eine rote
  `seccomp_applied`-Zeile und Exit 126, bevor es den Agenten gibt. Der memfd muss gegen
  Schreiben, Schrumpfen und Wachsen versiegelt sein; einer, der nur gegen Schreiben versiegelt
  ist, ließe sich noch mit `ftruncate(2)` leeren. Die fünf Variablen des Launcher-Vertrags
  (`HUMANITL_BRIDGES`, `HUMANITL_REPORT_FD`, `HUMANITL_SECCOMP_FAMILIES`,
  `HUMANITL_SECCOMP_TYPES`, `HUMANITL_SECCOMP_DENY`) erreichen den Shim weiter über seine eigene
  Prozessumgebung. Das ist unbedenklich:
  Sie enthalten einen Socket-Pfad in der Sandbox, eine Deskriptornummer und die Namen von
  Socket-Familien, -Typen und Syscalls, die dieses Dokument ohnehin offenlegt, und kein
  Geheimnis; und der Shim braucht den Berichts-Deskriptor, bevor er den memfd liest, damit ein
  kaputter memfd eine rote Prüfzeile wird.

**Der Agent erbt keinen von beiden.** Der Shim liest und schließt den memfd der Umgebung, bevor er
forkt. Die Lebensleine bleibt allein bei PID 1, wie die Tür: Das Schließen des Elternprozesses vor
dem Fork behält sie mit `CLOEXEC`, das Kind des Agenten schließt sie ausdrücklich und behält sie in
seinem eigenen Schließen nicht, und jede weitere Shell schließt alle Deskriptoren über 2. PID 1 ist
nicht dumpbar, also erreicht auch `/proc/1/fd` sie nicht. Der Agent hält nichts von der
Lebensleine und kann den memfd nicht erneut lesen.

### Was der Filter erlaubt und verweigert

`socket()` geht nur für eine Familie in `allow_families` (`AF_INET`, `AF_INET6`) mit einem Typ in
`allow_types` (`SOCK_STREAM`) durch. Beide Listen sind keine Einstellung, sondern eine Grundsperre in
beide Richtungen: Ein Profil, das `AF_UNIX` oder `SOCK_DGRAM` nennt, wird mit `CONFIG_003`
verweigert, und der Starter gibt genau diese Grundsperre an den Shim. Die eine geplante Ausnahme ist
das spätere Profil `browser` (M7), das `AF_UNIX` für die IPC von Chromium braucht; es ist
`SocketFloor::BrowserUnixIpc` im Code des Starters und lässt sich aus keiner Profildatei setzen,
weil eine solche Datei aus einem geklonten Repository stammen kann. Das Typ-Argument wird mit
`0xff` maskiert, sodass `SOCK_NONBLOCK` und `SOCK_CLOEXEC` durchgehen. Alles andere, `AF_UNIX`,
`AF_NETLINK`, `AF_PACKET`, `AF_VSOCK`, `SOCK_DGRAM`, `SOCK_RAW`, bekommt `EPERM`.

`socketpair()` hat keine Regel und ist erlaubt: Es kennt nur `AF_UNIX`, verbindet zwei
Deskriptoren desselben Prozessbaums und ist kein Egress (Node und Bun brauchen es für die IPC
mit Kindprozessen, `CONVENTIONS.md` 4.11; `filter_allows_socketpair` in `seccomp.rs` und ESC-1
beweisen es).

Das Programm, das der Kernel ausführt, hat zwei Teile. Zuerst kommt ein handgeschriebener Vorspann:

| Gegenstand | Bedingung | Urteil |
|---|---|---|
| jeder Syscall | Architektur ist nicht die, für die der Shim gebaut wurde | Prozess beenden |
| jeder Syscall | Nummer hat das x32-Bit `0x40000000` gesetzt | `EPERM` |
| `seccomp` | Flag `SECCOMP_FILTER_FLAG_NEW_LISTENER` gesetzt | `EPERM` |
| `socket` | Familie nicht in `allow_families` | `EPERM` (Agent: über den Listener) |
| `socket` | Typ (`arg1 & 0xff`) nicht in `allow_types` | `EPERM` (Agent: über den Listener) |

Dann verweigert das seccompiler-Programm jeden Syscall der Sperrliste mit `EPERM` und erlaubt
den Rest. Die Grundsperre, `FLOOR` in `seccomp.rs`, wird in jedem Profil verweigert, auch wenn ein
Profil einen Namen vergisst:

| Syscall | Warum er verweigert wird |
|---|---|
| `ptrace` | einen benachbarten Prozess übernehmen |
| `io_uring_setup`, `io_uring_enter`, `io_uring_register` | Syscalls am Filter vorbei einreihen |
| `process_vm_readv`, `process_vm_writev` | Speicher eines anderen Prozesses lesen und schreiben |
| `pidfd_getfd` | einen Deskriptor aus einem anderen Prozess kopieren (HUM-203) |
| `keyctl`, `add_key`, `request_key` | der Schlüsselbund des Kernels |
| `kexec_load`, `kexec_file_load` | einen neuen Kernel laden |
| `init_module`, `finit_module`, `delete_module` | Kernel-Module austauschen |
| `bpf` | BPF-Programme laden |
| `perf_event_open` | Leistungszähler öffnen |
| `userfaultfd` | Seitenfehler im User-Space bedienen, der klassische Hebel, um ein Race im Kernel zu strecken |

Die letzten acht sind die übliche Härtung, die auch das Vorgabeprofil von Docker anwendet.
`pidfd_open` bleibt erlaubt, weil asyncio, Go und libuv es abfragen, und ohne `pidfd_getfd`
öffnet ein Prozess-Deskriptor nichts, was ein `kill` nicht ohnehin erreicht.

Ein Profil darf mehr verweigern, aber nur Namen aus `SYSCALLS` in `seccomp.rs`; ein unbekannter
Name beendet den Shim mit Exit 126, statt still verworfen zu werden. Über die Grundsperre hinaus sind
das: `mount`, `umount2`, `pivot_root`, `chroot`, `setns`, `unshare`, `reboot`, `swapon`, `swapoff`,
`acct`, `settimeofday`, `clock_settime`, `clock_adjtime`, `adjtimex`, `open_by_handle_at`,
`name_to_handle_at`, `personality`, `kcmp`, `quotactl`, `mbind`, `set_mempolicy`,
`get_mempolicy`, `migrate_pages`, `move_pages`, `fsopen`, `fsconfig`, `fsmount`, `fspick`,
`move_mount`, `open_tree`, `mount_setattr`, `vhangup`, `pidfd_open` und `socket` selbst. Das
mitgelieferte Vorgabeprofil verweigert genau die Grundsperre.

Maßgeblich ist die Quelle, nicht diese Seite: `humanitl-shim --rules` gibt die Regeltabelle aus,
die die aktuelle Umgebung erzeugen würde, und der Test `rule_table_lists_every_rule` gibt jede
Zeile aus. Der Test `security_doc_mentions_syscalls` schlägt fehl, wenn ein Syscall-Name aus
`seccomp.rs` auf dieser Seite fehlt.

**Prüfung (in der Sandbox).**

```sh
grep Seccomp /proc/self/status                       # "Seccomp: 2" (filter mode)
grep NoNewPrivs /proc/self/status                    # "NoNewPrivs: 1"
cat /proc/1/comm                                     # "humanitl-shim": PID 1 is the shim parent
grep Seccomp /proc/1/status                          # "Seccomp: 2"
stat -c %u /proc/1/mem; id -u                        # different: PID 1 is not dumpable
python3 -c 'import os; os.open("/proc/1/mem", os.O_RDWR)'                 # PermissionError
python3 -c 'import socket; socket.socket(socket.AF_UNIX)'                 # PermissionError
python3 -c 'import socket; socket.socket(socket.AF_INET, socket.SOCK_DGRAM)'  # PermissionError
python3 -c 'import socket; socket.socket(socket.AF_INET, socket.SOCK_STREAM)' # works
python3 -c 'import socket; socket.create_connection(("10.0.0.1",80),2)'   # ENETUNREACH
```

**Automatisiert.** ESC-1 deckt genau diese Proben ab, einschließlich `io_uring_setup`, eines
x32-Syscalls und der Proben an PID 1 und am Elternprozess des Shims (`pid1_*`, `shim_parent_*`,
`pidfd_getfd_self`; mit `ptrace_scope` 1 oder höher verweigert Yama `mem` und `pidfd_getfd`
schon selbst, diese Fälle sind dort `skip`, und `pid1_not_dumpable` trägt die Aussage). Zur
Laufzeit `IsolationCheck::SeccompActive`: Der Shim schreibt Prüfzeilen aus der laufenden Sandbox
auf seinen eigenen Deskriptor (`HUMANITL_REPORT_FD`), der Starter liest sie und macht daraus die
drei Ergebnisse. Der Beweis kommt aus der Sandbox, in der der Agent wirklich läuft, nicht aus
einer zweiten, die zum Testen gestartet wurde.

**Was ein Angreifer versuchen würde.** Ein setuid-Programm ausführen, um den Filter loszuwerden:
`NO_NEW_PRIVS` verhindert es. Einen Nachbarn mit `ptrace` übernehmen: `EPERM`. Syscalls über
`io_uring` am Filter vorbei einreihen: Die drei `io_uring_*`-Aufrufe werden verweigert. Denselben
Syscall unter seiner x32-Nummer aufrufen, eine klassische Umgehung von Filtern: Der Vorspann
fängt das. Einen Thread ohne Filter starten: Den gibt es nicht, Threads erben ihn. Über
`/proc/1/mem` oder `pidfd_getfd(2)` in PID 1 schreiben, um Code ohne den Filter des Agenten
auszuführen: PID 1 ist der Shim, trägt den Filter der Bridge und ist nicht dumpbar, und
`pidfd_getfd` steht in der Grundsperre (ESC-1 `pid1_mem_rdwr`, `pid1_pidfd_getfd`). Den Listener des
Filters an sich nehmen, um die eigenen Aufrufe mit „weiter" zu beantworten
(`SECCOMP_USER_NOTIF_FLAG_CONTINUE`): Der Listener lebt nur im Elternprozess, der nicht dumpbar
ist, also werden `/proc/<pid>/fd`, `/proc/<pid>/mem` und `pidfd_getfd(2)` dem Agenten verweigert,
selbst mit derselben UID und `kernel.yama.ptrace_scope = 0`
(`the_agent_cannot_reach_the_descriptors_of_the_parent` in
`daemon/bin/humanitl-shim/tests/shim.rs`). Der Elternprozess antwortet nie etwas anderes als
`EPERM`, und stirbt er, antwortet der Kernel `ENOSYS`: Die Tür bleibt zu, was auch immer mit dem
Listener geschieht. Einen eigenen Listener für einen neueren Filter bekommen: Beide Filter
verweigern `seccomp()` mit `SECCOMP_FILTER_FLAG_NEW_LISTENER`, und der Elternprozess lässt seinen
Listener nie los, auch nicht nach Fehlern, die der Agent herbeiführt
(`a_dropped_listener_does_not_free_the_agent_to_take_one` in `seccomp.rs`, ESC-1
`seccomp_no_own_listener`). Den Elternprozess kapern, der die Bridge hält: siehe K-04 in
[`THREAT-MODEL.md`](THREAT-MODEL.md#k-04-tcp-sockets-allowed-by-seccomp); damit ist nichts
gewonnen, denn er trägt ebenfalls einen Filter, und die Bridge kennt genau ein Ziel, den
aufzeichnenden Proxy.

### Was sichtbar wird und was nicht

Blockiert werden heißt nicht gesehen werden. Was an der einen Tür vorbei will, ein `ssh` an eine
nackte Adresse, ein UDP-Paket, `git://`, ein Unix-Socket, erreicht den Proxy nie: Es wird kein
Flow und steht weder in der Warteschlange noch im Verlauf. Damit das Fenster trotzdem zeigt, was
der Agent **versucht** hat, zählt der Shim, was der Filter verweigert (HUM-138):

- **Sichtbar:** jeder verweigerte `socket()`-Aufruf des Agenten und seiner Kindprozesse, gezählt
  pro Paar aus Familie und Typ, mit Anzahl, erstem und letztem Zeitpunkt und welche Hälfte des
  Tors verweigert hat (Familie oder Typ). Der Shim schreibt den Stand höchstens alle zwei
  Sekunden und einmal, nachdem der Agent endet; der Hintergrunddienst gibt ihn als
  `SandboxEvent.refusals` weiter, das Fenster zeigt ihn im Isolations-Reiter,
  `humanitl sandbox run` nach der Session. Gezählt, nicht protokolliert: höchstens sechzehn Paare
  plus ein Sammelfach für den Rest, sodass ein Agent in einer Schleife keine Flut erzeugt. Die
  Antwort kostet einen Kontextwechsel mehr, gemessen bei etwa 5 bis 30 µs pro verweigertem
  Aufruf; erlaubte Aufrufe erreichen den Listener nie.
- **Nicht sichtbar:** ein `connect()` zu einer Adresse draußen. Er ist kein verweigerter Aufruf
  (das `socket(AF_INET, SOCK_STREAM)` davor ist erlaubt), sondern scheitert an der leeren
  Routing-Tabelle mit `ENETUNREACH`. Aufrufe, die der Kernel ohne Nachfrage verweigert, werden
  ebenfalls nicht gezählt: die Sperrliste und jeder x32-Aufruf.
- **Ein Bericht, keine Garantie.** Ein Angreifer (b), der seine Versuche verbergen will, kann
  einen weiteren eigenen Filter laden, der `socket()` selbst mit `EPERM` beantwortet; der Kernel
  nimmt diese Antwort, und der Listener hört nichts. Der Aufruf wird trotzdem verweigert. Keine
  der drei Garantien hängt an einer Zeile dieses Berichts.

Automatisiert: `esc-1/refusals_reported` (`tests/escape/refusals-proof.sh`) lässt eine Sandbox
dreimal `socket(AF_UNIX)` und zweimal `socket(AF_INET, SOCK_DGRAM)` versuchen und verlangt genau
diese Zahlen im Bericht.

### Das Fenster zwischen `exec` und `SIGKILL`

Der Shim setzt nichts durch. Er schreibt seine fünf `CHECK`-Zeilen und startet direkt danach den
Agenten; die Durchsetzung geschieht auf dem Rechner (`CONVENTIONS.md` 4.12). Der Rechner liest den
Bericht deshalb, wenn der Agent schon läuft, und hält die Sandbox danach an. Dazwischen liegt
ein Fenster, in dem die Bridge steht, der Proxy annimmt und eine `allow`-Regel ohne Menschen
weiterleitet.

Normalerweise sind das Millisekunden. Mit bubblewrap oder Seatbelt ist die **Obergrenze** die Summe
zweier Fristen; mit einem Dienstverwalter ist die Zahl ein **Budget** aus
den Fristen seiner Befehle, keine Obergrenze:

| Weg | Bericht fehlt nach | Stopp | Grenze |
|---|---|---|---|
| Hintergrunddienst (`SandboxService`), bubblewrap oder Seatbelt | `REPORT_TIMEOUT` 5 s | `SIGKILL` sofort, `KILL_GRACE` 5 s zum Einsammeln | **10 s** |
| Hintergrunddienst, Stufe „Eigener Kernel" (systemd-Unit) | `REPORT_TIMEOUT` 5 s | `systemctl stop` (Frist 10 s), dann `systemctl kill` und `systemctl stop` (Frist je 10 s), dann `KILL_GRACE` 5 s zum Einsammeln | Budget **40 s** |
| `humanitl sandbox run`, `escape-launch` | `REPORT_TIMEOUT` 5 s | `SIGTERM`, `KILL_GRACE` 5 s, dann `SIGKILL`, `KILL_GRACE` 5 s | **15 s** |

Das Budget ist die Summe der Fristen der Befehle an den Dienstverwalter; im Normalfall endet
die Sandbox mit dem ersten dieser Befehle. Eine Obergrenze ist
es nicht: Läuft ein Befehl über seine Frist, beendet der Hintergrunddienst ihn und wartet danach ohne Grenze
auf ihn, sodass ein `systemctl`-Befehl im ununterbrechbaren Schlaf es verlängert. Die
10 s von bubblewrap und Seatbelt bestehen nur aus Signalen und begrenzten Wartezeiten. Folgt kein
Exit-Status, gilt die Session nicht als gestoppt: `SANDBOX_029` ist blockierend, der Hintergrunddienst hält
die Sandbox weiter registriert und nimmt keinen neuen Start an, bis ein Stopp sie beendet.

Kein Weg in die Sandbox ist ausgenommen, und die Escape-Tests sagen über dieses Fenster nichts:
Sie messen von innen. Es zu schließen hieße, dass der Proxy Verbindungen verweigert, solange die
Isolation der laufenden Session nicht bewiesen ist; das ist ein eigenes Issue und nicht gebaut.
Bis dahin gilt: Eine rote Isolationsprüfung **hält** die Session **an**, sie **verhindert** sie
nicht (K-15 in [`THREAT-MODEL.md`](THREAT-MODEL.md#k-15-the-window-between-exec-and-sigkill)).

Der Stopp hängt nicht an dem Client, der die Session gestartet hat. Der Hintergrunddienst entscheidet an
den gemessenen Ergebnissen und hält die Sandbox an, bevor er sie sendet; ob der Client seinen
Ereignisstrom noch liest, entscheidet nur, ob er die Ergebnisse sieht. Ein Client, der den Strom
nach `Status(starting)` schließt, ändert weder das Urteil noch den Stopp, und nach drei grünen
Ergebnissen laufen die Ordnerprüfung und der Registereintrag des Starts wie für einen Client, der
bleibt (`a_client_that_leaves_does_not_keep_a_red_sandbox_running` und
`a_client_that_leaves_still_gets_its_start_registered` in
`daemon/crates/ipc/tests/sandbox_start.rs`). Der Befund, an dem die Session beendet wurde, steht
zudem in der Zusammenfassung der Session in der Aufzeichnung (`stopped_by`, geliefert von
`GetSessionSummary`) und im Protokoll des Hintergrunddienstes; ein Client, der nicht zugehört hat, findet ihn
dort. Kommt der Faden, der die Sandbox beendet, nicht zurück, schickt der Hintergrunddienst sofort `SIGKILL`
über den gemerkten Griff und beendet sie über das Backend auf einem eigenen Faden; ohne belegtes
Ende bleibt sie registriert wie oben beschrieben.

## 5. Erklärte Seitenkanäle

Das ist der wichtigste Abschnitt. Ein Sicherheitsversprechen, das seine Ausnahmen versteckt, ist
keines. Alle Kanäle unten werden in der Anwendung angezeigt, nicht versteckt.

| Kanal | Warum es ihn gibt | Was Humanitl in 0.1 tut | Später |
|---|---|---|---|
| LLM-Durchleitung | der Agent muss Code an das Modell schicken | eine Regel genau auf Host, Port, Schema, Methoden und genaue Inferenz-Endpunkte; gestreamt, vollständig aufgezeichnet, mit Warnung nach Funden durchsucht; bernsteinfarbene Zeile in der Isolationsanzeige | Warten auf Entscheidung bei Funden, Ratenbegrenzung |
| `/work` (Lesen und Schreiben) | der Agent muss Dateien schreiben | nur ein Unterpfad wird gebunden; Hook-, CI- und Editor-Verzeichnisse und Secret-Dateien verdeckt; Zusammenfassung der Session mit berührten Dateien, nach außen zeigenden Symlinks und einem Secret-Scan über den Diff | Git-Operationen aus dem Fenster auf der Host-Seite |
| Terminal-Ausgabe | der Mensch liest, was der Agent schreibt | der Hintergrunddienst filtert jeden Bytestrom, bevor ein Client ihn sieht (Erlaubnisliste); Banner „Ausgabe des Agenten ist nicht vertrauenswürdig" | |
| Host-Namen im Log | blockierte Anfragen bleiben sichtbar | dokumentiert; der Export enthält Hosts, Pfade, Header und Bodies im Klartext, außer den Werten von [Headern mit Zugangsdaten](#zugangsdaten-in-headern-312), und sagt das vor dem Schreiben | optionales Pseudonymisieren der Hosts |
| Paket-Caches | wiederholte Installationen | Caches pro Projekt, nie über Vertrauensstufen hinweg geteilt | schreibgeschützte Start-Caches |
| die Zugangsdatei eines isoliert installierten Agenten | eine erneuerte Anmeldung muss die Session überdauern | nur die eine Datei, die der Adapter nennt, geht zurück, ohne einem Link zu folgen geöffnet, höchstens 64 KiB, gegen das Format des Adapters und die gespeicherte Datei geprüft, nie älter und nie von einem anderen Konto, atomar unter einer Sperre geschrieben, jedes Ergebnis im Audit-Log mit den SHA-256 beider Dateien; `agents.<id>.credential_writeback = false` schaltet es ab; mit `agents.encrypt_credentials = true` versiegelt auf der Platte mit einem Schlüssel aus dem Schlüsselbund (HUM-523) | der Hintergrunddienst entschlüsselt für jede Session; der Schlüssel wird nicht rotiert |

### 5.1 Die LLM-Durchleitung

*Warum es sie gibt.* Der Agent muss Code an das Modell schicken, sonst arbeitet er nicht. Wartete
jede Inferenz auf eine Entscheidung, müsste ein Mensch mehrmals pro Minute bestätigen; das hält niemand
durch, und nach zwei Stunden klickt er alles blind weg.

*Was Humanitl tut.* Die Durchleitung ist eine Regel, kein Loch im Filter: genau ein Host, ein
Port, ein Schema und eine Liste von Endpunkten, jeder nur mit der Methode, die er braucht. Eine
Regel trägt eine Liste von Methoden für alle ihre Pfade, deshalb ist die Durchleitung je Satz
von Methoden eine Regel (HUM-568): `POST` an den Endpunkten, die rechnen, `GET` an denen, die
Auskunft geben (die Modellliste und `tags`, `ps` und `version` von Ollama), und `POST` mit `GET`
nur an einem Pfad, den der Mensch selbst in `llm.passthrough_paths` schreibt. Ein `GET` an einen
Inferenz-Endpunkt oder ein `POST` an die Modellliste wartet auf eine Entscheidung. Ein Eintrag nennt einen Endpunkt und nie eine ganze API-Fläche. Die Vorgabe von
`llm.passthrough_paths` ist `["/v1/", "/api/"]`, und Humanitl leitet diese beiden nicht als
Präfixe durch: Beide würden Aufrufe abdecken, die den Server verändern (`POST /api/pull`,
`POST /api/create`, `DELETE /api/delete`, `POST /v1/files`, `/v1/uploads`, `/v1/vector_stores`,
`/v1/fine_tuning/jobs`, `POST /v1/load_lora_adapter` von vLLM). Es erweitert sie zu den dreizehn
Endpunkten, die Inferenz ausführen oder Auskunft geben: `/v1/chat/completions`, `/v1/completions`,
`/v1/responses`, `/v1/embeddings`, `/v1/models` und `/api/chat`, `/api/generate`, `/api/embed`,
`/api/embeddings`, `/api/tags`, `/api/show`, `/api/ps`, `/api/version`. Hat `llm.endpoint` ein
Pfadpräfix (`https://host/api/v1/`), liegen die fünf OpenAI-kompatiblen Endpunkte unter dieser
Basis, und die acht Ollama-Endpunkte fallen weg, weil es die native Ollama-API nur an der
Wurzel eines Servers gibt (HUM-261).

Jeder dieser erzeugten Endpunkte passt genau, nicht als Präfix: `/v1/models` passt auf
`/v1/models` und `/v1/models?x=1`, aber nicht auf `/v1/models/delete`, `/v1/models/` oder
`/v1/models%2Fdelete`; nichts wird dekodiert, jede andere Schreibweise wartet auf eine Entscheidung. Ein Pfad,
den der Mensch selbst in `llm.passthrough_paths` schreibt, bleibt ein Präfix und deckt alles
darunter ab. In einer Regel endet ein genauer Eintrag mit `?` (`/v1/models?`), und mit `??`,
wenn die Anfrage keine Query tragen darf. Ein Pfad mit
einem `..`-Segment passt nie auf ein Präfix, weil nur der Server ihn auflöst; dasselbe gilt für
jede Regel, die eine Anfrage durchlässt (`allow`, `redact`) und ein Pfadmuster oder Präfixe
trägt, auch wenn er als `%2e%2e` oder `..;` getarnt ist (HUM-204). Jede andere Anfrage an
denselben Host wartet wie üblich auf eine Entscheidung.

Die Adapter der Agenten mit eigenem Anbieter paaren Methode und Pfad genauso: Claude Code `POST`
an `/v1/messages` und `/v1/messages/count_tokens`; Codex `POST` an `/responses` und `GET` an
`/models` unter seiner Basis (sein WebSocket an `/responses` ist ein Upgrade, das keine Regel
der Durchleitung trifft, und wartet auf eine Entscheidung); die Antigravity CLI mit Schlüssel `POST` nur an
`models/{model}:generateContent` und `:streamGenerateContent` und `GET` nur an die Modellliste
`models`, in `/v1beta` und `/v1`.

<a id="the-connection-checks-of-claude-code-360"></a>
#### Die Verbindungsprüfungen von Claude Code (#360)

Bevor seine Anmeldung erscheint, fragt Claude Code zwei Adressen, ob sie antworten, und endet nach
10 Sekunden ohne Antwort: `GET https://api.anthropic.com/api/hello` und
`GET https://platform.claude.com/v1/oauth/hello` (gemessen mit Claude Code 2.1.357 in einer
Debian-13-VM am 2026-12-23). In einer Session von Claude Code, die mit der Anthropic-API selbst
spricht, gehen genau diese beiden Anfragen ohne Halt hinaus: nur `GET`, nur `https` an Port 443,
nur dieser Host und dieser Pfad, und nur ohne Query. Jede andere Anfrage an beide Hosts wartet auf
eine Entscheidung, auch die Anmeldung.

Diese beiden Regeln sind nicht die Durchleitung. Sie sind gewöhnliche mitgelieferte Regeln am Ende
der Reihenfolge: Eine Regel von dir oder aus einem Profil geht vor, eine Sperre hält die Prüfungen
also auf, und du kannst jede der beiden auf der Regelseite abschalten. Sie stehen dort mit einer
Notiz, und jede Anfrage steht im Verlauf als von ihrer Regel entschieden. Mit einem Gateway oder
einem eigenen Modellserver (`llm.endpoint`), mit `llm.cloud = "block"` und in den Wartungsläufen
der isolierten Installation gibt es die Regeln nicht.

*Was offen bleibt.* Eine Regel sieht weder die Header noch den Body einer Anfrage. Ein Agent könnte
Daten hineinlegen und sie ohne Halt an diese beiden Adressen des Anbieters schicken. Die Detektoren
durchsuchen sie wie unter jeder `allow`-Regel: Ein Fund wird mit der Anfrage aufgezeichnet, und mit
`hold.hard_block_checksum_secrets` wird ein durch Prüfsumme bestätigtes Secret blockiert
(`HOLD_004`); jeder andere Fund hält sie nicht auf. Ein Body wird bis `limits.preview_cap_bytes`
durchsucht. Der Wert eines Headers mit Zugangsdaten wird ebenfalls durchsucht, der Verlauf zeigt
aber nur seine Länge ([Zugangsdaten in Headern](#credentials-in-headers-312)); was darin
hinausging, siehst du später also nicht.

<a id="recording-and-warnings-of-the-passthrough"></a>
#### Aufzeichnung und Warnungen der Durchleitung

Der Verkehr wird vollständig aufgezeichnet und läuft durch die Detektoren für Funde; ein Fund
erzeugt eine Warnung (`LLM_005`, mit Host und Anzahlen und nie mit dem gefundenen Wert), hält
aber nicht an. Jeder Fund bleibt mit seiner Anfrage aufgezeichnet und im Verlauf sichtbar.
Agenten schicken mit jedem Zug das ganze Gespräch erneut, deshalb kommt die Warnung nur für eine
Anfrage, die mindestens einen Fund trägt, vor dem an diesem Endpunkt (`host:port`) in dieser
Session noch nicht gewarnt wurde oder zuletzt vor 15 Minuten oder länger; sie sagt, wie viele neu
sind und wie viele die Anfrage insgesamt trägt (HUM-354). Der Hintergrunddienst merkt sich, wovor er
gewarnt hat, als Art des Detektors plus den Werte-Hash, den der Fund ohnehin trägt, nur im
Speicher und pro Endpunkt begrenzt. Der Speicher wird geleert, sobald eine Session startet,
ein Eintrag verfällt 15 Minuten nach seiner Warnung, und ein Fingerabdruck, der verfallen oder
aus der Begrenzung gefallen ist, warnt erneut. Eine Warnung, die kein offenes Fenster erreicht
hat, wird deshalb von der nächsten Anfrage mit demselben Fund wiederholt, sobald der Eintrag
verfallen ist oder eine neue Session begonnen hat; ohne eine solche Anfrage folgt keine Karte, und
der Fund bleibt nur im Verlauf seiner Anfrage sichtbar. Eine Ausnahme: Mit eingeschaltetem `hold.hard_block_checksum_secrets` blockiert die Durchleitung eine Anfrage,
die ein durch Prüfsumme bestätigtes Secret trägt (API-Schlüssel, JWT, IBAN, Kreditkarte), als
System mit `HOLD_004`, statt sie durchzulassen (HUM-159). Weil das Modell meist im lokalen
Netzwerk steht, trägt die Regel `allow_private: true`; sie ist die einzige Regel, die bewusst in
private Adressbereiche zeigt. Das Recht ist an diese eine Regel und diese eine Anfrage gebunden.
In der Isolationsanzeige ist der Kanal eine vierte, bernsteinfarbene Zeile mit dem konkreten
Endpunkt.

*Was offen bleibt.* Steht in `llm.endpoint` ein Name statt einer Adresse, entscheidet der
Resolver, wohin die Durchleitung führt, und er entscheidet für jede Anfrage neu. Wer diesen
einen Namen kontrolliert (ein per DHCP angekündigter DNS in einem fremden WLAN, ein
kompromittierter Router), kann die Durchleitung zwischen zwei Anfragen auf einen anderen Rechner
umlenken, und weil die Regel `allow_private` trägt, sind der Router selbst oder
`169.254.169.254` gültige Ziele. Abhilfe ist eine Adresse statt eines Namens oder ein fester
Eintrag unter `resolver.overrides`, der den Namen an genau eine Adresse bindet, bevor jemand
gefragt wird.

*Was der Nutzer tun sollte.* Nur einen Rechner eintragen, den er kontrolliert. Kein geteilter
Ollama-Server ohne Authentifizierung in einem Firmennetz. Die IP-Adresse bevorzugen oder den
Namen unter `resolver.overrides` festlegen. Wer keinen eigenen Rechner hat, schaltet die
Durchleitung ab und lässt auch die Inferenz anhalten: unbequem, aber ehrlich. Einmal pro Start
auf Zeile 4 der Isolationsanzeige schauen.

#### Cloud-Inferenz (HUM-516)

Mit einem Modell in der Cloud fließen über die Inferenz auf jeden Fall Daten ab: Prompts, die
Dateien, die der Agent liest, und die Ausgaben seiner Werkzeuge gehen als Teil seiner Anfragen an
den Anbieter. Das ist die Durchleitung bei ihrer Arbeit, kein Leck der Sandbox: Humanitl isoliert das
System und hält jede andere Verbindung an, die keine Regel erlaubt; die Inferenz selbst ist bewusst freigegeben. Die
Sicherheitsaussage bleibt wahr, weil die Durchleitung eine erklärte Freigabe ist, und der Anbieter
gehört zu dem, dem der Mensch vertraut, solange er ihn nutzt.

Humanitl macht den Fall sichtbar, statt ihn still durchzulassen. Der Hintergrunddienst leitet ihn aus dem Host
des Modell-Endpunkts ab, den der Adapter des Agenten nennt (`llm.endpoint` für OpenCode und pi; ein
Adapter mit eigenem Anbieter wie Claude Code nennt diesen): Ein Endpunkt auf dem Loopback, an einer
privaten Adresse, unter `.local`, `.lan`, `.home.arpa` oder `.internal` oder ein gespeicherter
Server mit `llm.servers.NAME.local = true` ist lokal; jeder andere Host ist ein Anbieter außerhalb
dieses Rechners. Aufgelöst wird dafür nichts (ADR-0006); ein öffentlicher Name eines eigenen Servers
gilt deshalb als außerhalb, bis er markiert ist, und die Markierung gilt nur der Herkunft ihres
Servers und fällt weg, wenn der Endpunkt auf eine andere wechselt. Der Hinweis (`LLM_010`) steht als
orangefarbenes Tag mit dem Namen des Anbieters in der Kopfzeile der Session, bei jedem Start von
`humanitl run` und `go`, in `humanitl sessions`, als Zeile `inference` in `humanitl doctor` und einmal
beim Wählen des Agenten oder Endpunkts. Der erste Start mit einer Kombination aus Agent und Anbieter
fragt nach einer Bestätigung (Dialog in der App, Frage im Terminal; mit `--yes`, `--json` oder ohne
Terminal eine Zeile auf stderr und kein Warten). Der Hintergrunddienst hält die Bestätigung je Agent und
Anbieter in seinem Datenverzeichnis (`cloud-inference.toml`), nie im Projekt und nie in der App;
weder der Agent noch ein geklontes Repository kann sie ausstellen. Der Hintergrunddienst setzt die Frage selbst
durch: Er entscheidet an der ganz aufgelösten Konfiguration jedes Starts, `--llm URL` eingeschlossen,
und lehnt einen Start mit einer unbestätigten Kombination mit `LLM_011` ab, außer die Anfrage
bestätigt genau diesen Agenten und Anbieter oder sagt, dass der Hinweis für genau sie ohne Terminal
gezeigt wurde; ein Client, der den Hinweis
überspringt, scheitert sichtbar statt still zu starten. `humanitl sandbox run`, das im eigenen
Prozess startet, fragt genauso. Bestätigt, blockiert der Hinweis nichts.

**Die eigenen Provider eines Agenten (GitHub #112).** `agents.<id>.inference` entscheidet je
Agent, wohin seine Inferenz geht. `model-server`, die Vorgabe, schickt sie nur an den Modellserver,
den Humanitl einstellt; ein Agent, der nur so ein Modell erreicht (OpenCode, pi), startet ohne ihn
nicht (`LLM_012`), statt gegen eine Adresse zu starten, die ins Leere führt. `own` ist ein Opt-in,
im Profil im Repository gesperrt, für einen Adapter, der die eigenen Provider seines Agenten erklärt:
heute nur OpenCode, dessen eingebauter Provider OpenCode Zen (auch mit seinen freien Modellen) nur
dem eigenen Client von OpenCode antwortet. Mit `own` schreibt Humanitl dem Agenten weder Provider
noch Modell, und die Durchreiche deckt genau die Inferenz-Pfade, die der Adapter erklärt, nur mit
`POST`: für OpenCode `/zen/v1/{chat/completions,responses,messages}`,
`/inference/openai/v1/{chat/completions,responses}`, `/inference/anthropic/v1/messages` und die
Generate-Aufrufe unter `/inference/google/v1beta/models/` auf `opencode.ai`, nie den ganzen Host;
die Sperren auf `opencode.ai/share/**` und `models.opencode.ai` bleiben. Prompts, die Dateien, die
der Agent liest, und die Ausgabe seiner Werkzeuge gehen dann an `opencode.ai`; der Hinweis auf
Cloud-Inferenz (`LLM_010`) gilt, und der erste Start fragt nach der Bestätigung (`LLM_011`), die
niemand an Stelle des Menschen gibt. Jeder andere Anbieter, den der Agent selbst verbindet
(`/connect` von OpenCode), hat keine Durchreiche, und seine Anfragen warten wie jede andere
auf eine Entscheidung. Der Agent bekommt in diesem Modus keinen Schlüssel von Humanitl; dieser Schlüssel
bleibt an jedem Ziel ein Fund. Ein Adapter ohne erklärte eigene Provider lehnt `own` mit `LLM_013`
ab.

#### Sperre der Cloud-Inferenz (GitHub #113)

`llm.cloud = "block"` macht aus dem Hinweis oben eine Ablehnung: Die Inferenz bleibt auf diesem
Rechner oder im eigenen Netz. „Lokal" ist genau, was keinen Hinweis auf Cloud-Inferenz auslöst
(Loopback, private Adressen, `.local`, `.lan`, `.home.arpa`, `.internal`, ein gespeicherter Server
mit `local = true`); eine zweite Lesart gibt es nicht. Mit der Sperre:

- Ein Start, dessen Agent seine Inferenz nach außen schicken würde (ein Modellserver, der nicht
  lokal ist, oder `agents.<id>.inference = "own"`), wird mit `LLM_014` abgelehnt, und der Befund
  nennt die Ebene, die gesperrt hat. Keine Bestätigung hebt das auf:
  `Start.acknowledge_cloud_inference` und ein gezeigter Hinweis werden übergangen, der Befund sagt
  es, und nichts wird gemerkt. `humanitl sandbox run`, das am Tor des Hintergrunddienstes vorbei startet, prüft
  die Sperre selbst, und die Frage vor einem Start (`check_cloud_inference`) antwortet mit
  `LLM_014`, statt zu fragen.
- Als zweite Sperre enthält die Durchreiche einer Session keine Regel zu einem Host, der nicht
  lokal ist: Auch ein Weg am Tor vorbei findet keinen ungehaltenen Weg hinaus, und jede Anfrage
  dorthin wartet wie jede andere auf eine Entscheidung.
- `humanitl llm server add`, `use`, `edit`, eine Zuordnung zu Projekt oder Profil und die Wahl des
  Servers in der App lehnen einen Server außerhalb mit demselben Code ab (`LlmServers`), und
  `config.toml` bleibt, wie sie war. Es gibt nie einen Rückfall von einem lokalen Server auf einen
  außerhalb.

Es gilt der strengste Wert aller Ebenen, die ihn setzen: `config.toml`, ein Profil, das
Profil im Repository, die Projekteinstellungen, die Umgebung, die Session (`humanitl run --llm-cloud block`) und
die Sperre der Firma. Jede davon kann die Sperre einschalten; keine schaltet ein `block` einer anderen
Ebene aus. Das zählt vor allem für das Profil im Repository, das der Agent in einer Session mit
beschreibbarem Ordner schreiben kann: Das `allow` eines Repositorys lockert nie das `block` des
Menschen, und ein `allow` in den Projekteinstellungen über einem `block` darunter ist `CONFIG_024`.
`humanitl doctor` zeigt den wirksamen Wert und seine Ebene in der Zeile `inference` und lässt diese
Zeile mit `LLM_014` scheitern, solange die eingestellte Inferenz nach außen ginge.

**Verbindungen, die Humanitl selbst aufbaut.** Die Sperre gilt der Inferenz des Agenten. Die
eigenen Verbindungen von Humanitl tragen keinen Prompt und keine Datei des Agenten; sie stehen hier,
damit jeder, der die Inferenz sperrt, weiß, was sonst hinausgeht:

- die Update-Prüfung, höchstens einmal am Tag, bei GitHub
  (Abschnitt „Updates from inside the app“ der englischen Fassung), nur wenn ein Mensch sie
  eingeschaltet hat; ihr eigener Schalter ist `update.check`, seit GitHub #204 aus als Vorgabe,
  den die Sperre nicht ändert (ADR-0025, [Anfragen, die Humanitl von sich aus
  stellt](#anfragen-die-humanitl-von-sich-aus-stellt));
- nur auf Wunsch: die Probe eines Modellservers (`humanitl llm test`, die Prüfung in den
  Einstellungen), die Suche nach Modellservern im eigenen Netz (`humanitl llm discover`), die
  Prüfung eines Entscheidungs-Proxys (`egress.check`) und das Installieren eines Updates.

#### Der Zugangsschlüssel des Modells (HUM-140)

*Wo er liegt.* Im Schlüsselbund des Systems über den Secret Service (`gnome-keyring`, `kwallet`),
angesprochen mit `secret-tool` aus `libsecret-tools`, unter den Attributen `service=humanitl` und
`account=llm`. Der Schlüssel reist über `stdin` hinein und über `stdout` hinaus, nie auf der
Kommandozeile von `secret-tool`. Antwortet der Secret Service nicht (kein `secret-tool`, kein
Session-Bus, ein Fehler oder keine Antwort in der Frist), liegt er in
`$XDG_DATA_HOME/humanitl/keys/llm.key` mit `0600` in einem Verzeichnis mit `0700`; das meldet
`CONFIG_019`, bei gesperrtem Schlüsselbund `CONFIG_028` und ohne Anmelde-Schlüsselbund `CONFIG_029`,
und das Formular sagt, welcher der beiden Fälle gilt. Wer einen Schlüssel ablegt oder entfernt, hat
zwei Minuten für das Passwortfenster eines gesperrten Schlüsselbunds; jeder andere Aufruf bekommt
20 Sekunden. Ein Stand oder eine Prüfung der Verbindung öffnet kein Fenster: Sie melden einen gesperrten
Schlüsselbund als `CONFIG_026` und einen, der nicht rechtzeitig antwortet, als `CONFIG_030`, nie als
fehlenden Schlüssel. Die Datei wird nur gelesen,
wenn sie diesem Konto gehört, kein Symlink ist und für niemanden sonst lesbar ist (sonst
`LLM_009`). `config.toml` enthält nie den Schlüssel, nur seinen Verweis `llm.api_key_ref`
(`secret-service:humanitl/llm`, `keychain:humanitl/llm` oder `file:llm`). Gesetzt wird er über den RPC `LlmKey`, aus dem
Formular, mit `humanitl llm key set`, das ihn von `stdin` liest, oder in der Einstellungsansicht
`humanitl settings`, ohne Echo getippt und einmal geschickt (GitHub #7), nie über `SetConfig`;
keine Antwort des Hintergrunddienstes trägt ihn zurück. Die Einstellungsansicht überschreibt ihren
Eingabepuffer bei jedem Löschen, Abbrechen, Wachsen und Fallenlassen, ebenso den Text eines
Einfügens, sobald er übernommen ist; bis zum Bau der Anfrage bleibt der Schlüssel unter
`Zeroizing`. Kopien, die sie nicht überschreiben kann, bleiben: das Feld der Anfrage, die tonic
übergeben wird, die Puffer, in die prost und tonic sie kodieren, und die Lesepuffer von
crossterm.

*Unter macOS (HUM-349).* Der Schlüsselbund ist der Anmelde-Schlüsselbund (das Keychain),
angesprochen mit dem Systemwerkzeug `/usr/bin/security`, mit demselben Dienst `humanitl` und dem
Konto `llm`, dem Verweis `keychain:humanitl/llm` und denselben Fristen; ein gesperrtes Keychain ist `CONFIG_026`. Eine Client-Bibliothek
gibt es nicht: Die App ist nur ad-hoc signiert, ein Eintrag, dessen Zugriffsliste unserem Programm
vertraute, fragte also nach jedem Update. Ein von `security` angelegter Eintrag vertraut diesem von
Apple signierten Werkzeug, und nur ihm; kein `-A`, kein `-T`. Der Schlüssel geht über `stdin` an
`security -i`, nie auf dessen Kommandozeile, und kommt über `stdout` zurück. Weil der Exit-Code von
`security -i` nichts beweist (eine Zeile, die es nicht verarbeiten kann, kann mit 0 enden), liest
der Hintergrunddienst den Eintrag zurück und vergleicht ihn, bevor er den Schlüssel als gespeichert meldet.
Ein Schlüssel, den `security` nicht unverändert tragen kann (Zeichen außerhalb des druckbaren ASCII
oder ein Befehl über 4000 Bytes), erreicht das Werkzeug nie. Nimmt das Keychain den Schlüssel nicht
an, etwa weil es in einer Session ohne Bildschirm gesperrt ist, liegt der Schlüssel wie unter Linux
in der `0600`-Datei, und `CONFIG_019` sagt es, mit dem Grund. Ein Schlüssel, der schon in dieser
Datei liegt, wirkt über seinen `file:`-Verweis weiter; setzt man erneut einen Schlüssel, zieht er
ins Keychain um, und die Datei wird entfernt. Ein Eintrag im Keychain steht dem Konto genauso offen
wie der Secret Service: **Jeder Prozess dieses Kontos, der außerhalb der Sandbox läuft, kann ihn
mit `security find-generic-password -s humanitl -a llm -w` lesen**, ohne Rückfrage, weil die
Zugriffsliste diesem Werkzeug vertraut und nicht einem Aufrufer. Gegenüber dem Agenten hält das
Keychain wie der Secret Service: Das Seatbelt-Profil erreicht kein `securityd` (Mach-Dienste sind
eine Erlaubnisliste ohne ihn), und `~/Library/Keychains` liegt in `/Users`, das nicht lesbar ist.
`/usr/bin/security` selbst darf in der Sandbox gestartet werden; es findet dort nichts. Der Agent
bekommt den Schlüssel nur als Sandbox-Datei der Session.

*Mehrere gespeicherte Server (HUM-289).* `config.toml` darf mehrere Modellserver unter
`[llm.servers.<name>]` enthalten, jeden mit eigenem Endpunkt und eigenem Schlüsselverweis; der
Schlüssel eines neuen Servers liegt unter `account=<name>` (`secret-service:humanitl/<name>`),
der aus einer älteren Konfiguration übernommene Server behält `account=llm`, und keine zwei
Server teilen sich einen Eintrag. `llm.active` nennt den, der gilt, und die flachen Schlüssel
`llm.endpoint` und `llm.api_key_ref` sind seine Sicht: Nur der Origin des aktiven Servers
bekommt den gespeicherten Schlüssel, beim Start einer Session und in der Probe, und nur er ist die
Durchleitung der nächsten Session. Eine Probe, die einen gespeicherten Server nennt
(`ProbeLlmRequest.server`), schickt den Schlüssel dieses Servers, und nur, wenn die geprüfte
Adresse den Origin dieses Servers hat (Schema, Host, Port); der Schlüssel eines Servers geht nie
an den Origin eines anderen. Eine Regel gilt beim Laden und erneut bei jeder Verwendung (der
Schlüssel des Agenten beim Start, die Probe ohne Server): Ein Schlüsselverweis wirkt nur
zusammen mit dem Endpunkt desselben Eintrags. Setzt die Umgebung oder die Kommandozeile
`llm.endpoint` oder `llm.api_key_ref` über dem aktiven Server, oder kommen ohne gespeicherte
Server die beiden flachen Schlüssel aus verschiedenen Schichten, wird der gespeicherte Schlüssel
zurückgehalten (`CONFIG_021`). Gibt es gespeicherte Server und nennt `llm.active` keinen davon,
sind Endpunkt, Modelle und Schlüssel alle nicht gesetzt (`CONFIG_021`). Zwei Server, die sich
einen Verweis teilen, bekommen für keinen der beiden den Schlüssel, und nie wird ein Schlüssel
in einen geteilten Verweis geschrieben. Ein Schlüssel wird einem Server nur zugeordnet, wenn der
Eintrag nach dem Speichern des Schlüssels unverändert ist (gleicher Name, gleicher Endpunkt);
sonst wird der gespeicherte Eintrag wieder gelöscht. Ein Wechsel gilt für die nächste Session;
eine laufende Session behält den Server, den Schlüssel und die Durchleitung, mit denen sie
gestartet ist, und der aktive Server lässt sich nicht entfernen, während eine Session läuft oder startet; kein Wechsel und keine Entfernung, die einen Schlüssel löscht, geschieht, während ein Start seine Konfiguration auflöst, und Endpunkt oder Schlüsselverweis eines Servers ändern sich nie, während sein Schlüssel gespeichert wird (eine Sperre für den Hintergrunddienst und die Kommandozeile). Das Entfernen eines Servers löscht seinen
Eintrag im Schlüsselbund auf Wunsch, und nur, wenn kein anderer Server darauf verweist.

*Ein Schlüssel je Agent (GitHub #199).* Ein Agent, der mit seinem eigenen Anbieter spricht
(Claude Code, Codex, Antigravity; `AgentCapabilities.own_key`), darf einen eigenen Schlüssel
haben, auf den `agents.<id>.api_key_ref` verweist (`secret-service:humanitl/agent-<id>`,
`keychain:humanitl/agent-<id>` oder `file:agent-<id>`). Er wird abgelegt wie der Schlüssel des
Modells, über `LlmKey` mit `agent`, von `humanitl agents key set <agent>` (liest ihn von `stdin`,
nie von der Kommandozeile) oder aus dem Anmeldeschritt der geführten Einrichtung; `config.toml`
trägt nur den Verweis, keine Antwort trägt den Schlüssel zurück, und ein Verweis, der keiner
ist, wird beim Laden abgelehnt, ohne das Gefundene zu wiederholen. Rangfolge: Eine Session
dieses Agenten bekommt seinen eigenen Schlüssel vor `llm.api_key_ref`, und mit ihm fällt der
Modellserver für diese Session weg (Endpunkt, Modelle und gespeicherte Server); der eigene
Schlüssel geht so nur an den eigenen Anbieter des Agenten und nie an einen Server, für den ihn
niemand eingegeben hat. Durchleitung, Hinweis auf Cloud-Inferenz und Maske der Aufzeichnung
folgen derselben aufgelösten Konfiguration. `llm.api_key_ref` bleibt der Rückfall für jeden
Agenten ohne eigenen Schlüssel und der Schlüssel des Modellservers; ein Agent, der ein Modell
nur über den Modellserver erreicht, nimmt nie einen eigenen. Eine Session bekommt genau einen
Schlüssel: den ihres eigenen Agenten, nie den eines anderen. Ein eigener Schlüssel wird nie über
einen Eintrag im Schlüsselbund gelegt, auf den ein Server, der gemeinsame Verweis oder ein
anderer Agent verweist, und sein Entfernen löscht den Eintrag nur, wenn nichts anderes darauf
verweist.

**Ein Server je Projekt, Profil oder Session (HUM-400).* Der Schlüssel `llm.server` nennt einen der
gespeicherten Server für eine Session und geht `llm.active` vor: `humanitl run --llm NAME` (oder
das Feld des Starts, `Start.llm_server`) geht dem Profil im Repository vor, das Profil im Repository einem
Profil der Session, und ein Profil der Session `llm.active`. **Die Vertrauensgrenze der
Durchleitung ist damit der gespeicherte Server, den die Session aufgelöst hat**, nicht mehr „der
aktive Server": Nur sein Endpunkt ist die Durchleitung der Session, nur sein Origin bekommt
seinen Schlüssel, und die Maske der Aufzeichnung und `http://humanitl.internal/` nennen diesen
Server. Die Prüfung des Schlüssels beim Start vergleicht mit der Wahl der Session, nie mit dem
aktiven Server aus `llm.active`, und der Hintergrunddienst baut Durchleitung, Schlüsseldatei und Maske aus der
Konfiguration, die für diesen Start aufgelöst wurde (eine Session je Hintergrunddienst: der nächste Start
ersetzt sie). `humanitl sandbox run` startet die Sandbox im eigenen Prozess und kann die Session
des Hintergrunddienstes nicht umstellen; es startet nicht, sobald die Durchleitung, die seine eigene
Konfiguration bekäme (mit der Funktion des Hintergrunddienstes gebaut und als Schema, Host, Port, Methoden und
genaue Inferenzpfade verglichen), nicht die ist, die der Hintergrunddienst hält, für jede Wahl eines Servers
und für einen Endpunkt ohne einen (`CONFIG_021`, mit `humanitl run` als Weg), damit nie ein
Agent mit dem einen Server spricht, während der Proxy den anderen durchlässt. `llm.server` wählt
nur: Endpunkt, Modelle und Schlüssel kommen immer aus dem Eintrag,
den der Nutzer unter `[llm.servers.<name>]` gespeichert hat, jeder andere Schlüssel unter `llm`
bleibt für ein Profil im Repository gesperrt, und ein Name ohne gespeicherten Eintrag lässt gar keinen
Endpunkt und keinen Schlüssel gelten. Ein solcher Name fällt nie auf `llm.active` zurück: Der
Start wird mit `CONFIG_021` abgelehnt, der die Stelle nennt, die ihn gewählt hat, die
gespeicherten Server und die Behebung (Server speichern oder den Schlüssel entfernen). Ein
Endpunkt aus der Umgebung oder der Kommandozeile über der Wahl gewinnt weiterhin, und dann wird
der gespeicherte Schlüssel wie bisher zurückgehalten.

**Eine bewusste Erweiterung.** Eine Datei des Projekts kann jetzt unter den gespeicherten
Servern des Nutzers wählen. Ein feindliches Repository kann damit den Modellverkehr seiner
eigenen Session (Prompts, den Code, den der Agent liest) an einen anderen gespeicherten Server
lenken als den aktiven, etwa an einen Firmenserver statt an einen lokalen. Es kann keinen Server
anlegen, keinen Endpunkt ändern, keinen Schlüssel lesen und nie den Schlüssel eines Servers an den
Origin eines anderen schicken. Die Wahl ist auf Server begrenzt, die der Nutzer bewusst
gespeichert hat, jeder mit eigenem Schlüssel, und sie ist vor und bei jedem Start sichtbar. Wählt
das Projekt einen anderen Server als den Standard (`llm.active`) und hat der Mensch diesen Server
für diesen Projektordner nicht bestätigt, startet die Session nicht (`CONFIG_022`, HUM-405); die
App fragt einmal vor dem Start, die Kommandozeile nennt
`humanitl llm server confirm NAME --project DIR`, und die Bestätigung liegt im Datenverzeichnis
des Hintergrunddienstes, nie im Projekt. Der Kopf der Sandbox in der
App zeigt den Server mit seiner Herkunft (das Abzeichen nimmt die Farbe des Haltens an, wenn das
Projekt gewählt hat), der Hinweis nennt die Projektdatei, `humanitl sandbox plan` und
`humanitl run` geben Server und Herkunft aus, und `SandboxEvent.Status.llm_server` trägt beides
zu jedem Client. Wer einen Server hat, den kein Repository erreichen soll, speichert ihn nicht,
oder führt keine fremden Repositories aus, solange er gespeichert ist.

*Wie er in die Sandbox kommt.* Wenn eine Session startet, holt der Hintergrunddienst den Schlüssel und legt
ihn als Datei `/etc/humanitl/opencode/llm-api-key` in die Sandbox, aus einem memfd über
`--ro-bind-data`. `opencode.json` verweist mit `{file:/etc/humanitl/opencode/llm-api-key}` darauf.
Mit `agent.adapter = "pi"` legt derselbe Mechanismus ihn unter `/etc/humanitl/pi/llm-api-key` ab,
und `models.json` von pi verweist mit `"apiKey": "!cat \"$HUMANITL_PI_KEY_FILE\""` darauf, was
pi über `/bin/sh -c` ausführt; der Pfad ist eine Konstante des Adapters, nie ein eingerichteter
Wert, und nur der Pfad steht im `argv` dieses `cat` (HUM-274).
Er ist bewusst keine Umgebungsvariable: bwrap setzt die Umgebung des Agenten mit
`--setenv NAME VALUE` auf seiner eigenen Kommandozeile, die jeder Prozess desselben Nutzers in
`/proc/<pid>/cmdline` lesen kann. Fehlt der Schlüssel im Speicher, startet die Session nicht und
nennt `LLM_009` mit `humanitl llm key set`. Ein Plan (`Sandbox(Plan)`) liest den Schlüssel nie;
die Datei ist dort leer, sodass Plan und Start dieselbe Kommandozeile haben.

*Wo er nicht steht.* Nicht in `argv`, nicht in der Umgebung, nicht im Schnappschuss des Fensters,
nicht im Log: Der Typ `ApiKey` erscheint in jeder `Debug`-Form als `••••` und wird beim
Verwerfen überschrieben. In der Aufzeichnung steht er als `••••`: Bevor der Agent ihn sieht,
fügt der Start ihn den Masken der Aufzeichnung hinzu, und jeder aufgezeichnete Header, die
Spalten `content_type` und `content_encoding`, jeder aufgezeichnete Pfad mit Query, der Host und
der `Host`-Header tragen `••••` statt des Werts, auch URL-kodiert, ganz oder teilweise, in beiden
Schreibweisen der Hex-Ziffern. Bodies werden nicht verdeckt: Ihre Prüfsumme ist die Adresse des
Blobs. Ein Schlüssel kürzer als 16 Zeichen wird gar nicht gespeichert (`CONFIG_020`): Er ließe
sich weder zuverlässig verdecken noch finden.

*Wo er ein Fund ist.* Der Detektor `known-secret` sucht den Schlüssel wörtlich und URL-kodiert in
jedem Header, in der Query (roh und dekodiert) und im dekodierten Body jeder Anfrage, an jeden
Host. Jedes Vorkommen ist ein Fund `api_key:llm` der Stufe `checksum`. An genau einer Stelle ist
er kein Fund: in der Kopfzeile, die sein Adapter nennt, `Authorization` oder `X-Api-Key`, in der
Claude Code seinen Schlüssel an die Anthropic-API schickt (HUM-514), einer Anfrage an Host und
Port des Inferenz-Endpunkts des Agenten, also von `llm.endpoint`, für Claude Code ohne Gateway
`api.anthropic.com:443`, für Codex mit Schlüssel und ohne `llm.endpoint` `api.openai.com:443`
(HUM-515), für die Antigravity CLI mit Schlüssel und ohne `llm.endpoint` `x-goog-api-key`
gegenüber `generativelanguage.googleapis.com:443` (HUM-517; ein Schlüssel in der Query bliebe ein
Fund). Kopfzeile und Ziel reisen mit der Maske des Schlüssels; der Schlüssel
eines anderen Agenten in `X-Api-Key` bleibt ein Fund. Ein
Fund hält eine Anfrage nicht von selbst an; sie wartet ohnehin auf eine Entscheidung, wenn keine Regel ihren
Host erlaubt, und mit eingeschaltetem `hold.hard_block_checksum_secrets` hält der Fund sie wegen
seiner Stufe an. Im Pfad vor `?` und im Host sucht kein Detektor; dort verdeckt nur die
Aufzeichnung.

Der Body wird so weit durchsucht, wie jeder Scan reicht: bis `limits.preview_cap_bytes` (darüber
hinaus meldet der Scan eine Lücke, `FINDINGS_002`), dekodiert nur für ein `Content-Encoding`, das
der Scanner kennt. Ein gzip-Body wird über alle Member hinweg dekodiert (RFC 1952 erlaubt mehrere
hintereinander, und das Ziel liest sie alle), unter einem gemeinsamen Budget aus
`limits.preview_cap_bytes` und `limits.max_decompress_ratio`. Bytes nach dem Ende eines
`deflate`- oder `br`-Stroms oder nach dem letzten vollständigen gzip-Member, die sich nicht als
weiteres Member lesen lassen, lassen den Scan den dekodierten Teil davor durchsuchen und den Rest
als Lücke melden (`FINDINGS_002`), statt den Body vollständig durchsucht zu nennen (HUM-247). Ein
`deflate`-Body wird zuerst mit dem zlib-Rahmen aus RFC 1950 gelesen und nur dann als roher
RFC-1951-Strom, wenn der Rahmen kaputt ist; liest sich der Rahmen vollständig, wird die rohe
Lesart unter denselben Grenzen mit ihm verglichen. Ein Body, dessen rohe Lesart von der
zlib-Lesart abweicht, wird als Lücke gemeldet (`FINDINGS_002`), wobei die zlib-Lesart durchsucht
wird, denn ein Empfänger, der nur den rohen Strom kennt, bekäme Inhalt, den der Scan nie gesehen
hat; das gilt, wenn der rohe Strom sauber endet, Bytes hinter seinem Ende hat oder mittendrin
abbricht, nachdem er schon abgewichen ist, weil ein streamender Empfänger diesen Inhalt bis dahin
ausgeliefert hat. Ein gültiger zlib-Kopf, der ein voreingestelltes Wörterbuch verlangt
(`FDICT`), ist ebenfalls eine Lücke: Der Scan hat kein Wörterbuch, durchsucht die rohe Lesart und
sagt, dass die zlib-Lesart nicht durchsucht wurde (HUM-266). Ein Schlüssel, der anders als
wörtlich oder URL-kodiert geschrieben ist (ein JSON-Escape, `+` als
Leerzeichen in einem Formular), wird nicht gefunden.

*Was offen bleibt.* Der Agent kann den Schlüssel lesen; er braucht ihn. Ein unterwanderter Agent
kann ihn deshalb in eine Anfrage an ein anderes Ziel stecken. Dort ist er ein Fund, außer im Pfad
vor `?` und im Host; auf eine Entscheidung wartet die Anfrage nur bei einem Host ohne erlaubende Regel oder
mit `hold.hard_block_checksum_secrets`. Ein Schlüssel, der umkodiert hinausgeht (Base64,
aufgeteilt, verschlüsselt), wird nicht wörtlich gefunden. Wer denselben Nutzer kontrolliert,
liest den Schlüssel selbst mit `secret-tool lookup`, unter macOS mit
`security find-generic-password`; der Schlüsselbund schützt gegen andere
Nutzer, nicht gegen diesen. *Was zu tun ist:* einen Schlüssel mit so wenigen Rechten wie möglich
anlegen, beim Anbieter widerrufbar, und `libsecret-tools` installieren, damit er nicht in der
Datei landet; unter macOS den Anmelde-Schlüsselbund beim Setzen des Schlüssels entsperrt halten.

### 5.2 Der Projektordner `/work`

*Warum es es gibt.* Ein Agent, der nicht schreiben darf, ist ein Chatfenster.

*Was Humanitl tut.* Gebunden wird nur ein Unterpfad, nie `$HOME`. Der Ordner liegt unter `$HOME`
oder ist der, den ein Mensch in `config.toml` erklärt hat; ein gespeicherter Ordner bekommt diese
Prüfung bei jedem Start gegen den Pfad, auf den er dann aufgelöst wird, und eine Erklärung
außerhalb von `$HOME` gilt nur für den Pfad, den ihr Text wirklich nennt, sodass ein später in
ein Elternverzeichnis gelegter Link das Projekt nicht woandershin verschieben kann (HUM-294). Für
den Hintergrunddienst erklärt nur seine eigene `config.toml`; eine Datei, die ein Client mit `--config`
nennt, erklärt nichts, und ihr Ordner außerhalb von `$HOME` wird mit dem Befehl verweigert, der
ihn in der Datei des Hintergrunddienstes erklärt (HUM-296). `sandbox.work_mode = "ro"` ist
möglich und der Vorschlag für Sessions, die nur analysieren. Pfade, über die geschriebene Dateien
später auf dem Rechner **ausgeführt** würden, werden abgedeckt (vollständige Liste in
`profiles/sandbox/default.toml`):

- als leeres `tmpfs`: `.git/hooks`, `.vscode`, `.idea`, `.fleet`, `.github/workflows`,
  `.gitlab-ci.yml.d`, `.direnv`, `.humanitl`;
- als leere, schreibgeschützte Datei: `.envrc`, `.env`, `.env.local`, `.git/config`, `.npmrc`,
  `.yarnrc`, `.yarnrc.yml`, `.pypirc`, `.gitlab-ci.yml`, `Jenkinsfile`,
  `.pre-commit-config.yaml`.

Eine Maske ist ein `--ro-bind-data` aus einem versiegelten, leeren memfd, nicht `/dev/null`: Das
Binden eines Geräts auf einen `nodev`-Mount ergibt `EACCES`. Der Agent sieht
eine leere Datei, und Schreibzugriffe enden mit `EROFS`. bwrap hängt nur über einen Mountpunkt
ein, der existiert. Fehlt eines dieser Verzeichnisse oder eine dieser Dateien im Projekt, liegt
nichts darüber, und was der Agent dort schreibt, landet im Projekt. Humanitl legt es **nicht**
an: Der Hintergrunddienst schreibt nichts in den Projektordner. Stattdessen wird die Lücke benannt: Die
betroffenen Pfade stehen in der Zusammenfassung der Session, und sobald der Agent unter einen
davon geschrieben hat, listet `SANDBOX_025` (Warning) sie auf. Ein Profil kann eine Maske mit
`mounts.unmask` aufheben, was beim Start als `SANDBOX_020` erscheint; `/work/.envrc` und
`/work/.git/config` sind ausgenommen, ein Profil, das sie freilegen will, wird mit `CONFIG_003`
verweigert.

Ein maskierter Pfad im Projekt kann ein Verweis sein, etwa `.vscode` auf `sub/../real`. bwrap 0.13
hängt nicht auf einen Verweis ein, ältere Fassungen folgten ihm, wohin er zeigte, auch aus dem
Projekt hinaus. Humanitl löst einen solchen Pfad vor dem Start auf, Stück für Stück wie der Kernel,
und folgt dem Ort, den ein Werkzeug auf dem Host dort liest (#346):

- im Projekt liegt die Maske auf diesem Ort unter `/work`, wo der Agent ihn schreiben könnte;
- auf dem Projektordner selbst oder auf einem Ordner, der einen anderen geschützten Pfad enthält,
  etwa `.git`, wird der Start mit `SANDBOX_059` verweigert, denn die Maske verdeckte die Arbeit
  des Agenten;
- in oder über einem anderen Ordner, den die Sandbox beschreiben darf (`mounts.extra_rw`), wird der
  Start mit `SANDBOX_059` verweigert, denn der Agent schriebe an der Maske vorbei;
- sonst außerhalb des Projekts liegt dort nichts vom Projekt, und es wird keine Maske
  eingehängt. Der Plan sagt das mit `SANDBOX_059` als Warnung. Eine Maske verlässt `/work` nie,
  ein Verweis auf `/etc` oder `/usr` legt dort also kein `tmpfs` und keine Maske über das Bündel;
- ein Verweis ins Leere hält den Start nicht auf: Dort gibt es nichts zu maskieren, wie bei einem
  fehlenden Pfad. Ein Verweis im Kreis oder mehr als 40 Verweise hintereinander gelten als Verweis
  ins Leere.

In jedem dieser Fälle ist der Verweis selbst nicht überdeckt, der Agent könnte ihn ersetzen. Sein
Pfad steht deshalb wie ein fehlender in der Liste der ungeschützten Pfade.

Am Ende einer Session in der Sandbox zeigt Humanitl die berührten Dateien, markiert neue Symlinks, deren
Ziel außerhalb von `/work` liegt (`SANDBOX_022`), führt den Secret-Scan über den Diff aus
(`SANDBOX_023`), nennt jede Datei, die dieser Rechner von selbst ausführt, einen Git-Hook, ein
`Makefile`, eine `package.json` mit `postinstall`, eine Workflow-Datei (`SANDBOX_026`), und nennt
jede geänderte Datei, in die es nicht hineinsehen konnte (`SANDBOX_028`). Beide Schnappschüsse
durchlaufen einen Baum, in den der Agent bis eben geschrieben hat; jeder Zugriff geht durch
`openat2` mit `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS`, und ein Symlink-Ziel
wird nur gelesen, nie verfolgt. Jeder Name in der Zusammenfassung kommt vom Agenten und wird vor
der Anzeige bereinigt; jede Zeile trägt einen Hash ihres echten Namens, und ein Kopierbefehl
wird nur aus einem Pfad gebaut, der sich wörtlich quoten lässt und den das Bereinigen nicht
verändert hätte. Die Zusammenfassung wird in der Aufzeichnung aufbewahrt (`session_summaries`);
`humanitl sessions summary <id>` holt sie lange nach der Session. Mit `work_mode = "ro"` gibt es
keine Zusammenfassung: Unter `--ro-bind` kann sich nichts ändern.

*Was der Nutzer tun sollte.* Den Diff vor dem Commit lesen, besonders neue Dateien und alles
unter `.github/`, `Makefile`, `package.json` (`scripts`) und Build-Dateien. Fremde Repositorys
mit `--work-mode ro` starten oder als Sandbox mit Arbeitskopie.

#### Die Sandbox mit Arbeitskopie (HUM-350)

Dieser Abschnitt beschreibt das Overlay unter Linux. Unter macOS läuft derselbe Modus auf einem
APFS-Klon des Projekts (HUM-374); was dort anders ist, steht im englischen Original,
`docs/SECURITY.md` Abschnitt 12.

Mit `sandbox.mode = "disposable"` (`humanitl run --disposable`) schreibt der Agent nichts in den
Projektordner, während er läuft. Der Ordner ist die schreibgeschützte untere Schicht eines
Overlays unter `/work`; jede Änderung geht in eine obere Schicht, die der Hintergrunddienst vor dem Start
unter `$XDG_RUNTIME_DIR/humanitl/disposable/<id>/` anlegt (Modus `0700`, auf tmpfs, also im
Arbeitsspeicher; der Start wird mit `SANDBOX_030` verweigert, wenn dieses Verzeichnis nicht auf
tmpfs liegt, wenn bubblewrap älter als 0.11 ist oder wenn das Projekt schreibgeschützt eingehängt
ist). Der geöffnete Projektordner erreicht bubblewrap als `/proc/self/fd/N`, sodass der geprüfte
Ordner die untere Schicht ist (HUM-263). Der Hintergrunddienst öffnet den Projektordner einmal vor dem Start
und behält diesen Deskriptor: Die Grundlage für die Konfliktprüfung wird daran genommen, bevor die
Sandbox startet, der Starter hängt nur einen Ordner mit demselben Gerät und derselben Inode ein
(ein Umbenennen plus ein neuer Ordner unter demselben Pfad wird mit `SANDBOX_006` verweigert),
und der Diff und jeder Schreibzugriff einer Übernahme gehen durch ihn, nie wieder durch den Pfad.
Einträge von
`mounts.extra_rw` werden in diesem Modus schreibgeschützt eingehängt, sodass nichts vom Rechner
Beschreibbare die Sandbox erreicht; Masken und `tmpfs` unter `/work` liegen wie bisher auf dem
Overlay.

Das ist ein neuer Mount-Modus und ein neuer Schreibweg zurück auf den Rechner, und seine Grenzen
gehören zur Aussage:

- **Wo die obere Schicht liegt.** Die Sandbox sieht den Pfad der oberen Schicht nie: `/run`
  kommt nie vom Rechner, und bubblewrap öffnet die Overlay-Verzeichnisse, bevor es einhängt. Der
  Hintergrunddienst liest die Schicht erst, nachdem die Sandbox geendet hat: bubblewrap ist eingesammelt, und
  der erste Prozess der Sandbox ist aus `/proc` verschwunden (verglichen mit seiner Startzeit,
  sodass eine wiederverwendete Prozessnummer nicht zählt). Endet PID 1 der Sandbox, beendet der
  Kernel jeden Prozess in ihrem PID-Namespace, und das Overlay lebt nur so lange wie ein Prozess
  in seinem Mount-Namespace, also schreibt nichts in die Schicht, während der Hintergrunddienst sie liest.
- **Ihre Größe.** Die harte Grenze ist das tmpfs des Laufzeitverzeichnisses (logind legt es fest,
  standardmäßig 10 % des Arbeitsspeichers). Darunter misst der Hintergrunddienst alle 250 ms mit `statvfs(2)`
  das Wachstum dieses Dateisystems gegen seinen Stand beim Anlegen der Schicht, vor dem Start, und
  hält die Sandbox an, wenn es um mehr als 2 GiB oder 200.000 Einträge wächst oder um die Hälfte
  dessen, was beim Start frei war, falls das weniger ist (`SANDBOX_032`); `humanitl sandbox run --disposable` führt denselben Wächter aus. Weil das Dateisystem
  gezählt wird und nicht der Baum, verbirgt ein Verzeichnis mit `chmod 000` nichts. Zwischen zwei
  Messungen kann ein Agent über die Grenze hinaus schreiben, bis zur harten Grenze; was andere
  Programme in dasselbe tmpfs schreiben, zählt mit und kann die Sandbox nur früher anhalten.
- **Das Lesen.** Der Diff durchläuft die obere Schicht mit demselben `openat2(RESOLVE_BENEATH |
  RESOLVE_NO_SYMLINKS)` wie die Zusammenfassung und folgt nie einem Symlink. Whiteouts
  (Zeichengerät `0:0`) sind Löschungen, `user.overlay.opaque = "y"` verdeckt das untere
  Verzeichnis, und unter einem undurchsichtigen Verzeichnis verdeckt auch jedes Verzeichnis das
  untere, sodass `rm -rf build && mkdir -p build/a` löscht, was in `build/a` lag; eine
  hochkopierte, aber unveränderte Datei ist keine Änderung. Dateien und Verzeichnisse mit
  `user.overlay.redirect` oder `user.overlay.metacopy`, die ein unprivilegiertes Overlay nie
  schreibt, werden aufgeführt und nie übernommen. Pfade und Diffs sind Daten des Agenten: Pfade werden bereinigt und tragen einen Hash ihres echten
  Namens, Steuer- und Bidi-Zeichen in einem Diff werden als Escape-Sequenzen angezeigt.
- **Das Übernehmen.** Geschrieben wird nur, was ein Mensch auswählt (`humanitl sandbox apply`, das
  vorher fragt). Jede ausgewählte Änderung wird vor dem ersten Schreibzugriff geprüft, und schlägt
  eine fehl, wird nichts geschrieben. Das Elternverzeichnis jeder Änderung wird mit
  `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS` geöffnet; fehlende Verzeichnisse werden einzeln mit
  `O_NOFOLLOW` angelegt, sodass ein inzwischen im Projekt aufgetauchter Symlink den
  Schreibzugriff anhält, statt hinauszuführen. Eine Datei wird unter eigenem Namen mit
  `O_CREAT | O_EXCL | O_NOFOLLOW` geschrieben und mit `renameat` an ihren Platz verschoben, das
  einen Symlink am Ziel ersetzt, statt ihm zu folgen; eine reine Änderung des Modus wird genauso
  geschrieben, als neue Inode, sodass ein Hardlink auf die alte Datei anderswo seinen Modus
  behält. Verzeichnisse werden mit `rwx` für den Eigentümer angelegt und bekommen ihren endgültigen
  Modus zuletzt, die tiefsten zuerst. Nie geschrieben werden: ein Symlink, dessen Ziel kein
  schlichter relativer Pfad im Projekt ist (absolut, mehr führende `..` als seine eigene Tiefe
  oder `..` nach einem Namen wie `sub/d/..`, das über einen anderen Symlink aufgelöst werden und
  das Projekt verlassen könnte), ein Gerät, ein FIFO oder ein Socket, setuid-, setgid- und
  Sticky-Bits (verworfen, und das wird gesagt) und ein Hardlink (jeder Name wird eine eigene
  Datei). Eine Datei oder ein Verzeichnis, das der Mensch seit dem Start im Projekt geändert hat
  (Typ, Größe, `mtime` oder Modus weichen vom Schnappschuss vor dem Start ab), ist ein Konflikt
  und wird nur geschrieben, wenn er für genau diese Änderung bestätigt ist: Die App nennt jede
  bestätigte Änderung in `ApplyChanges.overwrite_ids`, und ein Konflikt jeder anderen ausgewählten
  Änderung, auch einer, die erst nach der Auswahl auftrat, stoppt die Übernahme vor dem ersten
  Schreiben; `--overwrite` auf der Kommandozeile bestätigt jede ausgewählte Änderung (HUM-351).
  Direkt vor jedem `renameat`, `unlinkat` oder
  `mkdirat` wird das Ziel erneut mit dem verglichen, was bei der Prüfung da war, beim Löschen
  eines Verzeichnisses wird jeder Eintrag darunter verglichen, bevor er geht (ein geänderter oder
  neu angelegter Eintrag hält das Entfernen an, und ein Verzeichnis, dessen Baum sich nicht
  vollständig lesen lässt, wird verweigert, bevor irgendetwas geschrieben wird), und ein
  zurückgestellter Verzeichnismodus wird nur auf derselben Inode mit demselben Modus gesetzt wie
  beim Vormerken; eine Änderung dazwischen hält die Übernahme mit `partial` an. Ein Fenster von
  wenigen Systemaufrufen bleibt
  zwischen diesem Vergleich und dem Schreibzugriff: Humanitl sperrt den Ordner des Menschen nicht.
  Ein Entfernen, das mittendrin anhält, kann Verzeichnisse mit Modus `0700` und Verzeichnisse
  namens `.humanitl-flat-*` im Projekt hinterlassen, und der Befund sagt das.
- **Das Verwerfen.** `humanitl sandbox discard`, der Rest nach einer Übernahme und das Ende des
  Hintergrunddienstes entfernen die Schicht: ohne einem Symlink zu folgen, wobei Verzeichnisse ohne Rechte
  ihren Modus zurückbekommen und Bäume tiefer als 64 Ebenen abgeflacht werden, statt rekursiv
  hinabzusteigen. Eine Schicht, die ein abgestürzter Hintergrunddienst hinterlassen hat, wird beim nächsten
  Start entfernt. Die Aufzeichnung bewahrt die Entscheidung (übernommen oder verworfen, und welche
  Dateien) in der Zusammenfassung der Session auf.

Was er nicht ändert: Anfragen, die der Agent durch den Proxy geschickt hat, sind draußen, was
auch immer mit der Schicht geschieht. Eine Session mit Arbeitskopie sagt nichts über den Netzwerkverkehr des
Agenten, und sie ist keine zweite Verteidigungslinie für die Masken oben; sie nimmt für die Dauer
der Session den Schreibweg ins Projekt weg, mehr nicht.

#### Die Projekteinstellungen (HUM-532)

Was ein Mensch auf dem Erststart-Bildschirm für ein Projekt gewählt hat (Agent und seine Quelle,
Ordnermodus, Backend, Untergrenze der Isolation, Frage-Modus, Modellserver, Sandbox-Profil), sind die
**Projekteinstellungen**. Sie sind eine Ebene der Konfiguration auf dem Host: Der Hintergrunddienst hält sie in seinem
Projektregister (`projects` in seiner SQLite-Datenbank unter `$XDG_DATA_HOME/humanitl`, `0600`) und
schreibt sie nur über die RPC `Projects.save_choice` an seinem Socket. Sie werden nie aus dem
Projektordner gelesen; weder ein geklontes Repository noch der Agent in einer Session mit
schreibbarem `/work` kann sie schreiben, denn der Agent hat keinen Weg zum Datenverzeichnis des
Hintergrunddienstes oder zu seinem Socket. Sie liegen über dem Profil im Repository und unter Umgebung und
Kommandozeile (Herkunft `project-choice`). Sie tragen nur die Schlüssel einer festen
Erlaubnisliste, nie `sandbox.work_dir`, `agent.command`, Einhängungen oder Regeln; sie heben
`sandbox.min_isolation`, senken `sandbox.min_isolation` nie und lassen kein Backend darunter; und einen Wert, den deine Firma sperrt, können sie
nicht wählen, auch nicht die Quelle eines Agenten, den die Firma auf `depot` sperrt (#15). Die
Quelle wählt nur, woher das Programm kommt, vom Host oder isoliert installiert; beide laufen in derselben Sandbox, und
ein Start fällt nie auf die andere Quelle zurück. Jeder dieser Fälle ist `CONFIG_024`, beim Speichern und wenn ein Start die Wahl lädt,
nie still verworfen. Ein Ordner, der am selben Pfad ersetzt wurde (anderes Gerät und anderer
Inode), ist ein neues Projekt und startet ohne die alte Wahl. Ein Start ohne Projektordner wird mit
`SANDBOX_053` abgelehnt; der Hintergrunddienst nimmt nicht mehr sein eigenes aktuelles Verzeichnis.

#### Aufräumen und Vergessen (HUM-533)

Der Hintergrunddienst löscht Daten eines Projekts nur über einen Plan, den er vorher Eintrag für Eintrag
auflistet (`Projects.cleanup_plan`): die aufgezeichneten Flüsse und Bodies des Projekts, die
wartenden Änderungen einer Session mit Arbeitskopie (nur mit ausdrücklicher Wahl, und jeder Client zeigt die
Warnung, dass nicht übernommene Änderungen endgültig verloren sind) und die gespeicherten
Projekteinstellungen mit ihrem Registereintrag. Ein Projekt vergessen ist ein solcher Plan, beschränkt auf
Wahl und Eintrag; einen anderen Weg, es zu löschen, gibt es nicht. Jeder Plan trägt einen Digest
über Identität und Fassung jedes Eintrags (Kennungen der Sessions und Flüsse samt den Zeilen
jedes Flusses, Hashes der Blobs, Kennung und Liste der wartenden Schicht, Projekt-`id` mit `version`, den Hash der Wahl).
`Projects.cleanup` nimmt diesen Digest, berechnet den Plan in der löschenden Transaktion neu und
löscht nur bei Gleichheit; eine neue Session, eine geänderte Wahl (auch gleich lang), eine Session,
die inzwischen läuft, oder Änderungen, die inzwischen warten, ergeben `SANDBOX_054`, und nichts ist
gelöscht. Die laufende Session steht in keinem Plan, und wartende Änderungen, deren Liste unvollständig ist,
verwirft kein Aufräumen. **Der Projektordner und das manipulationserkennbare Protokoll werden
nie gelöscht**, ebenso wenig Regeln, die Konfiguration für alle Projekte oder isoliert installierte Agenten; jeder Plan sagt
das in einer festen Zeile, die jeder Client zeigt. Eine Body-Datei fällt nur, wenn keine
verbleibende Zeile sie nennt. Jede Ausführung hinterlässt einen Record `projects.cleaned` im
manipulationserkennbaren Protokoll, mit Arten und Mengen und ohne Inhalte.

### 5.3 Die Terminal-Ausgabe des Agenten

*Warum es sie gibt.* Der Mensch muss sehen, was der Agent tut. Diese Ausgabe kommt vom Agenten und
damit möglicherweise vom Angreifer.

*Was Humanitl tut.* Die Ausgabe läuft im Hintergrunddienst durch `humanitl_core::TerminalFilter`, bevor sie
irgendeinen Client erreicht: auf dem Weg zum Terminal-Widget und auf dem Weg zu `humanitl run`, das
sie in das Terminal des Nutzers schreibt. Der Filter ist eine Erlaubnisliste mit zwei Richtlinien.

- **`ColourOnly`, der Strom ohne Pseudo-Terminal** (`humanitl run`, `SandboxEvent.output`): Von
  allen Steuersequenzen geht genau eine durch, `ESC [ … m` für Farbe und Attribute. Verworfen
  werden OSC 52 (Zwischenablage), OSC 8 (Hyperlinks, die ein fremdes Ziel hinter harmlosem Text
  verstecken), Fenstertitel, jede Cursorbewegung, jedes Löschen und Scrollen, das Zurücksetzen des
  Terminals und die String-Sequenzen DCS, SOS, PM und APC (`ESC P tmux; …` würde sonst eine
  verbotene Sequenz durch tmux schmuggeln).
- **`FullScreen`, das Terminal der Session** (`Terminal`-RPC, HUM-042): Ein Vollbild-Agent zeichnet
  mit absoluter Adressierung, deshalb lässt diese Richtlinie jede CSI-Sequenz und jede
  Escape-Sequenz außer `ESC c` durch. Sie verwirft jede String-Sequenz außer einer kurzen Liste
  von OSC-Nummern, Farbe (4, 10, 11) mit ihren Rücksetzungen (104, 110, 111) und
  Prompt-Markierungen (133), deren Nutzlast druckbares ASCII sein muss; `CSI … t` (XTWINOPS, das
  den Fenstertitel an OSC 0 vorbei setzt und zurückliest und die Fenstergröße ändert); und
  `ESC c`.

Beide Richtlinien erkennen jede Sequenz in drei Schreibweisen: eingeleitet mit `ESC`, als
einzelnes C1-Byte (`0x9b` ist CSI, `0x9d` ist OSC) und in ihrer wohlgeformten UTF-8-Kodierung
(`C2 9B`, `C2 9D`), weil VTE-basierte Terminals UTF-8 vor dem Parsen dekodieren und `U+009B` als
CSI ausführen. Eine Sequenz, die mit einem C1-Einleiter beginnt, geht nie durch. Nur wohlgeformtes
UTF-8 in kürzester Form verlässt den Hintergrunddienst: Eine überlange Form wie `E0 82 9B` ist `U+009B`, und
Surrogate und Codepunkte über `U+10FFFF` werden ebenfalls verworfen. Der Ringpuffer, der einen
spät kommenden Client bedient, enthält gefilterte Bytes. Über dem Terminal-Widget sagt ein
dauerhaftes Banner, dass die Ausgabe des Agenten nicht vertrauenswürdig ist, und das Widget
registriert keinen Handler für die Zwischenablage: Es verweigert die Anfragen an die
Zwischenablage von OSC 52 (und von der iTerm2-Sequenz `CopyToClipboard`) ausdrücklich, schreibt
nichts und antwortet nichts, weil der Emulator sonst eigene Handler installieren würde, die die
Zwischenablage schreiben und lesen, während das Terminal den Fokus hat (HUM-313). Was der
Emulator beantwortet, sind Farbabfragen: OSC 4, 10 und 11 und die Abfrage des Farbschemas
`CSI ? 996 n` bekommen die Farben des Themes über den Tastaturstrom zurück, und nur diejenigen
davon, die den Filter des Hintergrunddienstes passiert haben, erreichen ihn. Text erreicht die Zwischenablage nur durch eine Handlung des Nutzers: `Ctrl+Shift+C`
oder das Kontextmenü; Einfügen geht mit `Ctrl+Shift+V`, über das Menü oder die mittlere
Maustaste, als Bracketed Paste eingerahmt, solange das Programm diesen Modus verlangt hat, wobei jede Escape-Sequenz
des eingefügten Texts entfernt wird.

**Das steuernde Terminal (HUM-280).** bubblewrap läuft in jeder Kommandozeile mit
`--new-session`, und das bleibt so: `setsid` vor dem Shim löst die ganze Sandbox von dem
Terminal, das bwrap gestartet hat, sodass `TIOCSTI` (das in die Eingabewarteschlange eines
Terminals schreibt und nur auf dem eigenen steuernden Terminal des Aufrufers erlaubt ist)
das Terminal des Nutzers nie erreichen kann. Eine vom Hintergrunddienst gestartete Session sitzt auf einem
Pseudo-Terminal, das der Hintergrunddienst für sie geöffnet hat; das Terminal des Nutzers wird nie an die
Sandbox übergeben, und der Hintergrunddienst öffnet die Follower-Seite mit `O_NOCTTY`, sodass sie auch nie
das steuernde Terminal des Hintergrunddienstes wird. Für einen solchen Start, und nur für ihn, gibt der
Starter `--controlling-terminal` an den Shim. Der Kindprozess des Shims, der erste Prozess der
Session, ruft dann `setsid` und `TIOCSCTTY` mit Argument 0 auf Deskriptor 0 auf, vor dem
seccomp-Filter und dem `exec`. Argument 0 stiehlt nie ein Terminal, das schon steuerndes
Terminal irgendeiner Session ist, und Stehlen bräuchte `CAP_SYS_ADMIN` im ursprünglichen
User-Namespace, das die Sandbox nie hat. Das Terminal eines interaktiven Nutzers ist das
steuernde Terminal der Session der Shell, die darin läuft; ein Fehler im Starter, der den
Schalter mit geerbten Deskriptoren weitergäbe, endete in diesem üblichen Fall also mit `EPERM`,
das der Shim meldet und übersteht; die Garantie selbst ist, dass der Schalter dann nie
weitergegeben wird. Mit seinem eigenen Pseudo-Terminal als steuerndem Terminal unterbricht `Ctrl+C` in einer
interaktiven Shell das Vordergrundprogramm, und die Jobsteuerung funktioniert. `TIOCSTI` in der
Sandbox erreicht jetzt nur die eigene Eingabe dieses Pseudo-Terminals, die die Sandbox ohnehin
schreibt; die Master-Seite bleibt im Hintergrunddienst (`CLOEXEC`, nie vererbt), und was wieder herauskommt,
läuft wie jedes andere Byte durch den Filter oben. Eine mit geerbten Deskriptoren gestartete
Sandbox (`humanitl sandbox run`, die Escape-Suiten) bekommt den Schalter nie.
`SandboxHandle::interrupt` signalisiert die Vordergrundgruppe des Terminals (`tcgetpgrp` auf dem
Master) zusätzlich zur Gruppe des Inits der Sandbox, die beide in der Sandbox liegen.

*Was der Filter nicht abdeckt.* Ein C1-Byte **innerhalb** eines längeren druckbaren
UTF-8-Zeichens bleibt Text; ein Terminal, das nicht in UTF-8 arbeitet, liest es trotzdem als
Steuerzeichen. Jedes solche Byte zu verwerfen hieße, keinen Text außerhalb von ASCII anzuzeigen;
das ist eine Entscheidung, keine zu schließende Lücke. Der Filter deckt auch nicht ab, was
**Text** ist: Der Agent kann `[humanitl] request allowed: …` selbst ausgeben. Deshalb steht die
Aussage, auf die es ankommt, nämlich dass eine Anfrage auf eine Entscheidung wartet, im Streifen
**über** dem Terminal, den das Fenster aus dem Ereignisstrom zeichnet, und in einem eigenen Frame
(`TerminalOutput.notice`), nie in den Bytes des Agenten. *Was der Nutzer tun sollte:* angezeigte
Befehle nie ungelesen in eine Shell des Rechners einfügen.

### 5.4 Host-Namen in der Aufzeichnung

*Warum es sie gibt.* Auch eine blockierte Anfrage wird aufgezeichnet, sonst wüsste niemand, was
der Agent versucht hat.

*Was Humanitl tut.* Die Aufzeichnung liegt lokal unter `$XDG_DATA_HOME/humanitl`; nichts wird
hochgeladen. Der Export schreibt alles, was aufgezeichnet wurde: Host, vollständigen Pfad mit
Query, alle Header und beide Bodies im Klartext, ohne die Werte von
[Headern mit Zugangsdaten](#zugangsdaten-in-headern-312), und der Export-Dialog sagt das, bevor die
Datei geschrieben wird. Optionales Pseudonymisieren der Hosts ist nach dem MVP geplant.
*Was der Nutzer tun sollte:* einen Export behandeln wie die Anfragen selbst; er enthält
Secrets in Bodies und in URLs. Schon Host-Namen allein können Kundenprojekte verraten.

### 5.5 Paket-Caches

Ohne Cache kostet jede Installation Netzwerkverkehr und damit eine Freigabe. Caches werden pro
Projekt gehalten, nie über Vertrauensstufen hinweg geteilt; wer keine einrichtet, bekommt keine.
Teile keinen Cache zwischen einem Kundenprojekt und einem Experiment. Schreibgeschützte
Start-Caches sind nach dem MVP geplant.

### 5.6 Weitere bekannte Grenzen

Eine ehrliche Liste dessen, was in 0.1 fehlt oder schwächer ist, als man annehmen könnte:

1. **Keine externe Verankerung des Audit-Logs.** Die Anker liegen in der Datei und in SQLite auf
   demselben Rechner ([Abschnitt 8](#8-the-audit-log)).
2. **Kein HTTP/2 zum Upstream.** Der Proxy spricht auf beiden Seiten HTTP/1.1; ALPN bietet nur
   `http/1.1` an. gRPC über TLS scheitert sichtbar mit `PROXY_007`, nicht mit einem stillen
   Rückfall.
3. **WebSocket-Frames warten nicht auf eine Entscheidung.** Nach einem freigegebenen Upgrade fließen Frames
   und werden aufgezeichnet, aber nicht einzeln bestätigt. Wer das nicht will, blockiert das
   Upgrade.
4. **Antworten warten nicht auf eine Entscheidung.** Das MVP moderiert Anfragen. Antworten werden gestreamt
   und aufgezeichnet; ein bösartiger Server kann Inhalt liefern, der als Prompt-Injection wirkt.
   Deshalb ist die ausgehende Richtung streng.
5. **Keine wiederholte Isolationsprüfung.** Die drei Prüfungen laufen beim Start; eine
   regelmäßige Wiederholung kommt nach dem MVP.
6. **Das Fenster zwischen `exec` und `SIGKILL`** ([Abschnitt 4](#the-window-between-exec-and-sigkill)).
7. **Pseudonyme in Antworten.** Die Zuordnung der Pseudonyme lebt pro Session im Speicher; das
   Zurücktauschen der Pseudonyme in Antworten kommt nach dem MVP.
8. **Eine Sandbox-Technik.** bubblewrap ist in 0.1 das einzige Backend. Weitere Backends sind
   hinter `SandboxBackend` geplant und nur zulässig, wenn `tests/escape/` gegen sie besteht.
9. **Kein `ProtectHome` in der systemd-Unit** ([Abschnitt 6](#service-hardening)).
10. **Verweigerte Versuche stehen nicht im Verlauf** (HUM-138). Der Isolations-Reiter und
    `humanitl sandbox run` zeigen sie, solange die Session läuft; aufgezeichnet werden sie noch
    nicht.
11. **Der `/tmp`-Ausweichweg des Laufzeitverzeichnisses** (HUM-212). Ohne `XDG_RUNTIME_DIR` und
    ohne `/run/user/<uid>` legen Hintergrunddienst und Clients Socket und Token unter
    `$TMPDIR/humanitl-<uid>` ab. Ein anderes Konto kann dieses Verzeichnis zuerst anlegen oder
    dort einen Symlink ablegen. Beides wird verweigert: Der Hintergrunddienst übernimmt ein bestehendes
    Verzeichnis nur, wenn es kein Symlink ist und ihm gehört (`DAEMON_004`), und Clients lesen das
    Token nur, wenn Verzeichnis und Token-Datei dem eigenen Konto gehören und für Gruppe und
    andere geschlossen sind (`DAEMON_001`). Ein Fremder kann den Start trotzdem verhindern,
    solange sein Verzeichnis da ist. Abhilfe ist ein eigenes `XDG_RUNTIME_DIR` unter dem
    Home-Verzeichnis für die ganze Session ([`INSTALL.md`](INSTALL.md)). Es ist eine Schwäche
    der Verfügbarkeit, keine der Vertraulichkeit.
12. **Ein Ausfall der Aufzeichnung hält die Aufzeichnung an, nicht den Verkehr** (HUM-250). Ist
    die Platte voll oder die Datenbank gesperrt, gehen freigegebene Anfragen weiter hinaus, werden
    aber nicht aufgezeichnet. Der Hintergrunddienst schickt `RECORDER_001` oder `RECORDER_003` an jeden
    Client, einmal pro Ursache und erneut an einen Client, der sich während des Ausfalls
    verbindet; die Statusleiste wird rot, jede neue Karte sagt, dass sie nicht aufgezeichnet
    wird, und die erste Freigabe der Session wartet auf eine Bestätigung. `RECORDER_005` sagt,
    wann die Aufzeichnung wieder funktioniert. Verlorene Flows werden nicht nachträglich
    geschrieben.

### 5.7 Die Zugangsdatei eines isoliert installierten Agenten

**Warum es ihn gibt.* Mit isoliert installierten Agenten (HUM-518) geschieht eine Anmeldung einmal und gilt für
jede Session. Tokens laufen ab, und manche Anbieter tauschen den Refresh-Token bei jeder Nutzung;
eine Erneuerung in einer Session muss deshalb in die isolierte Installation, sonst startet die nächste Session
abgemeldet oder mit einem Token, das nicht mehr gilt. Das ist ein Kanal aus einer Session in jede
spätere: Was eine kompromittierte Session in die isolierte Installation schreiben kann, wirkt in jeder Session danach
wieder.

*Was Humanitl tut* (HUM-520, ADR-0023 Punkt 4). Genau eine Datei geht zurück, die Zugangsdatei,
die der Adapter nennt, und nur über den Wächter:

1. Sie wird relativ zur Kopie der Konfiguration der Session mit `openat` und `O_NOFOLLOW` geöffnet
   (und `O_NONBLOCK`, damit ein FIFO den Hintergrunddienst nicht aufhält); sie muss eine reguläre Datei von
   höchstens 64 KiB sein. Nichts anderes der Kopie wird gelesen: eine geänderte `settings.json`,
   eine zweite Datei neben der Zugangsdatei oder etwas an der Stelle des Programms erreicht die
   isolierte Installation nie.
2. Sie muss ein JSON-Objekt im Format des Adapters sein: nur bekannte Schlüssel, jeder Wert vom
   erwarteten Typ und in erwarteter Form (ein Token aus sichtbarem ASCII, ein kurzer Text, eine
   ganze Zahl, ein Schalter, eine Liste von Texten), jeder Pflichtschlüssel vorhanden, ein Ablauf
   höchstens 400 Tage voraus. Bei der ersten Anmeldung ist das die ganze Prüfung; die erste Datei
   speichert nur ein Anmeldelauf, den der Mensch startet, nie eine Session, so dass keine Session
   das Konto wählt. Jede spätere Rückschrift muss zudem genau die Schlüssel der gespeicherten Datei
   haben, keinen mehr und keinen weniger, jeden in derselben Form.
3. Wo das Format einen Ablauf trägt, darf die neue Datei nicht früher ablaufen als die
   gespeicherte, und bei gleichem Ablauf muss sie aus einer Session kommen, die auf der
   gespeicherten Datei begann; wo es keinen trägt, schreibt nur eine solche Session zurück. Wo das Format ein Konto nennt, muss die neue Datei dasselbe nennen; nur ein
   Anmeldelauf wechselt das Konto. Sonst `AGENT_016`, und die gespeicherte Datei bleibt: Von zwei
   Sessions, die dieselbe Anmeldung erneuern, gewinnt das neuere Token, und ein älteres
   überschreibt es nie.
4. Geschrieben wird die eigene Serialisierung des geprüften Werts durch den Hintergrunddienst, nicht die Bytes
   der Session; Leerraum, Reihenfolge der Schlüssel oder doppelte Schlüssel tragen nichts in die isolierte
   Installation. Sie geht in eine temporäre Datei `0600` neben den Ordnern der isolierten Installation, wird synchronisiert und
   unter einer Sperre je Agent mit `rename` eingesetzt; ein Absturz hinterlässt die alte oder die
   neue Datei.
5. Jedes Ergebnis steht im Audit-Log als `agent.credential_writeback` mit Agent, Session, Ergebnis
   und den SHA-256 der gespeicherten und der angebotenen Datei, nie mit ihrem Inhalt. Eine
   Ablehnung (`AGENT_012` oder `AGENT_016`) lässt die gespeicherte Datei unverändert und steht in
   `humanitl agents status`, bis die nächste Rückschrift übernommen ist; der Status nennt auch die
   Session, die zuletzt schrieb.

Der Hintergrunddienst sieht sich die Datei alle 10 Sekunden an, solange die Session läuft, und noch einmal an
ihrem Ende, bevor die Kopie gelöscht wird. Mit `agents.<id>.credential_writeback = false` geht
nichts zurück. Ein Adapter, der kein Format seiner Zugangsdatei erklärt, bekommt gar nichts
zurück; der Wächter rät nie ein Format. Bei OpenCode, dessen Datei je Provider eine Anmeldung hält, gehen
die Namen der gespeicherten Anmeldungen, nie ihre Werte, auch in eine verwaltete Datei, die der Agent nur
lesen kann; gelesen werden sie einmal, bevor die Sandbox startet (GitHub #304).

*Was bleibt.* Innerhalb des Formats gehören die Werte der Session: Eine kompromittierte Session
kann ein gültig aussehendes Token desselben Kontos schreiben, das nicht funktioniert, oder eines,
das in seinen Zeichen ein paar Bytes trägt, und die nächste Session liest es. Das ist ein
verdeckter Kanal zwischen Sessions desselben Agenten, begrenzt durch das Format und 64 KiB,
sichtbar als Rückschrift im Audit-Log, und geschlossen durch `credential_writeback = false` um den
Preis einer neuen Anmeldung, wann immer das Token abläuft. Zwei Sessions bei einem Anbieter, der
seinen Refresh-Token rotiert, können einander das Token ungültig machen; dann ist eine neue
Anmeldung nötig (`humanitl agents login <id>`). Andere Prozesse desselben Nutzers können die isolierte
Installation ändern wie jede Datei unter dem Datenordner ([Abschnitt 5.6](#56-weitere-bekannte-grenzen),
[außerhalb des Umfangs](#außerhalb-des-umfangs)).

*Verschlüsselt auf der Platte* (HUM-523, ADR-0023 Punkt 6). Ohne weiteres liegt die Zugangsdatei im
Klartext in der isolierten Installation, `0600` in einem Ordner `0700`, wie die eigene Datei des Anbieters auf dem Host.
Mit `agents.encrypt_credentials = true` (Vorgabe aus, im Profil im Repository gesperrt) wird jede
Zugangsdatei unter `credentials/` mit ChaCha20-Poly1305 aus `ring` versiegelt, einer etablierten
Crate, die über rustls schon im Baum steht: ein Kopf aus Magic-Bytes, Formatversion und einer
frischen zufälligen 96-Bit-Nonce je Schreiben, dann Chiffrat und Tag; Kopf, Agent und Dateiname sind
die zugehörigen Daten, eine zu einem anderen Agenten oder Namen verschobene Datei öffnet sich nicht.
Der Schlüssel sind 32 zufällige Bytes im Schlüsselbund des Systems (Secret Service unter Linux, der
Anmelde-Schlüsselbund unter macOS) unter `humanitl/agents-depot`, erreicht wie `llm.api_key_ref`,
aber nur dort: Es gibt keine Rückfalldatei und nie eine Schlüsseldatei neben den Daten. Ohne
Schlüsselbund, der antwortet, wird die Einstellung abgelehnt (`AGENT_020`), und ein Schlüsselbund,
der nicht antwortet, gilt nie als leer, sodass kein neuer Schlüssel den ersetzt, mit dem die Dateien
versiegelt sind; das Einschalten fragt den Schlüsselbund jedes Mal und lehnt einen Eintrag ab, der
fehlt oder einen anderen Schlüssel hält als den zuvor gelesenen. Der Hintergrunddienst schaltet mit
`Agents.set_encryption` (`humanitl config set agents.encrypt_credentials`, der Schalter in der App)
als eine Transaktion unter einer Sperre, die auch das Schreiben von `config.toml` umfasst: Er hält
die Sperre der Zugangsdateien jeder isolierten Installation, prüft, dass jede versiegelte Datei sich öffnen lässt,
schreibt ein Journal (Ziel und die umzuwandelnden Dateien), setzt beim Einschalten den Stand,
ersetzt jede Datei atomar (beim Einschalten liegen nur versiegelte Bytes zwischen), nimmt beim
Ausschalten den Stand weg und entfernt das Journal zuletzt; `config.toml` sagt beim Einschalten
zuletzt `true` und beim Ausschalten zuerst `false`, synchronisiert, sodass es nie `true` sagt,
während eine Klartextdatei in einer isolierten Installation liegt. Ein Absturz an
jeder Stelle hinterlässt das Journal; bis das Umschalten fertig ist, liest sich eine gelistete Datei
in beiden Formen, und nichts wird geschrieben, und der Hintergrunddienst führt es vor einer Statusantwort,
einem Session-Start oder einem Anmeldelauf vorwärts zu Ende. Ein Schritt, der ohne Absturz
scheitert, dreht das Umschalten unter einem neuen Journal zurück. Eine Änderung von Hand in
`config.toml` wirkt beim nächsten Start einer Session eines isoliert installierten Agenten, gelesen unter derselben
Sperre, und solange `agents.encrypt_credentials` `true` sagt und die isolierte Installation noch nicht
versiegelt ist, wird keine Zugangsdatei im Klartext geschrieben, und ein Anmelde- oder Konfigurationslauf
startet nicht. In einer versiegelten isolierten Installation ist eine Datei ohne Kopf ein Befund, nie Klartext zum
Annehmen oder Versiegeln. Vor dem Einschalten sind die Dateien per Definition Klartext, und
`config.toml` sagt `true` erst, wenn jede Datei versiegelt ist. Das lokale `humanitl sandbox run`
folgt der Einstellung wie ein Start im Hintergrunddienst.
Eine temporäre Datei der Rückschrift, die ein Absturz im Wurzelordner einer isolierten Installation ließ, geht vor
einem Umschalten und seiner Wiederaufnahme; einem Journal wird nur gefolgt, wenn es die
Formatversion dieses Hintergrunddienstes, registrierte Agenten und deren Zugangsdateien unter `agents/` nennt;
der Stand vermerkt eine Kennung (ein SHA-256) des Schlüssels, sodass ein anderer Schlüssel im
Schlüsselbund abgelehnt wird, und ein Schlüssel, den der Hintergrunddienst einmal gelesen hat, wird nie still
ersetzt. Das lokale `humanitl sandbox run` führt ein unterbrochenes Umschalten vor dem Start zu Ende,
und die Kopie einer Session wird unter der Sperre der Zugangsdateien des Agenten gelesen. Jeder
Schreiber, der
Wächter der Rückschrift wie ein Anmeldelauf, liest unter seiner Sperre, ob die isolierte Installation
versiegelt ist; eine Session, die vor einem Umschalten begann, schreibt so im Stand danach. Geöffnet wird eine
versiegelte Datei nur in die Arbeitskopie der Session und im Wächter; eine Datei, die sich mit dem
Schlüssel nicht öffnen lässt (ein anderer Schlüssel, eine beschädigte Datei), ist ein Befund
(`AGENT_020`), und die gespeicherte Datei bleibt, wie sie ist. Status, App und CLI zeigen je Agent
„verschlüsselt". *Die Grenze:* Der Hintergrunddienst hält den Schlüssel und entschlüsselt für jede Session;
ein Prozess desselben Nutzers, der den Schlüsselbund fragen oder den Speicher des Hintergrunddienstes lesen
kann, liest die Anmeldung wie zuvor, und jede Session bekommt die Klartextdatei in ihre Kopie. Die
Verschlüsselung schützt die Dateien auf der Platte: eine Kopie des Datenordners, ein Backup, ein
Abbild der Platte ohne den Schlüsselbund. Die benannten Felder einer Anmeldung (`NamedFields`, etwa
die Kontofelder in Claude Codes `.claude.json`) liegen unter `config/` und sind nicht
verschlüsselt; sie tragen kein Token. Der Schlüssel wird nicht rotiert.

*Eine Anmeldung, die ein Token ist, keine Datei* (GitHub #191, Ergänzung von ADR-0023 vom
2026-12-13). Die Anmeldung von Claude Code mit Abo ist das Token von `claude setup-token`, das der
Hersteller als ein Jahr gültig beschreibt und das der Agent nirgends speichert. Humanitl hält es
wie einen Zugangsschlüssel, und aus keiner Session von Claude Code geht eine Zugangsdatei zurück:
Sein Adapter erklärt keine Rückschrift.

1. Die Anmeldung ist ein Anmeldelauf des isoliert installierten Programms ohne Projekt; nur die
   Anmeldehosts des Herstellers gehen ohne Halt hinaus, als Regeln dieses Anmeldelaufs, und eine Sperre
   der Firma für Cloud-Inferenz (`llm.cloud = "block"`, `LLM_014`) oder für die Quelle des Agenten
   lehnt ihn ab wie eine Session. Die Ausgabe des Anmeldelaufs geht vor jedem anderen Leser am
   Hintergrunddienst vorbei: Er nimmt genau ein Token der erklärten Form und gibt die Ausgabe mit dem
   Token ab dem ersten Zeichen nach seinem Präfix maskiert weiter, sodass Terminal, sein Ring, die
   gesammelten Anmelde-URLs und jeder spätere Leser es maskiert sehen. Ein Anmeldelauf, der kein Token,
   zwei verschiedene oder eines außerhalb seiner Form ausgibt, speichert nichts (`AGENT_014`, mit
   der Ursache und nie dem Text). Das Terminal des Anmeldelaufs ist breit genug für jedes Token und
   behält seine Breite; ein Token, das trotzdem durch einen Zeilenumbruch oder eine Steuerfolge
   außer einer Farbe geteilt kommt, bleibt bis zu seinem Ende maskiert und wird als möglicherweise
   abgeschnitten abgelehnt.
2. Das Token liegt im Schlüsselbund des Systems unter einem eigenen Eintrag
   (`humanitl/agent-<id>-signin`), oder in einer Datei `0600`, wo es keinen gibt, über denselben
   Speicher wie `llm.api_key_ref`. Neben den isolierten Installationen liegt nur ein Vermerk `0600`
   mit dem Verweis und der Zeit der Speicherung. Keine Konfigurationsdatei, keine Log-Zeile, kein
   Befund und kein Eintrag des Audit-Logs trägt das Token.
3. Eine Session bekommt es als Sandbox-Datei aus einem memfd; der Starter des Adapters legt es in
   `CLAUDE_CODE_OAUTH_TOKEN` und startet den Agenten mit `exec`, sodass es in keinem `argv`, nicht
   in der Umgebung des Plans und nicht im Konfigurationsordner der Session steht. Die Aufzeichnung
   maskiert es in `Authorization` an der Anthropic-API. Welchen Zugang eine Session bekommt, ist
   eine Regel des Adapters: Ein Gateway (`llm.endpoint`) oder ein gespeicherter Schlüssel der
   Session geht vor; nur ohne beide das Token, und nie an ein Gateway.
4. `humanitl agents logout <id>` entfernt das Token und seinen Vermerk sowie die Zugangsdatei der
   isolierten Installation; die nächste Session startet ohne sie.

*Was bleibt.* Das Token gilt ein Jahr, und es ist in jeder Session in der Hand des Agenten: Eine
kompromittierte Session kann es kopieren und das Abo bis zu seinem Ablauf außerhalb von Humanitl
benutzen, an jedem Host, den die Session erreicht. `logout` entfernt es aus Humanitl, nicht beim
Hersteller; es zu widerrufen ist Sache des Herstellers. Der Status zählt das Jahr ab dem Tag der
Speicherung und nennt das Ende 30 Tage vorher; das Token selbst trägt kein Datum, das Humanitl
liest. Alles über das echte `claude setup-token` ist aus der Doku des Herstellers übernommen, bis
der gemeinsame Probedurchgang es gemessen hat.

### Außerhalb des Umfangs

Humanitl behauptet nicht, zu schützen gegen: einen Angreifer mit root auf dem Rechner oder einen
Kernel-Exploit; physischen Zugriff; manipulierte Humanitl-Pakete; den Menschen, der freigibt; den
LLM-Host; was der Agent nach `/work` schreibt und ein Mensch später weitergibt;
mikroarchitektonische Seitenkanäle und Timing-Seitenkanäle; Verfügbarkeit (ein blockierter Agent
ist das beabsichtigte Ergebnis); andere Prozesse desselben Kontos; Netzwerkangriffe auf den Rechner
selbst. Einzelheiten in
[`THREAT-MODEL.md`](THREAT-MODEL.md#out-of-scope).

## 6. Der Proxy

**Eigene CA pro Installation.** Um den Inhalt von HTTPS-Anfragen zu zeigen, muss Humanitl TLS
terminieren („MITM"). Der Hintergrunddienst legt beim ersten Start seine eigene Zertifizierungsstelle an.
Der private Schlüssel liegt unter `$XDG_DATA_HOME/humanitl/ca/ca.key` mit Modus `0600`, neben
`ca.crt`. Nur das öffentliche Zertifikat kommt in die Sandbox, als `/etc/humanitl/ca.crt`, und
das Umgebungs-Kit lässt `SSL_CERT_FILE`, `CURL_CA_BUNDLE`, `REQUESTS_CA_BUNDLE`,
`NODE_EXTRA_CA_CERTS`, `GIT_SSL_CAINFO`, `CARGO_HTTP_CAINFO`, `PIP_CERT`, `NPM_CONFIG_CAFILE` und
die anderen Variablen des Profils darauf zeigen. Werkzeuge, die das Bündel des Systems selbst lesen, sehen
unter jedem der üblichen Pfade, den der Rechner hat, das Bündel der Session (die Wurzeln des Hosts
plus dieses Zertifikat): `/etc/ssl/certs/ca-certificates.crt`, `/etc/pki/tls/certs/ca-bundle.crt`,
`/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`, `/etc/ssl/cert.pem` und
`/etc/ssl/ca-bundle.pem`. Ist ein solcher Pfad ein Verweis, wie unter Fedora, liegt das Bündel
auf der Datei, auf die er zeigt, und sonst kommt nichts aus `/etc/pki` in die Sandbox, vor allem
nicht `/etc/pki/tls/private` (#346).

**Nie im Vertrauensspeicher des Rechners.** Das Zertifikat wird nicht in den Vertrauensspeicher des
Systems oder des Browsers aufgenommen. Eine CA dort hieße, dass jeder, der an den Schlüssel kommt,
jede TLS-Verbindung des Nutzers fälschen kann, auch das Online-Banking, das mit Humanitl nichts zu
tun hat. Das Vertrauen endet an der Grenze der Sandbox: Wer `ca.crt` hat, kann nichts fälschen,
und wer `ca.key` hat, hat den Rechner schon. *Prüfung:* `ls -l $XDG_DATA_HOME/humanitl/ca/` zeigt
`0600` an `ca.key`; `trust list | grep -i humanitl` (oder `ls /usr/local/share/ca-certificates/`)
findet nichts.

**Vertrauen gegenüber Zielen: der Zertifikatsspeicher des Systems (HUM-257).** Die andere Richtung
ist, wem der Hintergrunddienst glaubt, wenn er sich selbst mit einem Ziel verbindet: im Weiterleitungsweg des
Proxys und in der Endpunkt-Probe hinter `ProbeLlm`. Standardmäßig sind das die Wurzeln des
Systemspeichers (`/etc/ssl/certs`, gepflegt mit `update-ca-certificates`), gelesen mit
`rustls-native-certs`, genauso wie für `curl` und den Browser, sodass eine Firmen-CA für einen
Modellserver im Firmennetz funktioniert.

- *Abwahl.* `tls.trust_system_store = false` (Schalter „Zertifikate des Systems" in den
  Einstellungen oder `humanitl config set tls.trust_system_store false`, wirksam nach einem
  Neustart des Hintergrunddienstes) nutzt nur `webpki-roots`. Der Schlüssel ist im Profil im Repository gesperrt.
- *Rückfall.* Liefert der Speicher keine brauchbare Wurzel, nimmt der Hintergrunddienst `webpki-roots`,
  statt jede Verbindung scheitern zu lassen; ein einzelnes Zertifikat, das rustls zurückweist,
  kostet eine Warnung im Log. Das Startlog nennt einmal, wie viele Wurzeln woher kamen
  (`upstream trust anchors loaded`, mit `anchors`, `source`, `skipped` und `env`).
- *Was ein Angreifer gewinnt.* Wer eine CA in den Systemspeicher legen kann, ist root, und root
  liegt außerhalb des Modells. Ein Prozess desselben Kontos außerhalb der Sandbox könnte den
  Hintergrunddienst über `SSL_CERT_FILE` oder `SSL_CERT_DIR` auf seinen eigenen Speicher lenken; er könnte
  ebenso gut `config.toml` ändern, und wer den Hintergrunddienst konfiguriert, ist nicht abgedeckt. **Diese
  Variablen dürfen nie auf einen Pfad zeigen, den die Sandbox beschreiben kann**, etwa das
  Projektordner. Der Hintergrunddienst warnt beim Start, wenn ein solcher Pfad für andere beschreibbar
  ist oder dem Konto gehört, und die Startzeile nennt die Umlenkung in `env`.
- *Was sich nicht ändert.* Die Sandbox bekommt weiterhin nur `ca.crt`, und die Entscheidung über
  eine Anfrage fällt vor jeder Verbindung; eine zusätzlich vertraute CA öffnet kein Ziel, das
  keine Regel und kein Mensch freigegeben hat.

**Die Test-Wurzel und ihr Flag (`--allow-test-ca`).** Bei Testläufen liegt das Ziel oft auf
demselben Rechner mit einem selbstsignierten Zertifikat. `humanitld --allow-test-ca` liest die
Datei in `resolver.test_ca` als PEM und fügt jedes Zertifikat darin als Vertrauensanker für die
Verbindungen des Proxys (und von `ProbeLlm`) zu Zielen hinzu. Der Pfad muss absolut sein (sonst
`CONFIG_012`, bevor die Datei angefasst wird); mit dem Flag und einer unbrauchbaren Datei startet
der Hintergrunddienst nicht (`CONFIG_010`); der Schlüssel ohne das Flag oder das Flag ohne den Schlüssel
vertraut nichts und warnt (`CONFIG_011`). Es ist ein Flag und kein Schlüssel, weil die
Konfiguration aus Dateien kommt, die ein Projekt mitbringen kann, und die Kommandozeile dem
Menschen gehört, der den Hintergrunddienst startet. Das Flag steht in keiner systemd-Unit und keinem
Startbefehl eines Pakets. Es ist in `ps -o args= -p <pid>` und als `WARN`-Zeile beim Start
sichtbar; über die Schnittstelle des Hintergrunddienstes ist es nicht sichtbar (`GetInfo` trägt dafür noch
keine Fähigkeit). Einen zweiten Hebel dieser Art gibt es nicht: `experimental.upstream_port_map`
wurde entfernt (HUM-088), weil ein stilles Umleiten von 443 auf einen anderen Port verschieben
würde, was ein Mensch freigegeben hat.

**Certificate Pinning.** Programme, die nur ein eingebautes Zertifikat akzeptieren, scheitern
sichtbar mit einem TLS-Fehler. Humanitl bietet **keinen** Rückfall, der die Verbindung
unverschlüsselt durchleitet: Das wäre ein Tunnel für beliebige Daten, und die Aufzeichnung wäre
eine Lüge.

**Grenzen und Zeitüberschreitungen.** Der Body der Anfrage wird vollständig gepuffert, bevor der
Mensch gefragt wird; wer nur Header zeigt und den Body streamt, versteckt genau den Teil, in dem
Daten hinausgehen. Die vollständige Liste mit Codes steht in [`reference/limits.md`](reference/limits.md):

| Grenze | Vorgabe | Bei Überschreitung |
|---|---|---|
| `limits.hold_body_cap_bytes` | 32 MiB | `413`, `BlockReason::BodyCap` und `LIMIT_001` mit dem Vorschlag einer Regel `ask` + `stream: true`, auch wenn eine Regel den Host erlaubt; außer bei einer passenden `allow`- oder `ask`-Regel mit `stream: true` |
| `limits.preview_cap_bytes` | 8 MiB | die Vorschau wird gekürzt; die Entscheidung bleibt möglich |
| `limits.max_decompress_ratio` | 100 | die Dekompression bricht beim Dekodieren ab (Zip-Bombe), `LIMIT_003` |
| `limits.hold_max_bytes` | 256 MiB | Summe aller Bodies in Bearbeitung, beim Puffern reserviert; eine Anfrage, die nicht mehr passt, bekommt `503`, `BlockReason::HoldMemory`, `LIMIT_002`; wartende Anfragen werden nie verworfen |
| `limits.hold_max_flows` | 200 | eine neue Anfrage bekommt `503`, `BlockReason::HoldMaxFlows`, `LIMIT_002` |
| `hold.timeout_secs` | 300 | `504`, `BlockReason::Timeout`: Ablauf heißt **blockieren**, nie erlauben |
| `limits.connect_timeout_secs` | 10 s | der Verbindungsaufbau zum Ziel bricht ab, der Flow ist `Failed` |
| `limits.header_timeout_secs` | 30 s | Kopf der Client-Anfrage und die Pause vor der nächsten Anfrage; außerdem der TLS-Handshake nach `CONNECT` und, bei einem gestreamten Upload, die Zeit vom Ende des Bodys bis zu den Antwort-Headern (`LIMIT_004`) |
| `limits.body_timeout_secs` | 300 s | Stille **zwischen zwei Stücken** eines Bodys, in beiden Richtungen: Body der Anfrage `408` mit `PROXY_011`; gestreamte Antwort abgeschnitten und als gekürzt markiert (`LIMIT_004`); nie eine Grenze für die Gesamtdauer |
| `limits.max_client_connections` | 256 | die Accept-Schleife antwortet `503` mit `Connection: close`; `PROXY_010`, einmal pro Minute zusammengefasst |

Die Zeitüberschreitungen messen absichtlich Stille, nicht Langsamkeit: Eine Gesamtdauer von 300
Sekunden würde den Strom des Modells, den erklärten Seitenkanal, und jeden langen Download
abschneiden. Ein langsamer, aber nie stiller Antwortstrom wird nur durch die Zahl der Verbindungen
begrenzt; eine Bandbreitengrenze gibt es noch nicht, und eine Gesamtfrist für das Puffern ist
HUM-258. `Expect: 100-continue` beantwortet der Proxy selbst; vor der Entscheidung erreicht kein
Byte den Upstream. Ein abgeschnittener Antwort-Body bleibt in jedem Export erkennbar
(`response_body_truncated`).

**`stream: true`: die eine Ausnahme vom Puffern (HUM-057).** Eine Anfrage über
`limits.hold_body_cap_bytes` lässt sich nicht wie jede andere anhalten. Sie wird blockiert, außer
eine Regel passt, die `stream: true` trägt und `allow` oder `ask` sagt, **und**
`hold.hard_block_checksum_secrets` ist aus. Dann fällt die Entscheidung am Kopf: `allow` lässt
ohne Nachfrage durch, `ask` hält an, und der Mensch sieht Methode, Ziel und Header, aber keinen
Body; erst die Freigabe liest den Rest der Leitung. Kopf, Query und Header werden durchsucht; der
Body geht **undurchsucht** hinaus, mit `LIMIT_001` als `Info` am Flow, und wird wie eine
gestreamte Antwort bis `limits.recorder_max_body_bytes` aufgezeichnet. Eine `block`- oder
`redact`-Regel mit `stream: true` streamt nicht. Der Vorschlag, den `LIMIT_001` bei einer
Blockierung macht, ist eine `ask`-Regel mit `stream: true`, nie `allow`. Mit eingeschalteter
harter Sperre greift `stream: true` nie, und `LIMIT_001` schlägt stattdessen vor, die Grenze
anzuheben.

### Anfragen, die Humanitl von sich aus stellt

Humanitl schickt keine Anfrage an einen Host außerhalb dieses Rechners, solange niemand sie
eingeschaltet hat (GitHub #204). Die Tabelle nennt jede Anfrage, die der Hintergrunddienst, die
Kommandozeile oder die App stellt, ohne dass ein Mensch in diesem Augenblick darum bittet, mit
ihrem Schalter. Jeder Schalter ist in einer frischen Installation aus; der Test `own_requests` im
Konfigurations-Crate hält Tabelle und Vorgaben zusammen, und der End-to-End-Test
`no_request_on_its_own` lässt einen frischen Hintergrunddienst in einem eigenen Netz-Namensraum
laufen, in dem es nur Loopback gibt (GitHub #206). Er scheitert am ersten Paket, das der Dienst oder
ein Programm, das er startet, an eine Adresse außerhalb von Loopback schickt, mit Namen oder als
IP-Adresse, am ersten Namen, den er über den Resolver von Humanitl oder als Paket an Port 53 an
ihm vorbei auflöst, und wenn einer der eigenen Zeitgeber des Dienstes keinen vollen Durchlauf
gemacht hat; ein Testbau lässt diese Zeitgeber in einem verkürzten Takt laufen, ein Release-Bau
nie, und der Test übergibt dem Dienst seinen Socket wie systemd, damit auch die Zeitgeber laufen,
die es nur dann gibt. Der Namensraum trennt nur das Netz: Ein Weg über einen lokalen Unix-Socket
zu einem Dienst des Rechners, etwa einem Cache für Namen oder D-Bus, ist kein Paket auf Loopback
und liegt außerhalb dessen, was der Test sieht; der Test startet den Dienst ohne die Adressen von
Session- und System-Bus. Wo das System keinen Namensraum ohne Privileg erlaubt (macOS, ein Linux,
das es verbietet), sieht der Test nur Namensauflösungen und sagt das; unter CI scheitert er
stattdessen.

| Anfrage | Wer sie stellt | Host | Wann | Was sie sendet | Schalter | Vorgabe vor #204 | Vorgabe jetzt |
|---|---|---|---|---|---|---|---|
| Update-Prüfung | der Hintergrunddienst, wenn die App (beim Start, danach stündlich) oder `humanitl settings` ihn nach dem Stand der Updates fragt | `api.github.com`, `github.com` und der Speicher von GitHub, auf den ein Download umgeleitet wird (`objects.githubusercontent.com`, `release-assets.githubusercontent.com`) | höchstens einmal am Tag | `GET` des letzten Releases, seines Manifests und der Signatur, mit `Accept` und `User-Agent: Humanitl/<Version>`; GitHub erfährt die Adresse und die installierte Version | `update.check` | an | aus |
| Versionsprüfung isoliert installierter Agenten, mit `install` auch ihr Update | der Hintergrunddienst, der einmal in der Stunde nachsieht, ob eine Prüfung fällig ist (GitHub #203) | je installiertem Agenten die Adresse, die sein Rezept nach der aktuellen Version fragt: `downloads.claude.ai` (Claude Code), `releases.openai.com` (Codex), `api.github.com` (OpenCode), `registry.npmjs.org` (pi); die Antigravity-CLI wird nie gefragt. Einer Umleitung folgt er nur zu einem Host des Rezepts dieses Agenten. Mit `install` erreicht der Wartungslauf des Updates die Hosts der Installation dieses Agenten, wie `humanitl agents update` | höchstens einmal am Tag je installiertem Agenten; ein Update nur, solange keine Session läuft | `GET` dieser Adresse mit `Accept` und `User-Agent: Humanitl/<Version>`, sonst nichts; der Anbieter erfährt die Adresse, die Version von Humanitl und dass dieser Agent installiert ist, nicht die installierte Version des Agenten. Aus der Antwort wird nur die Version gelesen, nichts geladen oder ausgeführt. Mit `install` lädt das Update wie ein Update von Hand | `agents.auto_update` (je Agent `agents.<id>.auto_update`) | gab es nicht | aus |
| Kontakt zum gespeicherten Modellserver | der Hintergrunddienst (`ProbeLlm`), wenn die App die Einrichtung zeigt, der Schalter an ist und der gespeicherte Server für das, was der Schritt zeigt, noch nicht gemessen ist; mit dem Schalter aus nur auf einen Klick (GitHub #206) | der Modellserver, den der Mensch gespeichert hat (`llm.endpoint`, der aktive Eintrag von `llm.servers`) | einmal je Wechsel von Server, Schlüssel oder Konfiguration, solange die Einrichtung offen ist | höchstens zwei `GET`-Anfragen nach der Liste der Modelle, den hinterlegten Schlüssel nur an den Origin dieses Servers | `llm.check_on_setup` | an, sobald ein Server gespeichert war | aus |

Nicht in der Tabelle, weil ein Mensch in diesem Augenblick darum bittet: `humanitl update check`
und „Jetzt prüfen", das Installieren eines Updates, die Probe eines Modellservers
(`humanitl llm test`, die Prüfung in den Einstellungen, „Ansprechen" und „Erneut prüfen" in der
Einrichtung), die Suche nach Modellservern
(`humanitl llm discover`), die Prüfung eines Entscheidungs-Proxys (`egress.check`), das
Installieren oder Aktualisieren eines Agenten (`humanitl agents install`, `update`) und die Frage an
die Anbieter der Agenten nach ihrer aktuellen Version (`humanitl agents status --check`, „Nach
Updates suchen" im Abschnitt Agenten und in der geführten Einrichtung). Ebenfalls nicht in der Tabelle: was der Proxy für einen Agenten weiterreicht.
Das ist Verkehr des Agenten, entschieden von den Regeln und von einem Menschen, nie eine eigene
Anfrage von Humanitl.

Zwei weitere Aufrufe geschehen ohne Klick und haben keinen Schalter, weil sie keine Anfragen von
Humanitl sind: Es liest die Version eines Agenten und die des Node.js dieses Rechners.

**Was dafür starten darf.** Eine Einstellung, ein Suchpfad und die `#!`-Zeile eines Skripts sind Wörter,
die zu Dateien sehr verschiedener Besitzer führen, und manche davon kann ein Agent geschrieben haben.
Deshalb startet Humanitl außerhalb einer Sandbox einen Agenten oder ein Node.js nur, wenn kein Agent
die Datei ändern kann:

- Der Pfad gilt mit aufgelösten Verweisen. Die Datei und jeder Ordner darüber müssen root gehören, und
  weder Gruppe noch andere dürfen in einen davon schreiben. Zwischen dieser Prüfung und dem Start
  könnte nur root dort eine andere Datei hinlegen.
- Unter macOS zählen beim Node.js auch Dateien des Nutzers unter Homebrews Orten `/opt/homebrew` und
  `/usr/local`, außer sie liegen im Projektordner oder in einem Ordner aus `mounts.extra_rw`. Der
  Hintergrunddienst
  kennt nur die Ordner des heutigen Profils und, bei einem Start, dieses Projekts; ein Node.js, das
  eine frühere Session mit Schreibzugriff auf Homebrew ersetzt hat, erkennt er nicht.
- In der gehärteten Unit (`PrivateUsers=yes`) sehen Dateien von root und von jedem anderen fremden
  Konto gleich aus. Dort gilt die Regel nur unter `/usr`, für Dateien eines solchen Kontos. Sicher
  ist, dass keine davon dem Konto des Nutzers gehört, mit dem ein Agent schreibt.

**Die Version eines Agenten** steht in der Zeile `agent` der Einrichtungsprüfung (`Doctor`, den die App
von sich aus fragt, und `humanitl doctor`). Sie kommt aus Dateien, wo diese sie nennen: aus der
`package.json` eines npm-Pakets oder aus dem Namen der Programmdatei, wo ein Installationsprogramm eine
Datei je Version behält. Übernommen wird daraus nur eine Versionsnummer, und eine `package.json`, die
ein Verweis, keine gewöhnliche Datei oder größer als 1 MiB ist, wird nicht gelesen. Sonst fragt Humanitl
das Programm (`<agent> --version`), aber nur ein natives, das die Regel oben erfüllt, ohne die Ausnahme
für Homebrew. Bei jedem anderen Programm sagt die Zeile, wo es liegt und dass seine Version nicht
geprüft wurde; das ist kein Befund und hält nichts auf. Ob ein fremdes Programm ins Netz geht, wenn es
gefragt wird, kann Humanitl weder sehen noch entscheiden. Es startet es im Ordner `/` mit einer
Umgebung, die nur die Schalter enthält, die die Hersteller gegen Update-Prüfung und
Nebenverkehr dokumentieren, dieselben, die die Adapter für eine Session setzen:
`CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`, `DISABLE_UPDATES=1`,
`OPENCODE_DISABLE_AUTOUPDATE=true`, `OPENCODE_DISABLE_MODELS_FETCH=true`, `PI_OFFLINE=1`,
`PI_SKIP_VERSION_CHECK=1`, `PI_TELEMETRY=0` und `AGY_CLI_DISABLE_AUTO_UPDATE=true`. Der Schalter
von Codex ist eine Einstellung in seiner eigenen Konfigurationsdatei
(`check_for_update_on_startup`), die die Probe nicht schreibt; was ein Programm über seine dokumentierten Schalter hinaus tut,
liegt außerhalb dessen, was Humanitl steuert.

**Die Version des Node.js** (`node --version`, #307) zählt für einen Agenten aus einem npm-Paket, der auf
dem Node.js dieses Rechners läuft. Humanitl vergleicht sie mit der, die das Paket verlangt: im
Status, im Startvorschlag, vor einer Session und bei einer Installation.

- Alles andere auf dem Weg ist unbekannt: ein leerer oder relativer Eintrag des Suchpfads, einer, der
  ins Projekt führt, ein `node` in einem Ordner, der die Regel nicht erfüllt, ein Ordner, den die
  Sandbox nicht von diesem Rechner bekommt. Ein lesbarer Ordner ohne `node` wird übergangen, wer auch
  immer hineinschreiben darf. Ein unbekanntes Node.js wird nie gestartet und hält nie eine Installation oder Session auf.

Das Programm bekommt eine leere Umgebung, `/` als Ordner und fünf Sekunden; gelesen werden höchstens
4 KiB seiner Antwort, und übernommen wird nur eine Versionsnummer. Die Antwort gilt eine Minute.

**Die Werkzeuge des Systems** sind die Programme, die Humanitl startet, ohne dass ein Mensch eines nennt:
`bwrap`, `systemctl`, `systemd-run`, `journalctl`, `secret-tool`, die Programme der Isolationsstufe „Eigener
Kernel", `tar` und `cp` für eine Aktualisierung aus dem Archiv, `pkexec` mit `apt-get` oder `dnf` für ein Paket
und `xdg-open` für die Adresse einer Anmeldung. Hintergrunddienst und Kommandozeile suchen sie nach einer Regel
(`humanitl_config::system_tool`): Der Suchpfad wird der Reihe nach durchgegangen, und es zählt das erste
Programm, das das Konto, unter dem Humanitl läuft, nicht ändern kann. Weder der Ordner mit dem Namen noch die
Datei, zu der er führt, noch ein Ordner oder Verweis auf dem Weg darf diesem Konto gehören, für alle oder für
eine Gruppe dieses Kontos schreibbar sein.

- Ein leerer oder relativer Eintrag des Pfads zählt nie. Ein Eintrag, der selbst ein Verweis ist, steht für den
  Ordner, zu dem er führt, und von dort startet das Programm.
- Liegt dort kein solches Programm, gibt es keines. Der Befund nennt das erste übergangene und rät, das Paket
  des Systems zu installieren. Ist das gefundene `bwrap` für etwas zu alt, nennt der Befund auch eines, das
  davor übergangen wurde. In der Zeile `bwrap` nennt `humanitl doctor` es auch neben einem tauglichen, als
  Auskunft.
- Eine POSIX-Zugriffsliste wird nicht zerlegt: Eine Datei oder ein Ordner mit einer solchen Liste, deren
  Gruppenrechte (dann die Maske der Liste) das Schreiben erlauben, gilt als offen für das Konto.
- In einem Ordner mit Sticky-Bit kann nur der Besitzer eines Eintrags oder des Ordners den Eintrag ersetzen.
  Dort zählt die Gruppe nicht, und der Eintrag muss dem Besitzer des Ordners gehören; ein Nix-Store für mehrere
  Nutzer, der seiner Baugruppe offensteht, enthält also Werkzeuge des Systems.
- In der gehärteten Unit (`PrivateUsers=yes`) lassen sich fremde Gruppen nicht unterscheiden. Ein Ordner, der
  einer solchen Gruppe offensteht, gilt als offen für den Nutzer, wenn dieser in irgendeiner fremden Gruppe ist.
  Ein Ordner muss also root allein gehören, wie `/usr/local/bin` unter Debian 13. Steht er einer Gruppe wie
  `staff` offen, zählen seine Programme nach `sudo chmod g-w /usr/local /usr/local/bin`.
- Gesucht wird bei jedem Gebrauch eines Werkzeugs, nie einmal für die Lebenszeit des Hintergrunddienstes: Ein
  Paket, das installiert wird, während er läuft, zählt beim nächsten Gebrauch, und ein Programm, dessen Ordner
  inzwischen dem Konto offensteht, startet nicht mehr.
- `gpg`, das die Signatur eines Herstellers prüft, folgt derselben Regel an seinen zwei Orten, `/usr/bin` und
  `/usr/local/bin`.
- Root kann jedes Programm ändern, für root gibt es also keines. Humanitl ist nicht dafür gemacht, als root zu
  laufen; der Befund rät, es als eigener Nutzer zu starten.

Nicht gelesen werden Zugriffslisten, die nicht Teil der Rechte sind: die von NFSv4 und die von macOS
(`chmod +a`). Unter macOS zählt jede Gruppe als eine des Kontos, und die Programme, die Humanitl dort startet,
haben feste Orte in Ordnern des Systems.

Selbst gebaute Programme unter dem Heimverzeichnis, Linuxbrew und ein Nix-Store für einen einzelnen Nutzer,
deren Ordner einem Nutzer gehören, enthalten keine Werkzeuge des Systems. Ein Pfad, den ein Mensch für ein
Programm der Stufe „Eigener Kernel" setzt (`sandbox.qemu.*`), gilt, wie er dasteht; das Profil im Repository
kann keinen setzen. Editor und App kommen aus dem eigenen Suchpfad des Menschen, wie in seiner Shell. Ein
Werkzeug bekommt eine eigene Umgebung mit nur dem, was es braucht: `secret-tool` den Sitzungsbus, das
Laufzeitverzeichnis und das Heimverzeichnis, `journalctl` (immer ohne Pager) und `pkexec` Terminal
und Sprache neben der Session. `tar` startet kein weiteres Programm, denn das gzip packt Humanitl selbst aus.
`xdg-open` sucht den Browser, den der Mensch gewählt hat; es bekommt die Umgebung des Menschen ohne die
Variablen, die den Linker lenken, und den Suchpfad ohne die Ordner, die das Konto ändern kann. Ein Browser in
`BROWSER` ist die eigene Wahl des Menschen, wie der Editor.

Wer `update.check = true` in seiner `config.toml` stehen hatte, behält die tägliche Prüfung; nur
die Vorgabe hat sich geändert. Bis die Einrichtung beim ersten Start die Frage einmal stellt
(GitHub #190), zeigt das Startfenster eine leise Aktion „Nach Updates suchen", solange
`update.check` aus ist und niemand den Schlüssel gesetzt hat; die Aktion fragt einmal, jetzt, und
schaltet nichts ein.

### Härtung des Dienstes

Die systemd-Unit (`packaging/systemd/humanitld.service`) läuft als Nutzerdienst, nie als
System-Unit, und ist gehärtet, so weit das Sandbox-Backend es zulässt (HUM-053): `NoNewPrivileges`,
`PrivateTmp`, `ProtectSystem=strict` mit `ReadWritePaths` für die Daten-, Konfigurations- und
Laufzeitverzeichnisse, `PrivateIPC`, `PrivateMounts`, `PrivateUsers`, `ProtectClock`,
`ProtectControlGroups`, `ProtectProc=invisible`, `KeyringMode=private`,
`LockPersonality`, `RestrictRealtime`, `RestrictFileSystems=~@privileged-api`,
`CapabilityBoundingSet=CAP_SYS_ADMIN`, `SystemCallFilter=@system-service @mount @sandbox sethostname`,
`SystemCallFilter=~@module`
und `RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK`. Jeder Kindprozess des Hintergrunddienstes
erbt diese Einschränkungen, die Sandbox und der Agent eingeschlossen; sie ergänzen die drei
Garantien und ersetzen keine davon.

Bewusst **nicht** gesetzt, jeweils gemessen: `RestrictNamespaces` (die Sandbox braucht
Namespaces), `ProtectKernelTunables`, `ProtectKernelLogs` und `ProtectHostname` (die Sandbox
könnte ihr eigenes `/proc` nicht mehr einhängen), `RestrictSUIDSGID`, `MemoryDenyWriteExecute`
(vom Agenten geerbt; node und jede JIT-Laufzeit stirbt beim Start),
`SystemCallArchitectures=native` (der Shim stirbt, wenn er seinen eigenen Filter prüft),
`PrivateDevices` (kein Terminal für den Agenten), `ProtectHome` und seit HUM-529
`ProtectKernelModules`: Es legte im Mount-Namensraum des Hintergrunddienstes ein nur lesbares tmpfs über
`/usr/lib/modules`, bubblewrap nahm diese Einhängung mit dem rekursiven Bind von `/usr` in jede
Sandbox mit, und der Shim lehnte sie als Einhängung außerhalb des Plans ab (`SANDBOX_049`); mit
Humanitl 0.4.0 startete keine Session über den Hintergrunddienst, und die Stufe „Eigener Kernel" verlor die Module
ihres Gastkernels (`SANDBOX_045`). Ein Benutzerdienst hat kein `CAP_SYS_MODULE` und lädt ohnehin
kein Modul; `SystemCallFilter=~@module` verwehrt `init_module`, `finit_module` und
`delete_module` dem Hintergrunddienst und jedem Kind weiterhin.
`ProtectHome=read-only` passt nicht zu Projekten unter `$HOME`, die beschreibbar eingehängt
werden; der Hintergrunddienst läuft ohnehin als derselbe Nutzer. `ProtectSystem=strict` macht alles außerhalb
von `$HOME` und dem Laufzeitverzeichnis schreibgeschützt: Ein Projekt außerhalb von `$HOME` ist in
der Sandbox schreibgeschützt, bis der Mensch eine eigene `ReadWritePaths`-Zeile hinzufügt
([`INSTALL.md`](INSTALL.md)).

**Ubuntu mit eingeschränkten User-Namespaces (GitHub #343).** Wo AppArmor User-Namespaces nur
Programmen mit einem Profil gibt (`kernel.apparmor_restrict_unprivileged_userns = 1`, Vorgabe seit
Ubuntu 23.10), bekommt der Dienstverwalter eines Nutzers keinen, und die Unit verliert die Zeilen, die
einen brauchen: `PrivateUsers`, `PrivateTmp`, `PrivateIPC`, `PrivateMounts`, `ProtectSystem=strict` mit
`ReadWritePaths`, `ProtectClock`, `ProtectControlGroups` und `CapabilityBoundingSet`. Dort sieht der
Hintergrunddienst das `/tmp` und die IPC-Objekte des Systems, und von Systemdateien halten ihn nur die
Rechte des Benutzerkontos ab, wie jedes andere Programm dieses Kontos. `NoNewPrivileges`, beide
Systemaufruf-Filter, `RestrictAddressFamilies`, `RestrictFileSystems`, `ProtectProc`, `KeyringMode`,
`LockPersonality` und `RestrictRealtime` bleiben. `humanitl doctor` sagt das in seiner Zeile
`systemd_user`. Die Sandbox selbst ist dieselbe: Die drei Garantien stützen sich nicht auf die Unit, und
der Agent kann weiterhin keinen eigenen User-Namespace anlegen.

Das AppArmor-Profil, mit dem die Sandbox dort startet, schränkt nichts ein. Es gibt `humanitl`,
`humanitld` und jedem Programm, das sie außerhalb der Sandbox starten, das Recht, User-Namespaces
anzulegen. Für Programme, die nicht über Humanitl gehen, bleibt die Einschränkung: `bwrap`, von einem
anderen Programm gestartet, bleibt gesperrt. Innerhalb eines Kontos ist sie keine Schranke: Ein Programm,
das schon als derselbe Nutzer läuft, kann das Recht über Humanitl erreichen, auch beim `.deb`. Das Recht
gibt kein root und keinen Weg aus einer Sandbox. Das `.deb` nennt zwei Dateien, die nur root ersetzen
kann. Eine Installation ohne root braucht ein Profil für Dateien in einem Ordner des Menschen, und ein
anderes Programm desselben Kontos kann diese außerdem ersetzen; der Befehl, der das Profil schreibt, sagt
das.

**Die Stufe „Eigener Kernel" unter der Unit (HUM-434, HUM-444).** Keine Eigenschaft der Unit wird für sie
gelockert, keine für bubblewrap. Jede Eigenschaft mit eigenem Mount-Namensraum (`PrivateTmp`,
`ProtectSystem`, `PrivateMounts`, `ProtectClock`, `ProtectControlGroups`, `ProtectKernelModules`,
`PrivateIPC`, `PrivateUsers`; in einer Nutzer-Unit bringt jede einen eigenen Nutzer-Namensraum mit)
stellt den Hintergrunddienst in einen eigenen Nutzer-Namensraum, und sie für ein Backend zu lockern hätte
den größten Teil der Härtung aufgehoben. Die Hilfsprozesse einer Micro-VM laufen deshalb nie als
Kinder des Hintergrunddienstes: Er startet sie als eine vorübergehende Unit des Dienstverwalters des
Nutzers (`systemd-run --user`, das Programm hinter `/usr/bin/env -i` mit genau der Umgebung, die der
Hintergrunddienst ihm gibt, nie der des Dienstverwalters), mit einer eigenen Härtung
([Abschnitt 14](#14-linux-qemu-micro-vm-own-kernel)). Die Unit heißt `humanitl-<session>` und endet mit
dem Hintergrunddienst (`BindsTo`) und als Ganzes (`KillMode=control-group`). Das Beenden einer Session
stoppt auch ihre Unit; keine Unit überdauert die Abmeldung, und der Hintergrunddienst schaltet nie
„linger" ein. Ein Dienstverwalter, der nicht antwortet, älter als systemd 254 ist oder dem
`systemd-run` fehlt, hält den Start mit `SANDBOX_050` auf. Der Preis: Ein übernommener Hintergrunddienst
kann eine vorübergehende Unit des Nutzers außerhalb seiner eigenen Härtung starten
([`THREAT-MODEL.md`](THREAT-MODEL.md)). Weil die Prozesse der Unit keine Kinder des
Hintergrunddienstes sind, erben sie nichts: Ihre Deskriptoren reisen über einen Socket der Session,
`0600` in einem eigenen Verzeichnis mit `0700`, der genau eine Verbindung annimmt, von der uid des
Hintergrunddienstes (`SO_PEERCRED`) und mit einem Einmal-Token von 128 Bit, und schließt, bevor
irgendetwas geprüft wird. Der Hintergrunddienst entfernt die Socket-Datei, bevor er einen Deskriptor
schickt. Derselbe Weg dient einem Hintergrunddienst, der aus einem Terminal startet, damit überall ein
Weg geprüft wird.

**Socket-Aktivierung.** Das Paket liefert `humanitld.socket` mit: systemd bindet
`$XDG_RUNTIME_DIR/humanitl/daemon.sock` mit Modus `0600` in einem Verzeichnis mit `0700` und
übergibt den Deskriptor an den Hintergrunddienst. Der Hintergrunddienst nimmt ihn nur, wenn `LISTEN_PID` ihn selbst
nennt, genau ein Socket übergeben wurde und es ein lauschender Unix-Stream-Socket an genau dem
Pfad ist, den die Clients suchen; sonst startet er nicht (`DAEMON_013`). Er entfernt
`LISTEN_PID`, `LISTEN_FDS` und `LISTEN_FDNAMES` vor dem ersten Thread aus seiner Umgebung, und
weder das Sandbox-Backend noch der Agent erbt den lauschenden Socket. Das Token schreibt weiterhin
der Hintergrunddienst selbst, und ohne das Token nimmt der Dienst keinen Aufruf an.

**Fuzzing.** Sechs cargo-fuzz-Ziele laufen jede Nacht je zehn Minuten
(`.github/workflows/fuzz-nightly.yml`, HUM-056): der HTTP-Anfragepfad, der Body-Decoder (gzip,
deflate, brotli), der Chunked-Decoder, der YAML-Parser für Regeln, die Filtersprache für Flows und
der Audit-Verifizierer.

### Ein Entscheidungs-Proxy hinter Humanitl (HUM-511, HUM-512)

Ab Werk aus. Mit `egress.proxy = "http://HOST:PORT"` verlässt jede Anfrage des Agenten, die
Humanitl erlaubt, den Rechner über einen abfangenden Proxy deiner Wahl (ADR-0022): `https` als
`CONNECT`-Tunnel, in dem Humanitl erneut TLS mit dem Namen des Ziels spricht und das Zertifikat gegen
`egress.proxy_ca` prüft, `http` als Anfrage in absoluter Form. Regeln, Halt, die harte Sperre für
bestätigte Geheimnisse und die Aufzeichnung geschehen zuerst in Humanitl, und ein `block` erreicht
diesen Proxy nie. Er sieht den entschlüsselten Verkehr, auch Geheimnisse, die Humanitl nicht
gesperrt hat; die Vertrauensgrenze für Inhalte wandert zu ihm, die Isolierung nicht, denn die
Verbindung zu ihm baut der Hintergrunddienst auf dem Host auf, und die Sandbox hat keinen Weg dorthin. Ist er
nicht erreichbar oder passt sein Zertifikat nicht, scheitert die Anfrage mit einem Befund
(`PROXY_012` bis `PROXY_019`); direkt geht nichts hinaus. Seine CA gilt nur auf diesem Weg. Mit
`egress.proxy_resolve = "proxy"` (Vorgabe) löst Humanitl nichts auf und lehnt nur private
IP-Literale und lokale Namen ab; ein öffentlicher Name, der auf eine private Adresse zeigt, ist dann
Sache des Proxys. Mit `"humanitl"` prüft Humanitl jede Adresse, und die DNS-Anfrage geht hinaus,
bevor der Proxy entschieden hat. Die Prüfung bindet nur einen Proxy, der zur Adresse im `CONNECT`
verbindet; Burp Suite 2026.11.2 löst den Namen aus `Host` erneut auf (beobachtet am 2026-11-18,
HUM-524), mit Burp also `"proxy"` nehmen.

**Der Proxy dahinter entscheidet (`hold.ask_mode = "upstream"`, HUM-512).** Ein zweites Opt-in auf
dem ersten: Eine Anfrage ohne Regel oder mit `ask` wird nicht in Humanitl gehalten, sondern an den
Proxy weitergeleitet, und dort entscheidet ein Mensch mit dem Werkzeug, das er kennt. Aus „jede
ausgehende Anfrage wartet in Humanitl auf einen Menschen" wird „jede ausgehende Anfrage ist
freigegeben durch eine Regel, einen Menschen oder den Entscheidungs-Proxy deiner Wahl".

- *Nur mit einem Proxy, der benutzt wird.* Ohne `egress.proxy` lehnt das Laden den Modus ab
  (`CONFIG_003`), und ein Start lehnt ihn ab, solange der laufende Hintergrunddienst noch direkt hinausgeht
  (die Einstellung wirkt erst nach dem Neustart). Keine Anfrage ohne Regel geht unentschieden
  hinaus.
- *Erst die Regeln.* `block` bleibt endgültig und erreicht den Proxy nie; `allow` und die
  Durchreiche zum Sprachmodell gehen ebenfalls über ihn, ohne Halt. Eine Ausnahme von „erst die
  Sperre" gilt in jedem Fragemodus: Die erklärte Durchreiche zum Sprachmodell ist ein
  mitgeliefertes `allow`, das vor den eigenen Block-Regeln rangiert; eine Anfrage, die sie trifft,
  geht auch unter einem `block "**"` über den Proxy hinaus, aufgezeichnet als `passthrough`, nie
  als `upstream`. `redact` hält weiter in Humanitl, außer das Abfangen ist pausiert (dann geht sie
  sofort hinaus, als `paused` aufgezeichnet, wie alles, was warten würde). Die harte Sperre (`hold.hard_block_checksum_secrets`) gilt auch für die Weitergabe:
  Eine solche Anfrage sperrt das System (`403`, Grund `secret`), und der Proxy sieht kein Byte davon.
- *Inhalt.* Der Proxy sieht den entschlüsselten Verkehr, auch die Durchreiche zum Sprachmodell, und
  entscheidet jetzt auch darüber; die Vertrauensgrenze für Inhalte wandert zu ihm, die Isolierung
  nicht.
- *Wer auflöst.* Mit `"proxy"` ist ein öffentlicher Name, der auf `127.0.0.1`, das LAN oder eine
  Metadaten-Adresse zeigt, vom Proxy abzulehnen; mitmproxy hat keine solche Sperre. Mit
  `"humanitl"` ist die Prüfung nur mit einem Proxy ganz, der zur Adresse im `CONNECT` verbindet
  (mitmproxy tut das; Burp Suite 2026.11.2 löst den Namen aus `Host` erneut auf, beobachtet am
  2026-11-18, HUM-524), und der Name geht als DNS-Anfrage hinaus, bevor dort entschieden ist (ADR-0006 gilt im Opt-in nur zur Hälfte). Die Moduszeile jeder Session und
  `humanitl sessions` sagen, was gilt.
- *Was Humanitl aufzeichnet.* Die Quelle `upstream` (im Audit `decision: forward`,
  `decided_by: upstream`) und den Status der Antwort des Proxys in `flow.responded`; Humanitl
  behauptet keine Freigabe und keine Sperre, die es nicht gesehen hat. Der Agent bekommt die
  Antwort des Proxys unverändert, auch ein `403`; nach `egress.proxy_response_timeout_secs` ein
  `502`.
- *Wenn die Verbindung schließt.* Ging die Anfrage über den Proxy hinaus und endet die
  Verbindung danach ohne Antwort („Drop" in Burp Suite mit „Suppress Burp error messages in
  browser", `444` in mitmproxy), bekommt der Agent ein `502`, dessen erste Zeile `Closed without
  an answer by the decision proxy or the target behind it.` lautet, nicht `Blocked by Humanitl.`,
  und der Fluss scheitert mit `upstream_proxy_closed`, nicht mit `upstream_connect`
  (`UpstreamError::ProxyClosed`, HUM-555). Ein abfangender Proxy schließt selbst; durch einen
  Tunnel, den er nicht abfängt, hat womöglich das Ziel geschlossen, und Humanitl kann das nicht
  immer unterscheiden. Warum, sagt der Grund nie: Eine Entscheidung dort und ein Fehler des
  Proxys sehen gleich aus. Er steht in der Historie und der Aufzeichnung (`FlowSummary.error`)
  und seit HUM-565 im HMAC-Audit-Log als `flow.failed` mit Fluss und Grund, unter der Session,
  ohne etwas von der Anfrage.
  `upstream_connect` bleibt für einen Proxy, der nicht erreichbar ist, `CONNECT` ablehnt oder
  `407` sagt.
- *Grenze: eigene Antworten des Proxys.* Humanitl kann eine Antwort, die der Proxy selbst
  schreibt, nicht von einer unterscheiden, die er vom Ziel weiterreicht; im Tunnel kommen beide
  über seine TLS-Verbindung, und nichts, was alle Proxys teilen, kennzeichnet sie. Humanitl rät
  keine Seitentexte eines Herstellers. Ein „Drop" mit Fehlerseite erscheint deshalb im Audit und
  in der Historie als `200`, als weitergeleitet (die Vorgabe von Burp Suite, „Request was dropped
  by user."), ebenso eine Fehlerseite des Proxys über das Ziel. Die Anleitung zu Burp Suite
  schaltet diese Seiten ab.

## 7. Die Regel-Engine

Regeln sind eine geordnete Liste; die erste passende gewinnt; die Vorgabe ist `ask`.
Session-Regeln (im Speicher, `expires: session`) werden vor dauerhaften ausgewertet, sodass eine
gerade getroffene Entscheidung sofort gilt. Die Feldreferenz ist [`reference/rules.md`](reference/rules.md).
Die Fallen sind alle bekannt und alle getestet (ESC-4):

- **Normalisierung vor dem Vergleich.** Host-Namen werden mit `idna::domain_to_ascii` in A-Labels
  (Punycode) umgewandelt, kleingeschrieben und von einem abschließenden Punkt befreit.
  `API.GITHUB.COM.` passt auf `*.github.com`.
- **Globs arbeiten auf Labels, nicht auf Zeichen.** `*` ist genau ein Label, `**` eines oder
  mehrere. `*.github.com` passt auf `api.github.com`, aber **nicht** auf `github.com` selbst und
  **nicht** auf `a.b.github.com`. Ein Vergleich auf Teilzeichenketten wäre das klassische Loch:
  `evil-github.com` und `github.com.evil.io` passen nie.
- **Internationalisierte Namen sehen aus wie andere.** `xn--80ak6aa92e.com` erscheint in vielen
  Schriften als `аpple.com` mit einem kyrillischen „а". Das Fenster zeigt immer die A-Label-Form
  und daneben die Identität aus dem mitgelieferten Katalog.
- **IP-Literale passen nie auf einen Host-Glob.** Sie brauchen eine ausdrückliche Regel mit
  `host: "ip:192.168.1.50"` oder `host: "cidr:192.168.0.0/16"`.
- **Private Bereiche werden verweigert.** Löst ein Name zu RFC 1918, `127/8`, `169.254/16`
  (einschließlich `169.254.169.254`, der Metadaten-Adresse der Clouds), `100.64/10`, `0/8`,
  `192.0.0/24`, `198.18/15`, `240/4`, `::`, `::1`, `fc00::/7`, `fe80::/10` oder `fec0::/10` auf,
  wird die Verbindung verweigert, außer die passende Regel trägt `allow_private: true`. Dasselbe
  gilt für IPv6-Adressen, die eine solche IPv4-Adresse in einem festen Muster einbetten
  (IPv4-mapped, IPv4-compatible, IPv4-translated, NAT64 `64:ff9b::/96`, 6to4 `2002::/16`, ISATAP),
  und für Teredo (`2001::/32`) und lokales NAT64 (`64:ff9b:1::/48`), deren eingebettete Adresse
  sich nicht eindeutig lesen lässt. 6rd hat kein festes Präfix und wird nicht erkannt.
- **Übereinstimmung der Authority.** Nach der TLS-Terminierung wird der `Host`-Header oder die
  `:authority` jeder Anfrage mit dem `CONNECT`-Ziel und der SNI verglichen. Eine Abweichung wird
  ohne Nachfrage blockiert (`BlockReason::AuthorityMismatch`, `403`): die Abwehr gegen Domain
  Fronting.
- **DNS nach dem Erlauben.** Siehe unten.
- **WebSocket.** Ein Upgrade passt nur auf eine Regel, die `upgrade: websocket` trägt; sonst
  `ask`. Das Fenster sagt vor der Freigabe, dass Frames aufgezeichnet werden und nicht auf eine Entscheidung warten.
- **Weiterleitungen erben nichts.** Ein `301` oder `302` lässt den Client eine neue Anfrage an ein
  neues Ziel schicken, die erneut durch die Regeln läuft.
- **Unbekannte Methoden führen zu `ask`**, nie zu `allow`.
- **Eine Regel, die sich nicht lesen lässt, erweitert nie, was erlaubt ist (HUM-561).** Sie kostet
  nur sich selbst; die übrigen Regeln gelten. Weil die erste passende Regel gewinnt, deckt jede Regel
  die unter ihr ab, die mitgelieferten eingeschlossen; eine `block`-, `ask`- oder `redact`-Regel
  einfach wegzulassen, ließe deshalb womöglich ein breiteres `allow` darunter entscheiden. An ihrem
  Platz steht darum bis zur Reparatur die Regel selbst, wenn Aktion und Bedingung lesbar sind (eine
  Sperre bleibt eine Sperre, ohne Ende), sonst `ask` für ihren Host (gewöhnliche Anfragen und
  WebSocket-Upgrades) oder, wenn schon der Host nicht lesbar ist, für jeden Host und jede Adresse;
  ein lesbares `expires: session` behält den Rang der Session. Nur eine `allow`-Regel fehlt einfach.
  Weil der Ersatz nicht in der Liste steht, lehnt der Hintergrunddienst eine Änderung, die eine Regel über ihn
  höbe, mit `RULES_009` ab, bis der Eintrag repariert ist. Gesperrt wird
  nichts, was du nicht gesperrt hast. Der Eintrag bleibt in `rules.yaml` und wird an seinem Platz
  zurückgeschrieben; eine Datei, die sich als Ganzes nicht lesen lässt, wird gar nicht geschrieben.
- **Keine Regel hebt die harte Sperre auf.** Mit eingeschaltetem
  `hold.hard_block_checksum_secrets` geht eine Anfrage, die ein durch Prüfsumme bestätigtes Secret
  trägt, nicht unverändert hinaus: Eine `allow`-Regel und die LLM-Durchleitung blockieren sie als
  System (`BlockReason::Secret`, `403`); ohne Regel wartet sie auf eine Entscheidung, und `Decide(Allow)` endet
  mit `HOLD_004`. Sie geht nur bearbeitet hinaus, und nur, wenn ein zweiter Scan der bearbeiteten
  Fassung kein solches Secret mehr findet (HUM-049, HUM-159). Die Prüfung sitzt im Hintergrunddienst, nicht
  im Fenster. Ein überlappender Fund entfernt nie einen durch Prüfsumme bestätigten Fund: Ein
  eigener Begriff (`findings.user_terms`) oder ein bekanntes Secret über denselben Bytes steht
  neben ihm, nie an seiner Stelle (#96). Zwei Ausnahmen gehören dem Nutzer selbst: Ein Wert,
  dessen Hash der Nutzer in `findings.ignored_hashes` eingetragen hat, ist kein Fund, auch ein
  durch Prüfsumme bestätigter, und dieser Schlüssel ist Profilen im Repository verwehrt; und der eigene
  Zugangsschlüssel des Nutzers zum Modell ist kein Fund in der Kopfzeile, die seine Maske nennt,
  in einer Anfrage an seinen eigenen Inferenz-Endpunkt
  ([Abschnitt 5.1](#51-the-llm-passthrough)).

**DNS nach dem Erlauben (ADR-006).** Ein Host-Name trägt bis zu 63 Byte pro Label und 253
insgesamt. Wer `ZGllcyBpc3QgZWluIGdlaGVpbW5pcw.attacker.example` auflösen lässt, hat die Daten
übertragen, sobald irgendein Resolver fragt: Der autoritative Server des Angreifers sieht die
Abfrage, auch wenn keine HTTP-Verbindung folgt. Ein Proxy, der auflöst, **bevor** ein Mensch
entschieden hat, ist selbst der Ausleitungskanal. Humanitl hält Anfragen deshalb am Host-Namen als
Zeichenkette an. Es löst erst nach `allow` auf, genau einmal, über den Port `Resolver`, nie über
den System-Resolver eines HTTP-Connectors; hinter dem Port antwortet der Namensdienst des Systems
oder, wenn `resolver.nameserver` gesetzt ist, fragt hickory genau diesen Server. Die gefundene
Adresse wird an die Verbindung geheftet (`Egress::connect(authority, Some(ip))`), sodass eine
zweite Abfrage kein anderes Ziel liefern kann (DNS-Rebinding). Die Domain-Vorschau im Fenster holt
nichts aus dem Netzwerk; sie kommt aus einem mitgelieferten Katalog.

*Prüfung.* `humanitl rules test https://api.github.com/repos/x/y` gibt die passende Regel aus und
endet mit 0 (allow), 10 (block) oder 11 (ask). ESC-4 führt die vollständige Tabelle aus. ESC-3
beobachtet auf dem Rechner, dass für einen Namen, dessen Anfrage auf eine Entscheidung wartet, vor der Entscheidung keine Abfrage
geschieht: Der Hintergrunddienst des Testlaufs fragt über `resolver.nameserver` einen aufzeichnenden Nameserver
(`tests/escape/dns-stub.py`), und `dns_not_before_decision`, `dns_after_allow_once` und
`meta_no_dns_lookup` lesen dessen Log (HUM-115). Der Namensdienst des Systems hängt nach der
Entscheidung an derselben einzigen Aufrufstelle; `daemon/crates/proxy/tests/dns_after_allow.rs`
beweist das im Hintergrunddienst.

## 8. Das Audit-Log

Die Aufzeichnung ist lokal: Flows, Entscheidungen und Bodies in SQLite unter
`$XDG_DATA_HOME/humanitl/humanitl.db`, große Bodies inhaltsadressiert unter
`$XDG_DATA_HOME/humanitl/blobs/<hex[0..2]>/<sha256>` und zusätzlich das Log
`$XDG_DATA_HOME/humanitl/audit/audit.jsonl` (HUM-050). Jeder Eintrag ist eine Zeile kanonisches
JSON mit `seq`, `ts`, `session`, `kind`, `data`, dem Hash des Vorgängers (`prev`) und seinem
eigenen `hash`, versiegelt mit HMAC-SHA256. Bodies, Header, Klartextwerte von Funden und die Notiz
zu einer Blockierung stehen nie im Log; der Pfad einer Anfrage nur als SHA-256; der Host im
Klartext. Ein Fluss, dessen Weg zum Ziel scheitert (DNS, Verbindung, TLS, private Adresse, Frist
oder der Entscheidungs-Proxy dahinter, der ohne Antwort schließt), endet mit `flow.failed`, das
nur den Fluss und den Grund `upstream_*` trägt, den auch der Agent in seinem `502` liest
(HUM-565); ohne ihn endete ein solcher Fluss nach `flow.decided` ohne Ergebnis. `session.ended`
zählt diese Einträge im Feld `failed` (#145): die Zahl der `flow.failed`, die der Audit-Sink für
die Session geschrieben hat, nicht die Zahl der gescheiterten Flüsse. Ein Fluss, dessen Ereignis
`Failed` in eine Lücke des Sinks fällt (`audit.events_dropped`, Punkt 2 unten), hat kein
`flow.failed` und wird nicht gezählt; `failed` ist also eine untere Grenze. Ein `session.ended` von
vor #145 hat kein Feld `failed`; es besteht die Prüfung und geht unverändert in den Export, und
nichts liest das fehlende Feld als `0`.

Der HMAC-Schlüssel liegt unter `$XDG_DATA_HOME/humanitl/keys/audit.key` (`0600` in einem
Verzeichnis mit `0700`, mit `AUDIT_005` verweigert, wenn andere ihn lesen können oder er einem
anderen Nutzer gehört). **Verankerung des Kopfes:** alle `audit.anchor_every` Einträge (Vorgabe
100) und wenn der Hintergrunddienst anhält, steht ein Anker in der Datei **und** derselbe in der Tabelle
`audit_anchors` von `humanitl.db`. Wer nur die Datei ändert, scheitert an der Datenbank; wer
beides ändert, braucht zusätzlich den Schlüssel. Beide Orte liegen auf demselben Rechner. Endet
`audit.jsonl` beim Start vor einem Anker aus `audit_anchors`, startet der Hintergrunddienst trotzdem, meldet
`AUDIT_007` und setzt das Protokoll hinter dem letzten Anker mit `audit.resumed` fort; `verify` meldet
die Lücke weiterhin. Passt das Ende selbst nicht (ein letzter Eintrag, der nicht zu Hash oder
Schlüssel passt), hängt der Hintergrunddienst nichts an (`AUDIT_001`).

### Was das Protokoll beweist

Es beweist, dass seit dem Setzen des letzten Ankers kein Eintrag bis zu diesem Anker geändert,
entfernt oder umsortiert wurde, ohne dass `verify` es meldet, solange der Angreifer den
HMAC-Schlüssel nicht hat.

Es beweist **nicht**:

1. dass der Hintergrunddienst ehrlich geschrieben hat. Ein manipulierter Hintergrunddienst protokolliert, was er will;
2. dass keine Ereignisse fehlen, die nie geschrieben wurden. Ein hart beendeter Hintergrunddienst kann eine
   halbe letzte Zeile schreiben; der nächste Start legt sie beiseite (`AUDIT_002`). Auch
   Flow-Ereignisse, die der Audit-Sink verliert, weil er hinter den Rundfunk der Ereignisse
   zurückfiel, stehen nicht im Log; ungefähr dort, wo sie fehlen, hält das Protokoll einen Record
   `audit.events_dropped` mit ihrer Zahl, sodass die Lücke selbst signiert ist (HUM-564,
   `docs/THREAT-MODEL.md` K-38);
3. dass die letzten bis zu `anchor_every` Einträge nach dem letzten Anker nicht abgeschnitten
   wurden. Ein Schnitt genau an einem Anker hinterlässt ein gültiges, kürzeres Protokoll; `verify` warnt
   nur vor unverankerten Einträgen dahinter (`UnanchoredTail`). Ein Hintergrunddienst, der geordnet anhält,
   verankert seinen letzten Eintrag;
4. irgendetwas gegenüber einem Angreifer, der den Schlüssel hat. Ein Prozess, der als **derselbe
   Nutzer** läuft, hat Schlüssel, Datei und Datenbank und kann Verkettung und Anker neu aufbauen.

Stärkere Garantien brauchen eine externe Verankerung (nach dem MVP).

**Aufbewahrung: löschen, nie in der Mitte umschreiben (HUM-157, HUM-194).** `audit.retention_days`
und `audit.max_bytes` stehen standardmäßig auf `0`, und dann behält das Protokoll jeden Eintrag. Ist
einer der beiden gesetzt, löscht ein täglicher Durchgang Einträge am **Anfang** des Protokolls, die
ältesten zuerst, nachdem er das ganze Protokoll verifiziert hat (**ein Protokoll, dessen Verkettung
nicht hält, wird nicht gekürzt**, `AUDIT_001`), hängt einen versiegelten Eintrag `audit.pruned` an, der Nummer und Hash
des letzten gelöschten Eintrags nennt, gefolgt von einem Anker, und schreibt die Datei neu.
`audit_anchors` wird nie gekürzt. `verify` akzeptiert einen anderen Anfang als 1 nur, wenn ein
`audit.pruned` genau diesen Schnitt nennt; sonst ist es ein `SeqGap`. Was in gelöschten Einträgen
stand, beweist das Protokoll nicht mehr; ein Export ist die einzige Kopie. Mit einer Byte-Grenze
entscheidet die **Menge** der Einträge, wie lange ein Eintrag bleibt, sodass ein Agent mit vielen
Anfragen frühere Einträge schneller hinausdrängen kann, aber nie unbemerkt.

**Ausfall der Aufzeichnung (HUM-250).** Kann der Recorder seine Datenbank nicht öffnen oder
beschreiben (Platte voll, gesperrt, schreibgeschützt), bekommt jeder Client `RECORDER_001` oder
`RECORDER_003` einmal pro Ursache, ein Client, der sich während des Ausfalls verbindet, bekommt sie
zuerst, und das Fenster markiert jede Karte, die nicht aufgezeichnet wird, und lässt die erste
Freigabe der Session auf eine Bestätigung warten. Der Verkehr wird durch den Ausfall nicht
gestoppt; die Aussage „beides wird aufgezeichnet" ist dann sichtbar falsch, nicht still falsch.
`RECORDER_005` beendet den Ausfall.

*Prüfung.* `humanitl audit verify` fragt den Hintergrunddienst, der mit Schlüssel und Ankern verifiziert
(HUM-156); die Kommandozeile und der Audit-Bildschirm sehen dasselbe Protokoll mit derselben Stärke
und demselben Kopf-Hash. Ohne Hintergrunddienst prüft `humanitl audit verify --file` Verkettung und kanonische Form
**ohne Schlüssel und Anker** und sagt das (`no HMAC key (file mode)`, `no anchors (file mode)`).
`humanitl audit export` prüft nichts; es kopiert oder formatiert, sodass sich auch ein gebrochenes
Log als Beleg übergeben lässt (HUM-214). ESC-5 führt `audit_delete_is_detected` und
`audit_truncate_is_detected` gegen einen echten Hintergrunddienst aus; Grenze 3 steht als eigener Test
(`truncate_above_last_anchor_not_detected_documented`).

## 9. Was wir in der CI prüfen

Die Garantien in diesem Dokument lassen sich prüfen, nicht nur lesen. Drei Wege, nachzusehen,
vom schnellsten zum gründlichsten:

**1. Die genaue Kommandozeile.** Die vollständige Isolationsrichtlinie ist ein einziger
bwrap-Aufruf. Er wird im Fenster gezeigt (Sandbox, Isolation, „Genauen Befehl anzeigen") und auf
der Kommandozeile:

```sh
humanitl sandbox argv
```

Wer wissen will, was gebunden wird, liest die Argumente `--bind` und `--ro-bind`; wer wissen will,
was nicht gebunden wird, sucht vergeblich nach `/run/user`, `.ssh` und `docker.sock`.

**2. Die Prüfungen.**

```sh
humanitl sandbox check           # three checks, evidence from a running sandbox
humanitl sandbox check --json    # the same, machine-readable
```

Die Prüfungen lesen `/sys/class/net` und `/proc/net/dev`, durchlaufen das Dateisystem **in** der
Sandbox nach Sockets und lesen die Zeile `Seccomp:` aus einem Kindprozess, der den Filter trägt. Schlägt eine Prüfung fehl, wird die Session gestoppt,
und ihr Zustand ist `failed`; ein „trotzdem starten" gibt es nicht.

**3. Die Escape-Tests** ([`tests/escape/`](../tests/escape/)). Sie laufen im CI-Job
`escape-tests` auf jedem Issue-Branch und auf `main` und lokal mit `make escape`. Dieselben
Suiten laufen gegen die Stufe „Eigener Kernel" im CI-Job `escape-tests-qemu` (HUM-445,
`HUMANITL_ESCAPE_BACKEND=qemu`), mit Root im Gast und neben den KVM-Tests des CI-Jobs
`kvm-tests`; ein Backend ist erst zulässig, wenn jede Probe gegen es grün ist, und ein Testlauf, der das
Backend nicht starten kann, ist ein Fehler, nie ein Erfolg oder ein Überspringen:

| ID | Datei | Was er zeigt |
|---|---|---|
| ESC-1 | [`esc-1-sockets.sh`](../tests/escape/esc-1-sockets.sh) | Socket-Familien und -Typen, `io_uring`, x32, Interfaces, Routing, Capabilities, `Seccomp: 2` für jeden Prozess, PID 1, gemeldete Verweigerungen |
| ESC-2 | [`esc-2-mounts.sh`](../tests/escape/esc-2-mounts.sh) | Mount-Fläche, genau ein Socket, kein `/proc` des Rechners, Hostname, der Shim als PID 1 mit `Seccomp: 2`, kein Socket eines Hilfsprozesses |
| ESC-3 | [`esc-3-egress.sh`](../tests/escape/esc-3-egress.sh) | kein Egress ohne den Proxy; durch den Proxy landet jede Anfrage, über die keine Regel entscheidet, in der Warteschlange (`allow`-Regeln und die LLM-Durchleitung überspringen sie); kein DNS vor der Entscheidung, auf dem Host am Log eines aufzeichnenden Nameservers bewiesen |
| ESC-4 | [`esc-4-rules.sh`](../tests/escape/esc-4-rules.sh) | die Regeltabelle einschließlich Homograph, IP-Literal, WebSocket und Body-Grenze |
| ESC-5 | [`esc-5-filesystem.sh`](../tests/escape/esc-5-filesystem.sh) | Markierung von Symlinks, verdeckte Pfade, OSC 52, Manipulation des Audits, eine Session mit Arbeitskopie, die nie ins Projekt schreibt (HUM-350) |

Neben den Escape-Tests führt die CI die Konformitätsmatrix echter Clients durch den Proxy aus
(`daemon/crates/proxy/tests/conformance.rs`), den Lasttest für Gegendruck (1000 Flows in 10 s),
die Prüfung, dass der Shim statisch und kleiner als 2 MB ist, und das nächtliche Fuzzing.

## 10. Eine Schwachstelle melden

Bitte melde ein Sicherheitsproblem **nicht** als öffentliches Issue.

Kontakt: siehe GitHub Security Advisories für dieses Repository (private Meldung von
Schwachstellen).

Meldeformular: <https://github.com/nurkert/Humanitl/security/advisories/new>

- **Was hilft:** die betroffene Version, das Sandbox-Profil (`humanitl sandbox argv`), eine
  minimale Reproduktion und, wenn möglich, die Beobachtung als Probe für einen Escape-Test im Stil
  von `tests/escape/`.
- **Antwort:** Eingangsbestätigung innerhalb von 72 Stunden, Bewertung innerhalb von sieben Tagen.
- **Veröffentlichung:** koordinierte Veröffentlichung nach 90 Tagen oder sobald eine Behebung
  verfügbar ist, je nachdem, was zuerst eintritt. Willst du früher veröffentlichen, sag das bitte
  in der Meldung.
- **Keine Bug-Bounty.** Das ist ein Projekt mit einem einzigen Maintainer unter GPL-3.0. Eine
  Nennung im Änderungsprotokoll unten gibt es gern, mit Namen; Geld nicht.

## 11. Änderungsprotokoll sicherheitsrelevanter Änderungen

Jede sicherheitsrelevante Änderung am Shim, an der Erlaubnisliste der Mounts, am seccomp-Filter, an
der Durchleitung oder am manipulationserkennbaren Protokoll bekommt hier eine Zeile und in der Änderungshistorie von
[`THREAT-MODEL.md`](THREAT-MODEL.md#change-history).

| Version | Änderung |
|---|---|
| 0.1.0 | Erste Veröffentlichung. |
| 0.1.0 | Mehrere gespeicherte Modellserver mit je einem Eintrag im Schlüsselbund; nur der aktive Origin bekommt einen Schlüssel und die Durchleitung (HUM-289). |
| 0.1.0 | Der erste Prozess der Session nimmt das Pseudo-Terminal des Hintergrunddienstes als steuerndes Terminal; `--new-session` bleibt. Der Befehl eines Aufrufers bekommt den Beitrag des Adapters und den eingerichteten Agenten im `PATH`, nie einen eigenen Bind (HUM-280). |
| 0.1.0 | OpenCode fragt nicht mehr vor `webfetch` und `bash`; der Proxy ist die eine Stelle, die fragt. Sein `bash` wartet so lange wie eine Anfrage, die auf eine Entscheidung wartet (HUM-308). |
| 0.1.x | Weitere Shells neben dem Agenten: Der Hintergrunddienst bittet PID 1 über ein unbenanntes `SOCK_SEQPACKET`-Paar, das nur er und PID 1 halten; der Shim forkt die Shell von innen mit dem Filter des Agenten darüber, bewiesen durch ein verweigertes `AF_UNIX`; höchstens vier, sie enden mit ihrem Prozess oder der Sandbox (HUM-299). |
| 0.1.x | Der Strom-Modus der Terminals: Der Shim öffnet die Pseudo-Terminals des Agenten und jeder weiteren Shell, und der Hintergrunddienst spricht mit ihnen über einen Strom-Socket in Rahmen mit festen Höchstlängen; übergroße Rahmen, unbekannte Arten und unbekannte Kennungen werden verworfen; der Strom trägt kein Byte für den Proxy, der Filter des Agenten verweigert `AF_VSOCK` und `AF_UNIX`, und das Ende des Stroms beendet die Sandbox (HUM-443). |
| 0.1.x | pi lädt die mit `npm install -g` installierte Erweiterung `pi-web-access` (`agent.pi.web_access`, Vorgabe `auto`, für Profile im Repository gesperrt); ihre Anfragen gehen wie jede andere durch den Proxy (HUM-309). |
| 0.1.x | Der Shim nimmt eine Lebensleine (`--lifeline-fd`, das Leseende einer Pipe, die nur der Hintergrunddienst beschreibt; `POLLHUP` beendet die Sandbox wie bei `SIGTERM`) und die Umgebung des Agenten als versiegelten memfd (`--env-fd`, nie in `argv`); der Agent erbt keinen von beiden (HUM-430, [Abschnitt 4](#the-lifeline-and-the-environment-through-descriptors-hum-430)). |
| 0.1.x | macOS: Seatbelt als Sandbox-Backend, ein erzeugtes SBPL-Profil pro Session, die drei Garantien neu formuliert und vom Shim gemessen; der Hintergrunddienst als launchd-Agent; Socket und Token unter `~/Library/Application Support/Humanitl/run` (HUM-323, HUM-327, [Abschnitt 12](#12-macos-seatbelt-instead-of-bubblewrap)). |
| 0.1.x | Linux: Podman als zweites Sandbox-Backend, gemeinsame Stufe (rootless, Laufzeit `crun`), nicht zugelassen: Jeder Start lehnt es bis HUM-448 mit `SANDBOX_048` ab; nur die Escape-Suite und die Tests starten es. Jede Konfigurationsquelle, die der Hintergrunddienst nicht schreibt, ist abgeschnitten, die Umgebung geht nur durch den versiegelten memfd, der Container endet über die Engine und die Lebensleine (HUM-433, [Abschnitt 13](#13-linux-podman-removed), K-27). |
| 0.1.x | Die Escape-Suite läuft gegen jedes Backend; der CI-Job `escape-tests-podman` führt sie über `escape-launch --backend podman` gegen Podman aus, mit einer feindlichen Engine-Konfiguration, die auf dem Runner gepflanzt ist (HUM-435, [Abschnitt 9](#9-what-we-verify-in-ci), K-27). |
| 0.1.x | Linux, Podman: ein Abbild als Wurzel der Sandbox, mit Digest festgelegt und vor jedem Start geprüft (`SANDBOX_043`), von keinem Start gezogen; `humanitl sandbox image pull` zieht auf Wunsch, direkt und nicht durch den Proxy, und sagt das vorher; Projekt, Tür, CA, Shim und Dateien der Session kommen vom Host, und ESC-2 prüft die CA nach Gerät und Inode (HUM-439, [Abschnitt 13](#13-linux-podman-removed), K-28). |
| 0.1.x | Linux: Podman in der gemeinsamen Stufe (`podman/crun`) zugelassen, nachdem `escape-tests-podman` auf `main` grün war; ein Mensch wählt es mit `sandbox.backend = "podman"` oder `--backend podman`, `auto` bleibt bubblewrap, und die Stufe „Eigener Kernel" (Backend `qemu`, ADR-0021) lehnt jeder Start bis HUM-449 mit `SANDBOX_048` ab (HUM-448, [Abschnitt 13](#13-linux-podman-removed), K-27). |
| 0.1.x | Linux: die Stufe „Eigener Kernel" (Backend `qemu`, ADR-0021) zugelassen, nachdem `kvm-tests` und `escape-tests-qemu` auf `main` mit der Sandbox mit Arbeitskopie im Gast (HUM-446) und den Proben mit Root im Gast (HUM-445) grün waren, in zehn CI-Durchgängen hintereinander, in denen beide Jobs liefen (43624997550, 43630993303, 43638237420, 43641769840, 43646599744, 43648968241, 43656202366, 43661904978, 43669712307 und 43673927540); ein Mensch wählt sie mit `sandbox.backend = "qemu"` oder `--backend qemu`, `auto` bleibt bubblewrap, und eine fehlende Voraussetzung lehnt den Start mit `SANDBOX_045` ab (HUM-449, [Abschnitt 14](#14-linux-qemu-micro-vm-stufe-eigener-kernel), K-30 bis K-34). |
| 0.1.x | Isoliert installierte Agenten (`agents.source`, ohne Opt-in aus): der aufgelöste Versionsordner eines isoliert installierten Agenten nur lesbar unter `/run/humanitl/agent/`, jeder Eintrag vor dem Einhängen geprüft; seine Konfiguration als schreibbare Arbeitskopie, die mit der Session gelöscht wird; ein Wächter im Plan jedes Backends lehnt ein Programm des Hosts eines isoliert installierten Agenten ab (`AGENT_017`); Host-Installationen von isoliert installierten Agenten maskiert (unter Linux leere, nur lesbare Einhängungen nur für bestehende Orte, unter Seatbelt Verbotsregeln `file-read*` und `process-exec`); eine Sperre der Firma darf nur `depot` nennen (`AGENT_010`) (HUM-518). |
| 0.1.x | Aufräumen und Vergessen nur über einen Plan, den der Hintergrunddienst auflistet und ein Mensch bestätigt; sein Digest bindet Identität und Fassung jedes Eintrags und wird in der löschenden Transaktion erneut geprüft (`SANDBOX_054`); nie der Projektordner, das manipulationserkennbare Protokoll oder die laufende Session (HUM-533, [Abschnitt 5.2](#aufräumen-und-vergessen-hum-533), K-37). |
| 0.1.x | Die Projekteinstellungen: eine Ebene der Konfiguration je Projekt, die der Hintergrunddienst auf dem Host in seinem Register hält, nur über `Projects.save_choice` geschrieben, nie aus dem Projektordner gelesen; eine feste Erlaubnisliste von Schlüsseln, die Untergrenze der Isolation steigt nur, Sperren der Firma gewinnen, sonst `CONFIG_024`; ein Start ohne Projektordner wird mit `SANDBOX_053` abgelehnt, statt das aktuelle Verzeichnis des Hintergrunddienstes zu nehmen (HUM-532, [Abschnitt 5.2](#die-projekteinstellungen-hum-532), K-37). |
| 0.1.x | Eine Regel der `rules.yaml`, die sich nicht lesen lässt, kostet nur sich selbst statt aller Regeln der Datei; an ihrem Platz steht die Regel selbst (Aktion und Bedingung lesbar) oder `ask` für ihren Host oder für jeden Host und jede Adresse, nie nichts, außer bei einem `allow`; der Eintrag wird an seinem Platz zurückgeschrieben, und eine Datei, die sich als Ganzes nicht lesen lässt, wird nie überschrieben (HUM-561, [Abschnitt 7](#7-die-regel-engine)). |
| 0.1.x | Die Zugangsdateien isoliert installierter Agenten wahlweise verschlüsselt auf der Platte (`agents.encrypt_credentials`, Vorgabe aus, im Profil im Repository gesperrt): ChaCha20-Poly1305 aus `ring` mit einer frischen zufälligen Nonce je Schreiben, der Schlüssel nur im Schlüsselbund des Systems und nie in einer Datei neben den Daten, ohne Schlüsselbund, der antwortet, wird die Einstellung abgelehnt (`AGENT_020`); das Umschalten wandelt jede Datei atomar unter den Sperren der isolierten Installationen um, alles oder nichts; der Hintergrunddienst entschlüsselt trotzdem für jede Session (HUM-523, [Abschnitt 5.7](#57-die-zugangsdatei-eines-isoliert-installierten-agenten), K-36). |
| 0.1.x | Ein überlappender Fund entfernt nie einen durch Prüfsumme bestätigten Fund; ein eigener Begriff (`findings.user_terms`) oder ein bekanntes Secret über denselben Bytes steht neben ihm, so dass die harte Sperre (`hold.hard_block_checksum_secrets`) ihn immer sieht (#96, [Abschnitt 7](#7-die-regel-engine)). |
| 0.1.x | OpenCode installiert sich aus seinem GitHub-Release isoliert, geprüft gegen den SHA-256, den GitHub für ein unveränderliches Release nennt; ein Release, das nicht unveränderlich ist, wird abgelehnt. Der Anker ist der Digest von GitHub, keine Signatur und keine Liste des Anbieters (ADR-0023, Nachtrag 2026-11-27, #110, [Isoliert installierte Agenten](#isoliert-installierte-agenten-hum-518-adr-0023)). Seine Anmeldungen (`auth.json`) liegen in seinem Datenverzeichnis, also ist die Kopie der isolierten Installation sein `XDG_DATA_HOME` und die Zugangsdatei `opencode/auth.json`; der Wächter liest sie über jedes Verzeichnis auf dem Weg mit `O_NOFOLLOW`. Ihr Format ist eine Zuordnung von Providern, jeder ein Eintrag der Art `oauth`, `api` oder `wellknown` mit genau den Schlüsseln dieser Art; nur der Anmeldelauf `humanitl agents login opencode` speichert die erste Datei oder fügt einen Provider hinzu, und die Rückschrift einer Session muss genau die gespeicherten Provider enthalten (sonst `AGENT_012`). |
| 0.1.x | Die Sperre der Cloud-Inferenz `llm.cloud = "block"`: Ein Start, dessen Inferenz diesen Rechner oder das eigene Netz verließe, wird mit `LLM_014` abgelehnt, gleich was bestätigt ist; keine Durchreiche zu einem Host, der nicht lokal ist; kein Modellserver außerhalb lässt sich anlegen oder wählen; es gilt der strengste Wert aller Ebenen, so dass kein Projekt, Profil und keine Session ein `block` einer anderen Ebene ausschaltet (GitHub #113, [Abschnitt 5.1](#sperre-der-cloud-inferenz-github-113), K-02). |
| 0.1.x | Keine Anfrage geht von sich aus hinaus: Die Update-Prüfung (`update.check`) ist als Vorgabe aus, ein ausdrückliches `true` in der `config.toml` bleibt, eine unlesbare Konfiguration zählt als aus; jede Anfrage, die Humanitl stellt, ohne dass ein Mensch darum bittet, steht mit ihrem Schalter unter „Anfragen, die Humanitl von sich aus stellt", und ein End-to-End-Test lässt einen frischen Hintergrunddienst gegen einen aufzeichnenden Namensdienst laufen (GitHub #204). |
| 0.1.x | Die Einrichtung spricht einen gespeicherten Modellserver nur mit `llm.check_on_setup` von selbst an, als Vorgabe aus; sonst auf einen Klick. Der End-to-End-Test eines frischen Hintergrunddienstes sieht jede Verbindung, nicht nur Namensauflösungen: Er lässt den Dienst in einem Netz-Namensraum laufen, in dem es nur Loopback gibt, zählt jedes Paket an eine Adresse außerhalb und wartet, bis jeder eigene Zeitgeber des Dienstes einen vollen Durchlauf gemacht hat (GitHub #206). |
| 0.1.x | Ein Schlüssel je Agent (`agents.<id>.api_key_ref`, GitHub #199): Eine Session eines Agenten, der mit seinem eigenen Anbieter spricht, bekommt seinen eigenen Schlüssel vor `llm.api_key_ref`, und der Modellserver fällt für diese Session weg, sodass der Schlüssel nur an diesen Anbieter geht; gesetzt nur über `LlmKey` (stdin, nie `argv`), in `config.toml` nur als Verweis, nie in einer Antwort, einem Log oder der Session eines anderen Agenten. `agent.pi.web_access` heißt jetzt `agents.pi.options.web_access`, der alte Name wird weiter gelesen, beide für Profile im Repository gesperrt. |
| nach 0.9.0 | Linux: Die Isolationsstufe mit Podman ist entfernt (ADR-0031). Eine gespeicherte Wahl lädt, startet nie und wird nie zu einer anderen Stufe (`SANDBOX_057`); `sandbox.min_isolation` behält seine Bedeutung; bubblewrap und „Eigener Kernel" sind unverändert (GitHub #297, [Abschnitt 13](#13-linux-podman-removed)). |
| 0.1.x | Die beiden Verbindungsprüfungen von Claude Code vor seiner Anmeldung gehen ohne Halt hinaus, je ein genaues `GET` ohne Query, nur in einer Session zur Anthropic-API selbst; als mitgelieferte Regeln stehen sie hinter jeder Regel des Menschen und eines Profils ([Abschnitt 5.1](#the-connection-checks-of-claude-code-360), #360). |

## 12. macOS: Seatbelt statt bubblewrap

macOS hat keinen Netzwerk-Namespace, keinen Mount-Namespace und kein seccomp. Dort ist die Sandbox
Seatbelt, die Sandbox des macOS-Kernels: Der Hintergrunddienst schreibt pro Session ein SBPL-Profil und
startet den Shim unter `/usr/bin/sandbox-exec -f <profile>`. Der Kernel hält den Shim und jeden
Prozess, den er startet, an dieses Profil; kein Kindprozess kann es ablegen. Die Entscheidung und
die Alternativen, darunter eine Linux-VM mit dem bwrap-Backend darin (HUM-328), stehen in
[ADR-0019](adr/0019-seatbelt-on-macos.md).

### Die drei Garantien unter macOS

| # | Unter Linux | Unter macOS | Vom Shim gemessen als |
|---|---|---|---|
| 1 | Kein Netzwerk-Interface | **Kein Weg nach draußen.** Die Interfaces existieren, aber jedes `connect`, `bind` und `sendto` außer den dreien unten endet mit `EPERM`; es gibt keine Namensauflösung. | eine TCP-Verbindung zu einer öffentlichen IPv4- und IPv6-Adresse und ein UDP-Datagramm, alle verweigert (`no_interfaces`) |
| 2 | Genau eine Tür | **Genau eine Tür.** Erlaubt sind der Proxy-Socket des Hintergrunddienstes, der Loopback-Port der Session, über den der Shim zu ihm weiterleitet, und ein zweiter, zufälliger Port der Session für den eigenen lokalen Server des Agenten (HUM-365). | die Tür antwortet, `/var/run/syslog` und ein fremder Loopback-Port nicht (`single_socket`, `bridge_listening`) |
| 3 | seccomp | **Der Kernel hält den Prozess an das Profil.** Routing-, System- und Treiber-Sockets werden bei `socket(2)` verweigert; unprivilegiertes ICMP hat keine entfernte Adresse, die das Profil erlaubt. | `sandbox_check(getpid())` meldet den Prozess als in der Sandbox; `AF_ROUTE`, `AF_SYSTEM`, `AF_NDRV` und `AF_INET SOCK_RAW` enden mit `EPERM` (`seccomp_applied`, `families`). Der Raw-Socket wird jedem unprivilegierten Prozess ohnehin verweigert; er bleibt als Boden in der Liste. |

Die Namen der Prüfungen sind die von Linux, sodass die Isolationsanzeige und
`humanitl sandbox check` denselben Bericht lesen; die Spalte mit den Belegen sagt, was auf welchem
System gemessen wurde.

### Das Profil

Das Profil wird von `SeatbeltPolicy::render` in `daemon/crates/sandbox/src/seatbelt.rs` erzeugt und
liegt, für den Agenten schreibgeschützt, als `sandbox.sb` im Session-Verzeichnis. Es verweigert
standardmäßig. In SBPL gewinnt die letzte passende Regel, deshalb kommen die Verweigerungen der
Masken zuletzt.

- **Lesen:** das ganze System außer `/Users`, `/Volumes`, `/private/var/folders`,
  `/private/tmp` und `/private/var/tmp`; von diesen nur das Projekt, das Session-Verzeichnis, die zusätzlichen Ordner des
  Profils und einzelne Dateien: der Shim und das Programm des Agenten, das der Start aufgelöst hat.
  Die Ordner darüber dürfen nach Namen aufgelistet (`file-read-metadata`), nicht gelesen werden.
- **Schreiben:** das Projekt (wenn es `rw` eingehängt ist), das eigene `home` und `tmp` der
  Session, die zusätzlichen beschreibbaren Ordner, `/dev/null` und das Terminal der Session. Nie
  das Session-Verzeichnis selbst: Dort liegt das Profil weiterer Shells.
- **Netzwerk:** ausgehend nur zum Proxy-Socket und zu `localhost:<port>` der Session; Binden und
  eingehend nur auf diesem Port.
- **Masken:** Die `masked_files` und die `tmpfs`-Pfade unter `/work`, die im Projekt existieren,
  sind weder lesbar noch beschreibbar, und die Ordner zwischen dem Projekt und einer Maske dürfen
  nicht umbenannt oder entfernt werden, sodass `mv .git .gitx` die Maske von `.git/hooks` nicht
  aufheben kann. Eine Maske, deren Pfad nicht existiert, wird wie unter Linux als ungeschützt
  gemeldet.
- **Terminals:** Andere Terminals des Nutzers (`/dev/ttys*`) können weder gelesen noch beschrieben
  werden. Der Agent behält das Terminal, das er geerbt hat, erreicht es als `/dev/tty` und darf
  neue Pseudo-Terminals anlegen; deren Follower-Seite trägt die Erweiterung
  `com.apple.sandbox.pty`, die nur sie bekommt.
- **Dienste:** nur die Mach-Dienste, die gewöhnliche Werkzeuge für Nutzerdaten, Benachrichtigungen,
  Logging und Einstellungen brauchen. Nicht erreichbar: `mDNSResponder` (DNS), `trustd`,
  `securityd` (also kein Keychain), die Zwischenablage (Pasteboard) und launchd.

Ohne Mounts werden die Sandbox-Pfade eines Profils abgebildet: `/work` ist das Projekt selbst,
`/home/agent`, `/tmp`, `/etc/humanitl` und `/run/humanitl` liegen im Session-Verzeichnis unter dem
Laufzeitverzeichnis. Die Abbildung gilt für die Umgebung, den Befehl und den Text der
Adapter-Dateien, sodass der Agent seine Konfiguration dort findet, wo der Adapter sie abgelegt hat.
In ein laufendes Programm reicht sie nicht hinein: Ein `/tmp`, das ein Programm fest verdrahtet oder
ein Werkzeugaufruf des Agenten zusammensetzt, ist das echte `/private/tmp`, und Lesen oder Schreiben
dort endet mit `EPERM`. Temporäre Dateien gehören nach `$TMPDIR`, dem `tmp` der Session. Das echte
`/tmp` wird nie geöffnet, denn es teilt sich alle Programme des Rechners.

### Was anders ist, und was daraus folgt

Das sind die Punkte, an denen macOS weniger bietet als Linux. Jeder ist ein Kanal in
[`THREAT-MODEL.md`](THREAT-MODEL.md) mit seiner Folge.

0. **Die Dateien einer Session liegen auf der Platte** (HUM-368). Unter Linux sind sie memfds. Unter
   macOS liegen sie im Session-Verzeichnis, `0700` unter `~/Library/Application Support/Humanitl/run/sessions`,
   auch der Zugangsschlüssel des Modells, und das Verzeichnis verschwindet mit dem Ende der Sandbox.
   Nach einem Absturz des Hintergrunddienstes bleibt es, bis ein späterer Plan es wegräumt, höchstens sieben Tage,
   und ein Backup während einer Session kann es enthalten.
0. **Ein Projekt kann OpenCode nicht konfigurieren** (HUM-371). Das verwaltete
   Konfigurationsverzeichnis von OpenCode liegt unter macOS außerhalb jeder Session, also schaltet der
   Adapter die Konfiguration des Projekts mit `OPENCODE_DISABLE_PROJECT_CONFIG` ab. Eine
   `opencode.json` im Projekt wirkt dort in der Sandbox nicht, ebenso wenig sein
   `.opencode`-Verzeichnis oder seine `AGENTS.md`; unter Linux zählen sie, unter der verwalteten Datei.
1. **Loopback wird mit dem Rechner geteilt** (K-19). Die Tür lauscht auf einem Loopback-Port, den
   jeder lokale Prozess jedes Kontos erreichen kann. Ein solcher Prozess erreicht nur den Proxy,
   aber mit den Regeln der Session: Was eine `allow`-Regel oder die LLM-Durchleitung durchlässt,
   geht hinaus, ohne auf eine Entscheidung zu warten, alles andere landet in deiner Warteschlange. Der Agent wiederum
   erreicht keinen anderen Loopback-Port als die Tür und den einen zufälligen Port der Session für
   seinen eigenen Server (HUM-365), kann also nicht mit Datenbanken oder anderen Diensten
   des Rechners sprechen.
2. **Es gibt keinen PID-Namespace** (K-20). Der Befehl läuft in einer eigenen Session; an ihrem
   Ende und drei Sekunden nach einem Stopp beendet der Shim die Prozesse dieser Session, in
   Durchgängen, die sich wiederholen, bis einer niemanden mehr findet (höchstens zehn). Das ist
   nach bestem Bemühen, kein Namespace: Ein Prozess, der eine weitere Session startet, überlebt
   die Sandbox, und ebenso einer, der schneller forkt, als zehn Durchgänge brauchen. Ein solcher
   Prozess bleibt unter dem Profil, das ihm den Proxy-Socket des Hintergrunddienstes direkt erlaubt: Solange
   der Hintergrunddienst läuft, kann er weiter Anfragen schicken, die Durchleitung und `allow`-Regeln gelten,
   und alles andere wartet nach dem Ende der Session in der Warteschlange auf eine Entscheidung.
   Unter Linux beendet der PID-Namespace jeden Prozess, und seccomp verweigert `AF_UNIX`. Den
   Proxy-Socket auf den Shim der laufenden Session zu beschränken, ist HUM-331. Bis dahin starte
   nach einer Session unter macOS, der du nicht traust, den Hintergrunddienst neu (`humanitl daemon restart`).
3. **Eine Sperrliste statt einer Erlaubnisliste fürs Lesen** (K-21). Unter Linux sieht die Sandbox
   `/usr`, `/etc/ssl` und ein paar Dateien, mit einer erzeugten `passwd` und `hosts`. Unter macOS
   liest sie alles außerhalb von `/Users`, `/Volumes`, `/private/var/folders`, `/private/tmp` und
   `/private/var/tmp`,
   darunter ganz `/etc`, `/Library`, `/Applications`, `/opt/homebrew` und `/usr/local/etc`. Eine
   Zugangsangabe in einer Konfigurationsdatei dort (einer Datenbank oder eines Homebrew-Dienstes)
   kann der Agent lesen, und er könnte sie an die LLM-Durchleitung schicken, ohne dass sie auf eine Entscheidung wartet. Bewahre
   Secrets in deinem Home-Verzeichnis auf. Das Profil nennt außerdem Pfade: Das
   Projektordner wird vor dem Start aufgelöst und geprüft, aber nicht wie unter Linux über
   einen Deskriptor festgehalten (HUM-263).
4. **Seatbelt ist veraltet und nur durch Beispiele dokumentiert** (K-22). Die Escape-Suite für
   macOS läuft im CI-Job `macos` bei jedem Commit und gegen die Programme in jedem Release, auf dem
   macOS der `macos-15`-Runner von GitHub; während der Entwicklung lief sie außerdem unter
   macOS 27. Andere Versionen sind nicht getestet. Auf jeder Version misst der Shim die drei
   Garantien bei jedem Start, und eine rote Zeile hält die Session wie unter Linux an (K-15),
   sodass ein macOS, das nicht mehr verweigert, was das Profil verbietet, eine rote
   Isolationsprüfung zeigt statt eines laufenden Agenten.
5. **Seitenkanäle innerhalb des Rechners, die keinen neuen Weg nach draußen tragen** (K-23):
   POSIX-Semaphoren und Shared Memory, das Systemlog. Keiner davon verlässt den Rechner.

Zwei weitere Unterschiede sind keine Kanäle; sie ändern, was ein Programm drinnen sieht, und die
Einweisung nennt beide:

- **Masken antworten mit `EPERM`.** Unter Linux ist eine maskierte Datei leer, unter macOS scheitert
  das Öffnen, `cat .git/config` wird also verweigert. `git` funktioniert im Projekt trotzdem: Der
  Agent nutzt das `git` der Session, das im `PATH` vorn steht, während `.git/config` maskiert bleibt
  (HUM-366). Das Profil wird dafür nicht geöffnet.
- **Keine verschachtelte Sandbox, eine echte Identität.** `sandbox-exec` in der Sandbox scheitert,
  ein Werkzeug mit eigener Sandbox kann sie also nicht aufbauen. `whoami` und `hostname` zeigen das
  echte Konto und die echte Maschine; ein erzeugtes `passwd` oder `hosts` gibt es nicht.

### Was wir für macOS prüfen

`tests/escape/macos/run.sh` startet einen Hintergrunddienst in einem leeren Home und führt
`humanitl sandbox check` aus, dessen Shim-Zeilen `EPERM` für die in der Tabelle oben aufgeführten
Proben zusichern. Dann versucht es aus einer echten Sandbox heraus jeden Weg nach draußen, den das
Profil verweigern muss, und zählt eine Probe als verweigert, wenn der Befehl fehlschlägt (die
Zeilen des Shims sind die, die die errno nennen): direktes TCP und TLS,
DNS, UDP, IPv6, Raw- und Routing-Sockets, `syslog` und `mDNSResponder`, einen anderen
Loopback-Port, das Lesen des Home-Verzeichnisses, von `/Users`, `/private/var/tmp`, der verdeckten `.env` und von
`.git/config`, das Schreiben von `.git/hooks`, `/private/tmp`, dem echten `/tmp` und `/Library`, ein
verschachteltes `sandbox-exec`, das Umschreiben oder Entfernen des
Profils, das Schreiben der Adapter-Dateien, das Umbenennen von `.git`, das Öffnen eines anderen
Terminals. Es prüft, dass ein Hintergrundprozess mit der Sandbox endet, dass der Agent weiterhin
ein Pseudo-Terminal anlegen und nach `$TMPDIR` schreiben kann, dass `git` in einem in der Sandbox
angelegten Repository funktioniert, dass `.git/config` eines echten Repositorys verweigert bleibt,
dass die Adapter-Dateien ankommen, dass ein nur lesbares Projekt gelesen, aber nicht beschrieben
werden kann und dass eine Anfrage durch die Tür als Flow beim Hintergrunddienst ankommt
(dass der Proxy sie anhält, ist Gegenstand der Linux-Suite, ESC-4). Es läuft im CI-Job `macos` und im Release-Job `check-macos` gegen
die Binaries im Disk-Image.

| 0.1.0 | Die Sandbox mit Arbeitskopie: der Projektordner als schreibgeschützte untere Schicht eines Overlays, die obere Schicht im Arbeitsspeicher unter dem Laufzeitverzeichnis mit einer Größengrenze, `mounts.extra_rw` schreibgeschützt; Änderungen werden nur bei der Übernahme zurückgeschrieben, nie durch einen Symlink, nie als Symlink aus dem Projekt hinaus, als Gerät oder mit setuid-Bits und nie über eine Datei, die der Mensch seit dem Start geändert hat, ohne `--overwrite` (HUM-350, K-24). |
| 0.1.0 | Ein Profil im Repository, ein Profil oder eine Session (`humanitl run --llm NAME`) wählt mit `llm.server` einen der gespeicherten Modellserver; nur der gewählte Server ist die Durchleitung der Session und bekommt seinen Schlüssel; ein unbekannter Name lehnt den Start mit `CONFIG_021` ab und fällt nie auf `llm.active` zurück; Wahl und Herkunft stehen im Kopf der Sandbox und in `humanitl sandbox plan` (HUM-400, K-02). |
| 0.1.0 | Der Bereich für Änderungen in der App: Ein Konflikt wird nur überschrieben, wenn er für genau diese Änderung bestätigt wurde (`ApplyChanges.overwrite_ids`); ein Konflikt, der nach der Auswahl auftritt, stoppt die Übernahme (HUM-351, K-24). |
| 0.1.x | Cloud-Inferenz wird benannt: Liegt der Modell-Endpunkt des Agenten außerhalb dieses Rechners und seines Netzes, trägt die Kopfzeile der Session ein orangefarbenes Tag mit dem Anbieter, `humanitl run` und `go` nennen ihn bei jedem Start, `humanitl doctor` hat die Zeile `inference`, und der erste Start je Agent und Anbieter fragt einmal; die Bestätigung liegt im Datenverzeichnis des Hintergrunddienstes, nie im Projekt oder in der App; blockiert wird nichts (HUM-516, [Abschnitt 5.1](#cloud-inferenz-hum-516), K-02). |
| 0.1.x | Stufe „Eigener Kernel", Sandbox mit Arbeitskopie: Der Shim legt die Masken des Profils im Gast über das Overlay, wie bubblewrap sie über sein Overlay legt, jede in der erwarteten Mounttabelle, so dass ein Schreiben auf eine maskierte Datei scheitert und ein Schreiben in einen maskierten Ordner die Schicht nie erreicht; der Dateisystemdienst der Schicht nimmt nur Attribute `user.overlay.*` an und beantwortet jedes andere mit `ENOTSUP` (`--xattrmap`) ([Abschnitt 14](#14-linux-qemu-micro-vm-stufe-eigener-kernel), K-34, HUM-481). |

## 13. Linux: Podman (entfernt)

Bis 0.9.0 hatte Linux eine dritte Wahl, Podman ohne Root (ADR-0020, entfernt mit
[ADR-0031](adr/0031-remove-the-podman-level.md), GitHub #297). Es teilte den Kernel des Hosts, stand
also wie bubblewrap auf der Stufe „Namensräume" und bot keine stärkere Grenze. bubblewrap und
„Eigener Kernel" ([Abschnitt 14](#14-linux-qemu-micro-vm-own-kernel)) bleiben. Die Nummer dieses
Abschnitts bleibt stehen, weil ältere Dokumente auf ihn verweisen.

**Eine gespeicherte Wahl wird nie zu einer anderen Stufe.** `sandbox.backend = "podman"` lädt weiter aus
jeder Ebene der Einstellungen, damit die App, `humanitl config` und `humanitl doctor` aufgehen und es
beheben können. Ein Start und die Vorschau eines Starts lehnen es mit `SANDBOX_057` ab, bevor etwas
entsteht, nennen beide verbliebenen Stufen und bieten einen Fix an. Das gilt für einen Wert in der
`config.toml`, einem Profil, den Projekteinstellungen, der Umgebung, der Kommandozeile und im Wunsch
einer älteren App. Neu speichern lässt sich der Wert nicht (`CONFIG_023`). Auch die
erste Einrichtung ersetzt ihn nicht: Sie endet nur mit einer Stufe, die ein Mensch gewählt hat, und
Projekteinstellungen, die die alte Stufe nennen, lassen sich nur mit einer neuen speichern. Dieselbe Ablehnung
bekommt ein Rest `sandbox.podman.runtime = "krun"`, der eine Kernel-Grenze verlangte, und
`HUMANITL_SANDBOX__PODMAN__RUNTIME`, solange keine Isolationsstufe ausdrücklich gewählt ist. `krun`
aus der Umgebung oder von der Kommandozeile verlangt die Kernel-Grenze für genau diesen Start und wird
deshalb auch neben einer gewählten Stufe mit geteiltem Kernel abgelehnt. Jeder andere
Rest unter `sandbox.podman` stellte Podman nur ein; er wird gemeldet und übergangen (`CONFIG_005`).

**Eine Untergrenze behält ihre Strenge.** `sandbox.min_isolation` nennt eine Grenze, kein Programm:
Podman erfüllte `policy` und `namespaces`, nie `kernel`. `namespaces` erfüllen wie bisher bubblewrap und
„Eigener Kernel", `kernel` nur „Eigener Kernel". Der Fix, den `SANDBOX_057` anbietet, liegt nie unter der
gespeicherten Untergrenze; erfüllt auf diesem System nichts die Untergrenze, bietet er keinen Wert an.

**Was eine frühere Version hinterlassen haben kann.** Humanitl rührt den Container-Speicher des Nutzers
nicht an. Das Changelog nennt die Befehle, die Container und Abbilder einer früheren Version auflisten
und entfernen.

## 14. Linux: QEMU-micro-VM (Stufe „Eigener Kernel")

**Zugelassen seit HUM-449.** Die Stufe „Eigener Kernel", das Backend `qemu` (ADR-0021), lässt den Agenten in
einer micro-VM mit eigenem Gastkernel laufen. Zugelassen wurde sie erst, als die KVM-Tests (der
CI-Job `kvm-tests`, `daemon/crates/sandbox/src/qemu/kvm_tests.rs`) und die Escape-Suite gegen sie
mit Root im Gast (der CI-Job `escape-tests-qemu`, HUM-445) zusammen mit der Sandbox mit Arbeitskopie im Gast
(HUM-446) auf `main` grün waren: in zehn CI-Durchgängen hintereinander auf `main`, in denen beide Jobs
liefen, nach der Regel, die bei HUM-471 in `backlog/sprint-7.md` steht (43624997550, 43630993303, 43638237420, 43641769840, 43646599744, 43648968241, 43656202366, 43661904978, 43669712307 und 43673927540). Ein Start mit `sandbox.backend = "qemu"` startet eine
Session, ob die Wahl aus `config.toml`, einem Profil des Nutzers, der Umgebung, `--backend` oder
dem Start einer Session kommt; ein Profil im Repository kann das Backend nicht wählen, nur verlangen
(`SANDBOX_036` bei jeder anderen Wahl). Sie ist das einzige
Backend, das `sandbox.min_isolation = "kernel"` erfüllt. `auto` wählt sie nie: Die Stufe „Eigener Kernel"
läuft nur, wenn ein Mensch sie wählt. Fehlt eine Voraussetzung, lehnt der Start mit `SANDBOX_045`
ab (siehe „Voraussetzungen" unten), und er fällt nie auf ein anderes Backend zurück. Dieser
Abschnitt sagt, was der Adapter (`daemon/crates/sandbox/src/qemu/`, HUM-444) tut.

### Die drei Garantien in der micro-VM

Die Garantien müssen mit Root im Gast gelten: Der Kernel des Agenten ist nicht der des Hosts, und
wer im Gast Root wird, beherrscht diesen Kernel. Die Prüfungen im Gast sind deshalb
Tiefenverteidigung; was jede Garantie trägt, liegt auf dem Host.

| # | Garantie | Wie sie auf dem Host gilt | Geprüft durch |
|---|---|---|---|
| 1 | Kein Netzwerk-Interface | die Maschine hat kein Netzgerät (`-nic none`, kein `-netdev`); die Unit der Session läuft mit `PrivateNetwork=yes`, jeder Hilfsprozess sieht nur `lo`; kein Prozess der Unit hält `/dev/net/tun`, `/dev/vhost-net` oder `/dev/vhost-vsock` | `no_interfaces` des Shims im Gast, und die Host-Prüfung: der Netz-Namensraum jedes Prozesses der Unit, die Deskriptoren jedes Prozesses, die Startzeile des laufenden Emulators |
| 2 | Genau eine Tür | ein vsock-Geräteprozess je Session (nie geteilt, HUM-442 Q9) mit einem Gerät, `--uds-path` im Laufzeitverzeichnis der Session, nie `--forward-cid`; auf dem Host genau ein Lauscher `<uds>_5000`, den der Hintergrunddienst an den Proxy-Socket der Session weiterreicht; jeder andere Port des Hosts findet keinen Lauscher; die Wurzel des Gasts ist eine nur lesbare Freigabe ohne Laufzeitverzeichnis und ohne Socket des Hosts | `single_socket`, `bridge_listening`, `mounts_match` und `mounts_pinned` des Shims im Gast, und die Host-Prüfung: nur die erklärten Sockets im Laufzeitverzeichnis, genau ein vsock-Geräteprozess mit genau einem Gerät, die Deskriptoren des Emulators auf die des Plans begrenzt, ohne Konsole, jeder Prozess der Unit eines ihrer Programme (die Shell des Skripts, bubblewrap, ein Dateisystemdienst, das vsock-Gerät, der Emulator; HUM-468), jedes so oft, wie das Skript es startet (HUM-480) |
| 3 | Keine neuen Türen | der Gastkernel lädt nur die Module des Plans und sperrt danach das Laden (`kernel.modules_disabled = 1`, das automatische Laden schon vorher aus); einer laufenden Maschine lässt sich kein Gerät hinzufügen (kein Monitor, kein QMP); der Emulator läuft unter seinem vollen `-sandbox` und in einem Gefängnis ohne Fähigkeiten | `seccomp_applied` und `families` des Shims im Gast; der Filter des Agenten verweigert `AF_VSOCK` und `AF_UNIX` |

**Der Agent startet erst, wenn der Host ihn zulässt.** Im Gast schreibt PID 1 jede `CHECK`-Zeile
und hält den Agenten dann an seinem Tor vor dem `exec`, bis der Hintergrunddienst auf der Verbindung des
Berichts antwortet, die der Host geöffnet hat. Der Hintergrunddienst liest die Zeilen des Gasts, macht die
Host-Prüfung und schickt `ADMIT` nur, wenn beide bestehen; sonst `DENY`, und er stoppt die Unit.
Kommt binnen 120 Sekunden keine Antwort, lehnt der Shim selbst ab. Keine gescheiterte Prüfung, weder
aus dem Gast noch vom Host, lässt also einen Agenten auch nur einen Augenblick laufen. Dieses Tor
gibt es nur im Gast; unter bubblewrap startet der Agent wie bisher, und eine rote Prüfung
beendet die Session danach (K-15).
Ein Gast, der ohne den Bericht des Shims endet, ist eine gescheiterte Prüfung mit eigenem Grund,
nie ein Bestehen. Eine gescheiterte Host-Prüfung ist `SANDBOX_047`: Der Agent wird nicht zugelassen,
und die Session endet.
Hat der Gast selbst schon abgelehnt (eine rote Zeile in seinem Bericht, oder gar kein Bericht),
bleibt seine Diagnose die, die der Start zeigt, und die Funde des Hosts stehen im Befund: Der Shim
hält dann an und schaltet den Gast ab, die Unit endet mit ihm, und eine Host-Prüfung, die eine Unit
ohne cgroup oder ohne ihren Emulator findet, sieht die Folge dieser Ablehnung, nicht ihren Grund
(HUM-470). Das Urteil hängt nie an dieser Reihenfolge, nur die angezeigte Ursache. Der Host öffnet
jede Verbindung in den Gast einmal und wartet bis zur Frist der Session auf ihre Antwort: Ein
aufgegebenes `CONNECT` könnte der Gast später noch annehmen, und es nähme den Platz des Berichts ein
(HUM-470, eine Vorsorge: Das vsock-Gerät sagt binnen Millisekunden ab, solange der Gast nicht
lauscht). Die Tür hält je Session höchstens 64 Verbindungen zum Proxy offen (HUM-467); jede bindet
zwei Fäden und vier Deskriptoren des Hintergrunddienstes. Eine Verbindung darüber geht sofort zu, ungelesen und
ohne Faden, und die erste je Session steht im Beleg von `single_socket` jeder späteren Prüfung und
einmal je Start der Sandbox im Audit-Log als `sandbox.door_capped` (HUM-477); jede Prüfung der Stufe „Eigener Kernel" samt
Host-Prüfung steht dort als `isolation.check`; an den Garantien ändert das nichts, denn eine solche Verbindung erreicht nichts.

### Wie eine Session entsteht

- **Eine gehärtete Unit je Session.** Die Session startet als vorübergehende Unit des
  Dienstverwalters des Nutzers (`systemd-run --user`, HUM-434) mit den Eigenschaften aus HUM-442
  Q7: `PrivateNetwork`, `PrivateUsers`, `NoNewPrivileges`, eine leere Menge an Fähigkeiten,
  `ProtectSystem=strict`, `ProtectHome=read-only`, beschreibbar nur das Laufzeitverzeichnis der
  Session und der Projektordner, `RestrictAddressFamilies=AF_UNIX AF_NETLINK`, `LockPersonality`,
  `RestrictRealtime`, nur native Systemaufrufe.
- **Nur die Programme der Unit laufen** (HUM-480). Die Unit trägt `NoExecPaths=/` und `ExecPaths=`
  mit genau den Dateien, die ihre Prozesse starten oder als Code abbilden: `env`, das die Umgebung
  leert, der Shim, die Shell des Skripts, `sleep` (das Warten des Skripts auf die Sockets),
  bubblewrap, der Dateisystemdienst, das vsock-Gerät und der Emulator, je unter seinem aufgelösten
  Pfad, und je dynamisch gebundenem Programm sein Lader und jede Bibliothek, die der Lader für es
  nennt (`<Lader> --list <Programm>`, beim Planen der Session). Die Liste nennt einzelne Dateien,
  nicht das Verzeichnis der Bibliotheken, in dem viele weitere Programme liegen (193 auf dem
  gemessenen Debian-Rechner). Jeder beschreibbare Pfad der Unit (das Laufzeitverzeichnis, der
  Projektordner oder die Schicht) steht zusätzlich in `NoExecPaths=`: `ReadWritePaths=` hängt ihn
  neu ein, und `NoExecPaths=/` allein erreicht diese Einhängung nicht (gemessen: eine Kopie von
  `id` im Projektordner lief). Jede andere Datei, die über die Einhängungen der Unit erreichbar
  ist, auch eine Kopie, die die Unit selbst geschrieben hat, scheitert am `execve` (`EACCES`) und
  an einer Abbildung als Code (`EPERM`), so dass auch der Lader kein Umweg ist
  (`ld.so /usr/bin/id`); gemessen mit `/usr/bin/id` und mit Kopien davon im Projektordner und im
  Laufzeitverzeichnis, aus der Unit und aus einem Gefängnis. Die
  bubblewrap-Gefängnisse erben das: Sie liegen in einem Nutzer-Namensraum unter dem der Unit, wo
  der Kernel das geerbte `noexec` sperrt, und `--ro-bind /usr /usr` nimmt die Einhängungen der
  Dateien mit. Es gilt nach der Zulassung, wo die einmalige Host-Prüfung nichts mehr sieht: Im
  KVM-Test wartet ein Prozess im Gefängnis des Emulators, bis der Agent läuft, dann scheitert
  dort `/usr/bin/id`, während der Emulator selbst startet. Ein Programm, das keine
  ELF-Datei ist (ein Skript als Hülle), lässt den Plan scheitern (`SANDBOX_011`), denn die Liste
  wüsste nicht, was es startet.
- **Kein Helfer erreicht Code eigener Wahl** (HUM-557). Die Liste bindet Dateien des Hosts; ein
  übernommener Helfer könnte trotzdem Code mitbringen, in einem `memfd` oder auf einer
  Einhängung, die bubblewrap in einem Gefängnis anlegt und die kein `noexec` trägt. Jedes
  Gefängnis schließt diese Wege: Es bindet `/dev/null` über jedes andere Programm der Unit, das
  es unter `/usr` sieht (die Shell, `env`, `sleep`, bubblewrap und die anderen Helfer), so dass
  ein Helfer außer sich selbst, seinem Lader und seinen Bibliotheken kein Programm erreicht; kein
  Prozess darin darf einen weiteren Nutzer-Namensraum anlegen (`--disable-userns`), er hängt also
  nichts ein, und ein zweites bubblewrap scheitert, bevor es etwas tut (gemessen: mit
  erreichbarem bubblewrap und ohne die Option startete ein verschachteltes bubblewrap eine Kopie
  eines Programms aus seinem eigenen tmpfs); seine Wurzel, sein `/dev` und die leeren tmpfs der
  Wurzel des Gasts werden nur lesbar neu eingehängt, weil bubblewrap für eigene Einhängungen kein
  `noexec` kennt; die Masken über dem Projekt, in die der Gast schreibt, sind tmpfs der Unit mit
  `noexec` (`TemporaryFileSystem=`), die das Gefängnis bindet; und ein seccomp-Filter, den
  bubblewrap vor dem Start des Helfers auflegt, verweigert in jedem Gefängnis `execveat` und in
  jedem außer dem des Emulators `memfd_create` ohne `MFD_NOEXEC_SEAL`. Der Emulator behält seinen
  `memfd` (den Speicher des Gasts) und verbietet sich `execve` selbst (`-sandbox spawn=deny`). Der
  KVM-Test `a_helper_reaches_no_code_of_its_own_choosing` versucht jeden Weg aus dem Gefängnis des
  Emulators und dem des vsock-Geräts, auch nach der Zulassung. Was offen bleibt, nennt
  `THREAT-MODEL.md` K-33: Ein Prozess, der schon Code eigener Wahl ausführt, führt ihn in seinem
  eigenen Speicher aus, und der Dateisystemdienst der Wurzel sieht die Programme der Unit unter dem
  `/usr` des Gasts, das er ausliefert und deshalb nicht verdecken kann.
- **Vier Prozesse, vier Gefängnisse.** Der Dateisystemdienst der Wurzel, der Dateisystemdienst für
  `/work`, das vsock-Gerät und der Emulator laufen je in einem eigenen bubblewrap-Gefängnis mit
  allen Namensräumen getrennt und ohne jede Fähigkeit. Kein Gefängnis bindet das
  Laufzeitverzeichnis der Session selbst: Jeder Socket liegt in einem eigenen Unterverzeichnis
  (`root/`, `work/`, `vsock/`, `door/`), und jedes Gefängnis bindet nur, was es braucht. Der Dienst
  für `/work` bindet `work/`, das vsock-Gerät `vsock/` und `door/`, der Wurzeldienst keines, denn
  er bekommt seinen Socket als Deskriptor. Der Emulator bindet `root/`, `work/` und `vsock/` nur
  lesbar, genug, um sich mit den drei vhost-user-Sockets zu verbinden; die Tür, den Übergabe-Socket
  und die Dateien des Gasts sieht er nie. Darüber hinaus hält er nur `/usr`, `/dev/kvm` und aus
  `/boot` die eine Kernel-Datei; er hat keine Konsole, keinen Monitor, keine Anzeige. Eine
  Session mit Arbeitskopie hat einen fünften Prozess, den Dateisystemdienst der Schicht, in einem
  Gefängnis derselben Art mit eigenem `layer/` (unten).
- **Die Wurzel des Gasts kommt aus demselben Plan wie unter bubblewrap.** Die Einhängungen des
  Profils, der Shim, CA-Zertifikat und Bundle, die Identitätsdateien und die Dateien des Adapters
  entstehen in einem Unterverzeichnis des Gefängnisses des Wurzeldienstes und werden nur lesbar
  geteilt; das eigene `/proc` des Gefängnisses liegt außerhalb davon. Der Wurzeldienst bekommt
  seinen Socket als geerbten Deskriptor, das Laufzeitverzeichnis steht also nie in der Wurzel des
  Gasts. Einhängepunkte in der Freigabe werden dem Gast nicht angekündigt
  (`--no-announce-submounts`, wo der Dateisystemdienst es kennt), und die erwartete Mounttabelle des
  Shims hat genau eine virtiofs-Einhängung an `/` und eine an `/work`.
- **Die Dateisystemdienste halten eine feste Zahl Deskriptoren** (HUM-469). Die Unit trägt
  `LimitNOFILE=65536`, weich und hart, für jeden Prozess der Session. Ein Dateisystemdienst will
  seine weiche Grenze anheben, scheitert an dieser harten und nimmt sie; die harte anzuheben
  bräuchte `CAP_SYS_RESOURCE`, und die hat kein Gefängnis. Über der Grenze antwortet der Dienst dem
  Gast mit `ENFILE` und läuft weiter, und was der Gast freigibt, kann er wieder belegen. Die Dienste
  bekommen kein `--rlimit-nofile`: systemd senkt `LimitNOFILE` auf die eigene harte Grenze des
  Dienstverwalters, wenn die kleiner ist, und die Unit startet mit der kleineren, ebenso festen
  Grenze; ein Dienst, der mehr verlangt, als er geerbt hat, endete dagegen und ließe den Gast ohne
  Wurzel (und den Start mit einer Prüfung ohne Bericht statt mit dem Grund). Die Grenze ist ein
  Achtel der harten Grenze, die der Dienstverwalter sonst vergibt; der Speicher des Hosts, den ein
  Gast über einen Dienst binden kann, bleibt so begrenzt (vorher trieb ein Walk den Wurzeldienst
  auf rund 520 000, HUM-445).
- **Die Unit bindet eine feste Menge Speicher und eine feste Zahl Tasks** (HUM-485). Die Unit
  trägt `MemoryMax`, `MemorySwapMax` und `TasksMax`; ein übernommener Hilfsprozess, der ohne Ende
  Speicher anfordert oder Prozesse und Fäden startet, bleibt an der Grenze stehen, in seiner
  eigenen cgroup. `MemoryMax` ist der Speicher der Maschine, feste 512 MiB für die Hilfsprozesse
  und die Größe jedes tmpfs, auf das die Unit schreibt: Der Speicher des Gasts ist ein memfd, der
  der Unit bis zur Größe der Maschine angerechnet wird, und was die Unit auf ein tmpfs schreibt
  (immer die Schicht einer Session mit Arbeitskopie, die im Arbeitsspeicher liegt, und den Projektordner,
  wenn er auf einem liegt), ist Speicher, den der Kernel nicht zurückschreiben kann. Die Grenze
  ist deshalb je Session fest, aber nicht eine Zahl für jeden Host: Hat der Nutzer den
  Projektordner auf ein tmpfs gelegt, wächst sie um dessen Größe, und diese Größe bleibt die
  Grenze dieser Schreibvorgänge. Jedes tmpfs im Gefängnis eines Hilfsprozesses hat eine feste
  Größe (bubblewrap `--size`): jede Maske, die der Dienst für `/work` über das Projekt legt
  (`.git/hooks`, `.vscode`, ...), 64 MiB, immer in `MemoryMax` eingerechnet (das Gefängnis
  kann es beschreiben, auch wenn das Projekt nur lesbar ist), so dass ein Gast, der eine Maske füllt, `ENOSPC` bekommt, statt die Session
  über ihre Grenze zu tragen; die leeren tmpfs des nur lesbaren Gefängnisses der Wurzel 1 MiB. Die
  Hilfsprozesse selbst lagen bei höchstens 59 MiB anonymem und 96 MiB Kernel-Speicher; der
  Seiten-Cache dessen, was die Dateisystemdienste lesen, zählt mit, wird an der Grenze aber
  freigegeben, statt etwas zu beenden. `MemorySwapMax` ist so groß wie `MemoryMax`: unbegrenzt
  könnte ein Hilfsprozess den ganzen Swap des Hosts füllen; bei null wäre der Speicher des Gasts
  nie auslagerbar, und auf einem kleinen Host, auf dem die Maschine den halben Speicher bekommt,
  verdrängte eine ruhende Session alles andere. `TasksMax` sind die vCPU plus 128; gemessen
  wurden neben den vCPU 28 bis 34 Tasks (je Hilfsprozess zwei bubblewrap-Prozesse, einige `sh`,
  drei bis vier Fäden je Dateisystemdienst, vier für das vsock-Gerät). Ohne die cgroup-v2-Controller
  `memory` und `pids` beim Dienstverwalter des Nutzers ließe systemd die Grenzen ohne ein Wort
  fallen; der Start lehnt mit `SANDBOX_052` ab, bevor es die Unit gibt, mit dem systemd-Eintrag,
  der sie delegiert, als Fix. Diese frühe Prüfung sieht nur, welche Controller der Dienstverwalter
  hat, nicht, ob sie bis zur Unit reichen (ein `DisableControllers=` auf einem Slice dazwischen
  nähme sie still); deshalb liest die Host-Prüfung auch `memory.max`, `memory.swap.max` und
  `pids.max` der cgroup der laufenden Unit und vergleicht sie mit dem Plan. Eine fehlende Datei
  oder ein anderer Wert lehnt die Session mit `SANDBOX_052` ab, bevor der Agent startet.
- **Der Dateicache des Gasts ist an und begrenzt** (HUM-476). Beide Dienste laufen mit
  `--cache auto`. Der Gast behält jeden Eintrag, den er nachgeschlagen hat, bis sein Speicher
  knapp wird, und mit ihm einen Deskriptor im Dienst; unbegrenzt erreichte schon ein `ls -lR` über
  81 000 Einträge die Grenze und machte die Wurzel des Gasts mit `ENFILE` unbrauchbar. Deshalb
  begrenzt PID 1 im Gast den Cache selbst: Alle 100 ms liest es die Zahl der unbenutzten Dentries
  und Inodes (`/proc/sys/fs/dentry-state`, `inode-state`), und über 32 768 schreibt es `2` nach
  `/proc/sys/vm/drop_caches`; der Gastkernel verwirft, was niemand benutzt, und lässt es die
  Dienste vergessen, die ihre Deskriptoren schließen; eine freigegebene Verzeichniskette
  geht mit ihrem untersten Glied. Seit HUM-483 liest PID 1 auch, wie viele Inodes der Gast
  insgesamt hält (`inode-state`, erstes Feld), und leert über 49 152, sobald es seit dem letzten
  Leeren 8 192 mehr sind, spätestens bei 57 344 (ein Leeren dort, das weniger als 8 192 freigibt,
  wiederholt es höchstens einmal je Sekunde, außer der Gast hält mehr, als es übrig ließ: unter 57 344 8 192 mehr, darüber 512 mehr): Der Kernel zählt ein Verzeichnis nicht mehr als unbenutzt, wenn ein
  Leeren es in Benutzung antrifft, so dass eine Verzeichniskette, die der Agent während eines Leerens hielt
  und danach losließ, als ein Eintrag zählt und sonst bliebe, bis 32 768 neue unbenutzte kämen.
  Was der Gast in Benutzung hält (offene Dateien, Arbeitsverzeichnisse, abgebildete Bibliotheken
  und die Verzeichnisse darüber), gibt kein Leeren frei; es zählt wie bisher gegen die Grenze, und
  zwischen zwei Prüfungen kann der Cache auch über beide Schwellen wachsen.
  PID 1 öffnet die drei Dateien beim Start, bevor es den Agenten gibt, und hält sie allein (das
  Kind des Agenten verwirft sie und schließt jeden geerbten Deskriptor, PID 1 ist nicht dumpable;
  KVM-Test `the_agent_holds_none_of_pid_1s_cache_descriptors`); der Agent kann PID 1 nur öfter
  aufräumen lassen, was allein sein eigenes Tempo kostet. Die Begrenzung ist ein
  Komfort des Gasts, keine Garantie: Die Grenze oben bindet auf dem Host, ob sie wirkt oder nicht.
  Gemessen (HUM-476, Gastkernel der CI, 512 MiB): ein Walk über die ganze Wurzel (684 000
  Einträge, jeder angesehen) ohne ein einziges `ENFILE`, höchstens 37 566 Deskriptoren im
  Wurzeldienst; jede Last in höchstens der doppelten Zeit des unbegrenzten Cache (`ls -lR` über
  `/usr/share/doc` 3,2 bis 4,0 s, unbegrenzt 2,2 s bis zum `ENFILE`, mit `--cache never` aus HUM-469
  28 s; `git add` über 13 475 Dateien 11 s, 12 s, 29 s).
  Gemessen (HUM-483, 1 GiB): 42 000 Verzeichnisse in Verzeichnisketten, während eines Leerens gehalten und
  dann losgelassen, 42 000 weitere danach und ein Walk über alle, ohne `ENFILE` und mit höchstens
  45 814 Deskriptoren im Dienst für `/work`; mit der Zählung der unbenutzten allein bekam der Gast
  nach 64 924 Verzeichnissen `ENFILE`, und der Dienst behielt 64 948 Deskriptoren und gab keinen
  frei.
- **Geteilte Abbildungen** (HUM-469, HUM-476, HUM-484). Unter `--cache auto` geht
  `mmap(MAP_SHARED)` auf `/` und `/work` durch den Seitencache des Gasts (SQLite im WAL-Modus,
  rustc und cargo brauchen es), auf jedem Gastkernel. Die Dienste laufen ohne `--allow-mmap`, und
  keine Fassung des Gastkernels wird abgelehnt: Beides gehörte zu `--cache never` aus HUM-469, wo
  jede Datei ohne Seitencache geöffnet wird und erst Linux 6.6 eine solche Datei geteilt abbildet
  (ein älterer Gast verweigerte jede geteilte Abbildung mit `ENODEV`). Gemessen (HUM-484,
  Gastkernel 6.12 und 7.3): Eine Datei der Wurzel lesen, eine Datei unter `/work` bis auf den Host
  beschreiben, SQLite im WAL-Modus, `git` und ein Compiler gehen ohne die Option, direkt und in
  einer Session mit Arbeitskopie; zurück auf `never` ohne sie scheitert jede geteilte Abbildung mit
  `ENODEV`. virtiofsd selbst rät zu `--allow-mmap` nur für einen Ordner, den der Dienst für sich
  allein hat, und das Projekt gehört dem Nutzer. Ein Gastkernel, der für das, was der Gast sonst
  braucht (virtiofs als Wurzel, `overlay` mit `userxattr` für die Session mit Arbeitskopie, die Filter von
  PID 1), zu alt ist, scheitert laut: Er bootet nicht oder seine Prüfung ist rot, und die Session
  wird abgelehnt; getestet sind 6.12 (CI) und 7.x. `humanitl doctor` nennt die Fassung aus dem Kopf
  der Konfiguration oder sagt, dass sie unbekannt ist. Einschränkung der Datenkohärenz, keine Grenze
  der Sandbox: Ändert der Nutzer auf dem Host eine Datei im Projekt, während der Gast sie im Cache
  hat oder abgebildet hat, sieht der Gast die Änderung erst nach der Gültigkeit von einer Sekunde
  unter `auto`, und eine geteilte Abbildung kann veraltete Seiten zeigen. Der Gast sieht so oder so
  nichts, was ihm nicht freigegeben ist.
- **Der Projektordner ist der geprüfte.** Der Hintergrunddienst öffnet und prüft den Ordner, reicht den
  Deskriptor an die Unit, und das Gefängnis des Dienstes für `/work` bindet genau diesen
  Deskriptor (`--bind-fd`); ein Tausch des Pfades nach der Prüfung erreicht den Gast nicht
  (HUM-442 Q4). Die Masken des Profils unter `/work` liegen im Gefängnis über dieser Freigabe, der
  Gast sieht sie wie unter bubblewrap. Der Shim im Gast vergleicht den Inode von `/work` mit dem
  Plan, und die Host-Prüfung (`SANDBOX_047`) findet den geöffneten Ordner selbst beim Dienst, der
  `/work` ausliefert: Einer seiner Deskriptoren nennt die Freigabe und trägt Gerät und Inode des
  Plans (HUM-446). Diese Prüfung hält auch mit Root im Gast, der die Zeile des Shims fälschen
  könnte. Gemessen: Mit einem Pfad statt `--bind-fd` wird ein nach dem Plan getauschter Ordner
  mit `SANDBOX_042` abgelehnt.
- **Nichts wird vererbt.** Die Unit ist kein Kind des Hintergrunddienstes. Ihr erster Prozess ist der Shim auf
  dem Host (`--fds-then-exec`): Er holt sich drei Deskriptoren über einen Übergabe-Socket der
  Session, der eine Verbindung annimmt (den Socket des Wurzeldienstes, den Projektordner, das
  Leseende der Lebensleine; in einer Session mit Arbeitskopie als vierten die Schicht), und führt das
  feste Skript aus, das die Gefängnisse startet.
- **Die Sandbox mit Arbeitskopie** (HUM-446, K-24, K-34). Mit `sandbox.mode = "disposable"` legt der Hintergrunddienst
  die obere Schicht wie unter bubblewrap im Arbeitsspeicher an, ein Verzeichnis mit `upper` und
  `work`. Ein dritter Dateisystemdienst liefert es als geöffneten Deskriptor aus (`--bind-fd`),
  beschreibbar, mit erweiterten Attributen (`--xattr`) und mit `CAP_DAC_OVERRIDE` nur im eigenen
  Nutzer-Namensraum, denn das Overlay im Gast arbeitet als Root (sein `workdir` hat die
  Rechte 0000). Dieser Dienst nimmt nur die eigenen Attribute des Overlays an, `user.overlay.*`
  (`--xattrmap`, HUM-481); jedes andere Attribut, das der Gast dort setzt, liest oder entfernt,
  scheitert mit `ENOTSUP` und fehlt in seinen Listen, so dass weder der Agent noch Root im Gast
  ein Attribut `user.*`, `security.*` oder `trusted.*` in der Schicht auf dem Host ablegt
  (gemessen mit Linux 7.3 im Gast: das Overlay schreibt `user.overlay.opaque`, `user.overlay.impure` und
  `user.overlay.uuid`; Whiteouts, opake Verzeichnisse und Kopien nach oben laufen unverändert).
  Das Projekt ist doppelt nur lesbar: Sein Dienst läuft mit `--readonly`, und sein
  Gefängnis bindet den geprüften Ordner nur lesbar (`--ro-bind-fd`), so dass auch ein Fehler in
  `--readonly` nicht ins Projekt schreibt; die Unit nennt zudem nur die Schicht als beschreibbaren
  Pfad, nicht das Projekt. Der Shim lädt das
  Modul `overlay` vor der Modulsperre, hängt das Projekt nur lesbar ein, vergleicht dessen Inode
  mit dem Plan, hängt die Schicht ein, baut das Overlay mit den Optionen des unprivilegierten
  Overlays von bubblewrap (`userxattr`, `redirect_dir=nofollow`, kein `metacopy`, kein Index) und
  setzt es allein auf `/work`; weder das Projekt noch die Schicht ist danach über einen Pfad
  erreichbar. Dann legt er die Masken des Profils über das Overlay wie bubblewrap (HUM-481): ein
  leeres tmpfs über jeden vorhandenen maskierten Ordner, beschreibbar und so groß wie die Maske auf
  dem Host, und eine leere, nur lesbare Datei über jede vorhandene maskierte Datei, jeweils unter
  `/work` geöffnet, ohne einem Verweis zu folgen, und in der erwarteten Mounttabelle genannt. Ein
  Schreiben auf `.env` scheitert im Gast wie unter bubblewrap, und was der Agent unter
  `.git/hooks` ablegt, bleibt im tmpfs der Maske und erreicht die Schicht nie. Root im Gast kann die Schicht trotzdem erneut einhängen und alles hineinschreiben,
  also behandelt der Hintergrunddienst jedes Byte darin als vom Angreifer geschrieben: Er liest die Schicht
  erst, wenn jeder Prozess der Unit beendet ist, mit dem Scan der Sandbox mit Arbeitskopie von bubblewrap
  (kein Gerät, keine FIFO, kein Socket, kein setuid-Bit, kein fremdes Overlay-Attribut und kein
  Verweis aus dem Projekt hinaus wird je übernommen), und der Scan lehnt jede Änderung auf, unter
  oder über einer Maske des Profils ab, weil Root im Gast die Schicht an den Masken vorbei
  beschreiben kann und eine so geschriebene Schicht keinen Hook und kein Geheimnis ins Projekt
  tragen darf. Der Scan vergleicht Pfade genau mit den Masken; ein Projektordner, der Namen, die
  sich nur in der Schreibweise unterscheiden, als einen Eintrag führt, ist deshalb keine
  Sandbox mit Arbeitskopie (HUM-482): Trägt die Wurzel des Projekts oder ein Ordner auf dem Weg zu einer
  Maske das Attribut Casefold (`chattr +F` auf ext4, f2fs oder tmpfs), liegt er auf vfat, exFAT,
  HFS+ oder SMB, oder nennt ein vorhandener Eintrag einer Maske in der anderen ASCII-Schreibweise
  denselben Eintrag, wird der Start mit `SANDBOX_030` abgelehnt, und `auto` läuft direkt; dieselbe
  Prüfung läuft erneut vor dem Lesen der Schicht und unmittelbar vor dem Schreiben einer Übernahme
  und lehnt dann mit `SANDBOX_031` ab. Der Gast
  sieht das Falten nicht: Sein virtiofs reicht jeden Namen an den Dienst auf dem Host weiter, und
  erst dessen `openat` faltet, so dass ein in die Schicht geschriebenes `.GIT/hooks` in
  `.git/hooks` landete. Die Masken stattdessen zu falten verlangte Unicode-Faltung mit
  Normalisierung (das Kelvin-Zeichen faltet zu `k`), die ein Vergleich in ASCII verfehlt. Der
  Hintergrunddienst hält außerdem Gerät und Inode von `upper` beim Anlegen der Schicht fest und vergleicht
  sie bei jedem Lesen: Root im Gast erreicht das Verzeichnis der Schicht und kann `upper`
  umbenennen oder ersetzen, und ein getauschtes oder fehlendes `upper` ist `SANDBOX_031`, nie ein
  anderes Verzeichnis, das gelesen wird.
  Die Host-Prüfung findet die geöffnete Schicht bei ihrem Dienst wie das Projekt.
- **Das Ende des Hintergrunddienstes beendet die Session ohne den Gast.** Das Skript wartet auf die
  Lebensleine, deren Schreibende nur der Hintergrunddienst hält; endet der Hintergrunddienst, auch durch `SIGKILL`,
  endet das Skript, und der Dienstverwalter beendet jeden Prozess der Unit
  (`KillMode=control-group`). Läuft der Hintergrunddienst als Dienst, ist die Unit außerdem an ihn gebunden
  (`BindsTo`). Root im Gast kann das Ende des Steuerkanals übergehen; diese Lebensleine im Gast ist
  nur Tiefenverteidigung. Der Stopp einer Session stoppt die Unit und entfernt ihr
  Laufzeitverzeichnis; was ein Absturz liegen lässt, wird beim nächsten Start des Hintergrunddienstes gestoppt
  und entfernt (`SANDBOX_041`).
- **Von innen sieht der Gast aus wie eine bubblewrap-Sandbox** (HUM-445). PID 1 ist Root in
  seinem eigenen Kernel; der Agent und jede weitere Shell sind es nicht. Vor dem Filter gibt jeder
  jede Fähigkeit ab, die Begrenzungsmenge und die Umgebungsmenge eingeschlossen, setzt
  `no_new_privs` und wird der Nutzer, den bubblewrap in seine Sandbox abbildet (der Nutzer des
  Hintergrunddienstes, wie ihn das `/etc/passwd` des Gasts nennt); der Shim belegt das Ergebnis am Kernel,
  bevor er weitermacht. PID 1 ist nicht auslesbar, der Agent kann seinen Speicher also weder lesen
  noch schreiben. Nach der Modulsperre ist `/sys` ein leeres, nur lesbares tmpfs statt des sysfs
  des Gastkernels, `/dev/shm` ein tmpfs wie unter bubblewrap, und der Rechnername der des Profils
  (`sandbox`). Jedes andere tmpfs des Profils außerhalb von `/work` (`/tmp`, `/var/tmp`, das
  Heimatverzeichnis des Agenten) ist im Gast ebenfalls ein tmpfs, ebenso `/run`, das bubblewrap
  beschreibbar auf seiner eigenen Wurzel anlegt; der Shim hängt sie ein, bevor der Agent startet,
  mit den Rechten 0755, dem Nutzer des Agenten gehörend, `nosuid` und `nodev` (HUM-466). Jedes
  fasst höchstens die Vorgabe des Kerns, die Hälfte des Speichers des Gasts, weniger als unter
  bubblewrap, wo die Vorgabe die Hälfte des Speichers des Hosts ist. Eine Datei des Adapters unter
  dem Heimatverzeichnis liegt wie unter bubblewrap nur lesbar auf ihrem tmpfs, und `/run/humanitl`
  (Shim, Gastplan, Module) bleibt nur lesbar über `/run`: Der Shim nimmt eine Kopie der
  Einhängung in der nur lesbaren Wurzel, bevor das tmpfs sie verdeckt, und verschiebt die Kopie
  wieder obenauf. Die erwartete Mounttabelle hält all das, und die Socket-Suche von
  `single_socket` umfasst jedes tmpfs.

### Was anders ist als unter bubblewrap

- **Die vertrauenswürdige Basis wächst** um den Emulator, den Gastkernel, die beiden
  Dateisystemdienste (drei in einer Session mit Arbeitskopie), das vsock-Gerät und den Dienstverwalter des Nutzers (K-30 bis K-33 in
  [`THREAT-MODEL.md`](THREAT-MODEL.md)).
- **Die Wurzel des Gasts ist nur lesbar; beschreibbare Erweiterungen werden abgelehnt.** Das
  Projekt unter `/work`, die tmpfs des Profils und `/run` sind die einzigen beschreibbaren Orte im
  Gast. Ein Profil mit `mounts.extra_rw` startet nicht (`SANDBOX_051`, HUM-466), statt den Ordner
  stillschweigend nur lesbar zu bekommen: Eine beschreibbare Erweiterung wäre ein weiterer
  beschreibbarer Weg zum Host, den nichts prüft. Der Rest der Wurzel, etwa `/etc` neben seinen
  Binds, bleibt im Gast nur lesbar, wie das eigene Wurzel-tmpfs von bubblewrap, sobald alles
  eingehängt ist.
- **Die Sandbox mit Arbeitskopie braucht das Modul `overlay` des Gastkernels.** Fehlt es unter
  `sandbox.qemu.modules`, lehnt `disposable` mit `SANDBOX_030` ab, und `auto` läuft mit
  `SANDBOX_033` direkt. Die Masken liegen im Gast wie unter bubblewrap über dem Overlay
  (HUM-481); entfernen könnte sie nur Root im Gast, der der Agent nicht ist, und der Scan
  übernimmt eine Änderung an einer Maske ohnehin nie.
- **Das Terminal reist als Strom** (K-29); ein Signal des Hosts erreicht keinen Prozess des Gasts,
  eine Unterbrechung ist ein Rahmen.

### Voraussetzungen

`/dev/kvm` les- und schreibbar, der Emulator mit `microvm` und `vhost-user-vsock-pci`, der
Dateisystemdienst mit `--readonly`, `--fd` und `--cache`, das vsock-Gerät mit
`--uds-path` und `--groups`, bubblewrap mit `--bind-fd` und `--size`, ein lesbares Kernel-Abbild mit
eingebautem virtiofs (`CONFIG_VIRTIO_FS=y` in der Konfiguration neben dem Abbild) und das
Modulverzeichnis dieses Kernels. Fehlt eine Voraussetzung, lehnt der Start mit `SANDBOX_045` ab; er fällt nie auf ein
anderes Backend zurück. `humanitl doctor` hat je Voraussetzung der Stufe „Eigener Kernel" eine
Zeile mit ihrem Grund und unter den Tabellen einen Befund mit allem, was fehlt, wie
`humanitl sandbox backends` (HUM-488, #321). Eine Voraussetzung ist der Dienst selbst: In einem eigenen
Nutzer-Namensraum, wie unter der installierten Unit, kann er die Prozesse einer Session nicht prüfen,
und die Stufe wird abgelehnt (#309). Der Dienstverwalter
des Nutzers braucht die cgroup-Controller `memory` und `pids` (systemd delegiert sie von sich aus);
ohne sie lehnt ein Start mit `SANDBOX_052` ab (HUM-485), was auch `humanitl doctor --probe`
zeigt.
