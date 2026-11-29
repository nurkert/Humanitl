---
source: guides/getting-started.md
source-sha256: 031213aee41ae5f20b7638211621b3dfa1b9a355044536afd8450789a4343653
lang: de
---
# Loslegen im Terminal

Applies to: Humanitl 0.1

Diese Anleitung geht den kürzesten Weg durch eine Session vom Terminal aus: Claude Code mit
`humanitl go claude` in einem Projektordner starten, es laufen lassen, in der Desktop-App wieder
aufnehmen und danach aufräumen. Jeder Befehl und jede Taste unten gibt es in dieser Version; alle
Flags stehen in der [CLI-Referenz](../reference/cli.md), die Einzelheiten in
[`docs/cli.md`](../cli.md). Den Weg nur durch die App beschreibt
[Deine erste Session](first-session.md).

## Bevor du anfängst

- Eine fertige [Installation](install.md): `humanitl daemon status` antwortet, und `humanitl
  sandbox check` zeigt drei `✓`.
- Claude Code dort, wo Humanitl es findet: auf diesem Rechner installiert oder in Humanitls
  isolierter Installation ([isoliert installierte Agenten](agent-depot.md), `humanitl agents install claude`).
- Sein Zugang: ein API-Schlüssel von Anthropic, gespeichert mit `humanitl llm key set` (von
  `stdin` gelesen, im Schlüsselbund des Systems gehalten, nie in einer Datei des Projekts). Die
  Anleitung zu isoliert installierten Agenten erklärt Schlüssel und Gateway in
  [Schritt 3](agent-depot.md#3-give-claude-code-its-access).

Das Beispielprojekt ist `~/shop`.

## 1. Mit `humanitl go claude` starten

```sh
cd ~/shop
humanitl go claude
```

`claude` ist der Agent; er gilt nur für diesen Start. Der Projektordner ist das aktuelle
Verzeichnis (oder `--dir PATH`).

**Beim ersten Mal in einem Ordner**, den Humanitl nicht kennt, kommt ein Bildschirm, bevor
irgendetwas startet: der Name des Ordners, eine Zeile mit den Vorgaben (Agent, Ordnermodus,
Isolation, wo Anfragen gefragt werden, Modellserver) und der Fokus auf „Start". `Enter` (oder
`Leertaste`) startet mit ihnen; gewählt werden muss nichts. `a` öffnet „Customize…" mit jedem Feld: Die Pfeiltasten
wechseln zwischen Feldern und Optionen, `Enter` auf einem Feld wählt nur. Das Feld des Agenten
bietet auch an, woher sein Programm kommt, von diesem Rechner oder isoliert installiert. Eine
Option, die hier nicht verfügbar ist, steht mit ihrem Grund da. `Esc` oder `q` bricht ab, dann
ist nichts gespeichert und nichts gestartet.

„Start" speichert die Wahl für diesen Ordner im Hintergrunddienst, nicht im Ordner. Der nächste `humanitl go`
hier zeigt keinen Bildschirm. Ändern lässt sich die Wahl später mit `humanitl settings --project .`,
ansehen mit `humanitl projects show .`.

Weil Claude Code seine Inferenz an Anthropic schickt, fragt der erste Start dieses Agenten mit
diesem Anbieter einmal, ob er mit Inferenz bei Anthropic starten soll (`… It asks once per agent
and provider. [y/N]`). Danach sagt bei jedem Start eine kurze orange Zeile, wohin die Inferenz
geht.

Dann dreht sich die Faust des Logos, während die Sandbox startet, die drei Isolationsprüfungen
werden gemeldet, und Claude Code füllt das Terminal, als wäre es direkt gestartet. Anfragen ins
Internet, die keine Regel entscheidet, warten auf dich; in der Vorgabe entscheidest du sie in der
App (`--ask ui`).

## 2. In der Session

Jede Taste geht an Claude Code außer der Präfixtaste `Ctrl+B` (wie in tmux), gefolgt von einer
Taste:

| Tasten | Wirkung |
|---|---|
| `Ctrl+B ?` | Diese Tabelle zeigen. |
| `Ctrl+B ,` | Die Einstellungen über dem Agenten; `Esc` kehrt zurück. |
| `Ctrl+B i` | Entscheidungen: die Anfragen, die auf eine Entscheidung warten. Mit `↑`/`↓` eine wählen, dann erlaubt `a` sie einmal, `b` sperrt sie, `r` baut eine Regel (erst nach `Enter` geschickt); `Esc` kehrt zurück. |
| `Ctrl+B d` | Die Session im Hintergrund weiterlaufen lassen. |
| `Ctrl+B Ctrl+B` | Ein `Ctrl+B` an den Agenten schicken. |

Wartet eine Anfrage auf eine Entscheidung, klingelt die Glocke des Terminals einmal (`terminal.bell_on_hold =
false` schaltet das ab). Lässt Claude Code einen Rest einer Ansicht auf dem Bildschirm stehen,
zeichnet `Ctrl+L` in Claude Code neu.

## 3. Im Hintergrund weiterlaufen lassen

Die Session lässt sich auf zwei Wegen verlassen:

- `Ctrl+B d`. Der Befehl schreibt
  `The session keeps running in the background. Open it again: humanitl sandbox attach` und
  gibt das Terminal zurück.
- Das Terminalfenster schließen oder die SSH-Verbindung verlieren. Auch dann lässt `humanitl go`
  die Session weiterlaufen (`terminal.on_close = "detach"`, die Vorgabe; `"stop"` beendet die Session stattdessen).

Die Session läuft im Hintergrunddienst weiter. Prüfen von jedem Terminal aus:

```sh
humanitl sessions
```

Die erste Zeile sagt `open in no terminal`, solange kein Terminal sie offen hat. Anfragen, die der
Agent derweil schickt, warten auf eine Entscheidung in der App oder in der Ansicht „Entscheidungen" eines
Terminals, das sie wieder öffnet; läuft ihre Frist ab (`hold.timeout_secs`), werden sie gesperrt, nie erlaubt.

## 4. Wieder öffnen, in der App

```sh
humanitl app .
```

öffnet das Startfenster der Desktop-App mit diesem Ordner vorgewählt oder holt eine laufende App
nach vorn. Im Reiter „Projects" steht die Session unter „Running", markiert mit „No terminal
open"; „Open again" öffnet sie in der App mit ihrem Terminal und ihrer Warteschlange der Anfragen,
die auf eine Entscheidung warten.

Das Terminal geht auch: `humanitl go` im selben Ordner öffnet sie mit der Zeile `Opened the
running session in shop again` wieder, und `humanitl sandbox attach` geht aus jedem Ordner. Ein `go`, das
sie wieder geöffnet hat, stoppt die Session nie, was auch mit seinem Terminal geschieht.

Beenden lässt sich die Session, indem man Claude Code wie gewohnt verlässt, oder in der App auf
der Sandbox-Seite mit „Stop" und der Bestätigung „Stop the agent".

## 5. Aufräumen

**Änderungen.** Was mit dem Ordner geschah, hängt vom Ordnermodus des Erststart-Bildschirms ab.
Sagte seine Zeile der Vorgaben `Working copy`, hat der Agent in eine Arbeitskopie
geschrieben, nicht nach `~/shop`. Sagte sie `Direct into the project folder`, kann dieses System hier keine
Arbeitskopie halten (die Vorgabe `auto` fällt dann auf direktes Schreiben zurück, und der Start
nennt den Grund mit `SANDBOX_033`): Der Agent hat direkt nach `~/shop` geschrieben, und es gibt
nichts zu entscheiden. Wer Schreibzugriffe aus dem Ordner heraushalten muss, startet mit
`humanitl go claude --disposable` oder wählt unter „Customize…" `Working copy`; wo das System
das nicht kann, lehnt der Start mit `SANDBOX_030` ab, statt in den Ordner zu schreiben.

Endet eine Session mit Arbeitskopie an einem Terminal, listet der Befehl die Änderungen und fragt: `[a]pply all`, `[d]iscard all`, `[v]iew the diffs` oder für später behalten. Behaltene
Änderungen warten; der nächste `humanitl go` im Ordner fragt erneut, die App markiert das Projekt
mit „Changes waiting", und

```sh
humanitl sandbox changes --stat
humanitl sandbox apply      # oder: humanitl sandbox discard
```

entscheidet sie jederzeit.

**Aufgezeichnete Daten.** Jede Anfrage der Session ist mit ihren Bodies aufgezeichnet. Um das
Projekt aufzuräumen:

```sh
humanitl projects clean .
```

Der Plan umfasst die aufgezeichneten Anfragen mit ihren Bodies und, sofern dort keine Session
läuft und keine Änderungen warten, die dieses Aufräumen nicht verwirft, die gespeicherten Projekteinstellungen und den Registereintrag des
Ordners. Der Hintergrunddienst listet jeden Eintrag mit seiner Größe und was bleibt, und fragt `[y/N]`; nur
ein Ja löscht, und nur genau den gezeigten Plan. Noch wartende Änderungen gehen nur mit
`--include-waiting-changes` und sind dann endgültig verloren. In der App tut der Reiter „Clean up"
des Startfensters dasselbe. `humanitl projects forget .` entfernt die gespeicherten Projekteinstellungen und den
Registereintrag des Ordners (nicht, solange dort eine Session läuft oder Änderungen
warten) und behält die aufgezeichneten Anfragen; der nächste `go` dort zeigt
wieder den Erststart-Bildschirm.

Den Projektordner und das manipulationserkennbare Protokoll löscht nichts davon
([SECURITY, Aufräumen und Vergessen](../SECURITY.md#cleanup-and-forgetting-hum-533)).
