# Diagnose-Codes

Applies to: Humanitl 0.1

<!-- Erzeugt aus `daemon/crates/core-types/src/diagnostics/codes.rs`.
     Nicht von Hand ändern: `UPDATE_DIAG_DOCS=1 cargo test -p humanitl-core --test diag_docs` schreibt die Datei neu. -->

Jeder nicht-grüne Zustand trägt einen Code der Form `BEREICH_NNN`. Der Code steht in der
Meldung, in der Oberfläche und in `audit.jsonl`; er ist der kürzeste Weg von einer
Beobachtung zu ihrer Erklärung. Eine Nummer wird nie wiederverwendet, auch nicht nach dem
Entfernen eines Codes.

## Reservierte Bereiche

| Bereich | Präfix | Von | Bis | Wofür |
|---|---|---|---|---|
| `daemon` | `DAEMON` | 001 | 019 | 001-004 Start, Erreichbarkeit, Version des Hintergrunddienstes, 005-008 die Nutzer-Unit von `daemon install` (HUM-044), 009 Abschied (HUM-142), 010 Nutzersitzung, 011 Binaries aus dem `AppImage`, 012 `journalctl` (HUM-070), 013 der von systemd übergebene Socket (HUM-053), 014 `daemon uninstall` (HUM-077) |
| `ipc` | `IPC` | 001 | 009 | gRPC-Schnittstelle, Token, Aufrufe gegen den Zustand |
| `config` | `CONFIG` | 001 | 039 | 001-006 Datei, Schlüssel, Wertebereiche, 007-009 Profile (HUM-066), 010-012 Test-Wurzel und ihr Flag (HUM-087), 013 der Projektordner der Einrichtung (HUM-044), 017-018 Editor und Gruppenschlüssel (HUM-070), 019-020 der Zugangsschlüssel des Modells (HUM-140, Bereich dafür bis 029 erweitert), 021 die gespeicherten Modellserver (HUM-289), 022 der Server des Projekts (HUM-405), 023 ein entfallener Wert einer Einstellung (HUM-464), 024 die Wahl für dieses Projekt (HUM-532), 025 die Datenorte für `uninstall.sh` (HUM-550), 026-030 der Zustand des Schlüsselbunds (GitHub #334, Bereich dafür bis 039 erweitert) |
| `sandbox` | `SANDBOX` | 001 | 069 | 001-006 Launcher und Profil, 007 Bridge-Richtung, 010-012 Start-Fehler, 019 verweigerte Versuche ungemeldet (HUM-138), 020-025 /work-Härtung (HUM-043), 030-032 Arbeitskopie (HUM-350), 033 Vorgabe fällt auf direkt zurück (HUM-357), 034-036 und 048 Wahl des Backends, Untergrenze der Isolation und Zulassung (HUM-431), 037-040, 043 und 044 entfallen mit dem Podman-Backend (GitHub #297), 041 Sandbox einer früheren Session, 042 und 049 Einhängungen (HUM-437), 045-047 die Stufe „Eigener Kernel“ (HUM-464), 050 Dienstverwalter des Nutzers (HUM-434), 051 beschreibbare Erweiterung unter der Stufe „Eigener Kernel“ (HUM-466), 053 Start ohne Projektordner (HUM-532), 054 Aufräumplan in Gebrauch oder veraltet (HUM-533), 055 stummes vsock-Gerät der Stufe „Eigener Kernel“ (HUM-486), 056 Stufe der ersten Einrichtung startet hier nicht (GitHub #231), 057 entfallene Isolationsstufe (GitHub #297), 058 Sperre durch AppArmor (GitHub #343), 059 Verweis am Ziel einer Einhängung und 060 gescheiterter Startversuch der ersten Einrichtung (GitHub #346, Bereich dafür bis 069 erweitert) |
| `proxy` | `PROXY` | 001 | 019 | Anfragen, Caps, Protokoll, 010-011 Grenzen der Verbindung (HUM-120), 012-019 Entscheidungs-Proxy hinter Humanitl (HUM-511) |
| `tls` | `TLS` | 001 | 009 | CA, Zertifikate, Handschlag |
| `llm` | `LLM` | 001 | 019 | LLM-Endpunkt und seine Antworten, 009 der Zugangsschlüssel (HUM-140), 010-011 Inferenz bei einem Anbieter außerhalb dieses Rechners (HUM-516, Bereich dafür bis 019 erweitert) |
| `rules` | `RULES` | 001 | 019 | 001-008 Regeldatei und Muster, 009-011 Regelspeicher (HUM-027) |
| `findings` | `FINDINGS` | 001 | 009 | Detektoren für Secrets und personenbezogene Daten |
| `catalog` | `CATALOG` | 001 | 009 | Gebündelter Domain-Katalog und Rangliste |
| `terminal` | `TERM` | 001 | 009 | Terminal-Anbindung des Agenten |
| `recorder` | `RECORDER` | 001 | 009 | Datenbank und Blob-Speicher |
| `limits` | `LIMIT` | 001 | 009 | Budgets und Zeitgrenzen |
| `audit` | `AUDIT` | 001 | 009 | manipulationserkennbares Protokoll und Export |
| `doctor` | `DOCTOR` | 001 | 019 | Selbsttest der Installation |
| `cli` | `CLI` | 001 | 009 | Kommandozeile und ihre Vorbedingungen |
| `ui` | `UI` | 001 | 009 | Oberflaeche und was ihr die Arbeitsumgebung verweigert |
| `agent` | `AGENT` | 001 | 029 | 001-007 Agent-Adapter: Startkommando, Vorlagen, Vorprüfung vor dem Start; 008-029 isoliert installierte Agenten (ADR-0023, HUM-518 bis HUM-520) |
| `edit` | `EDIT` | 001 | 009 | Die bearbeitete Anfrage einer `AllowEdited`-Entscheidung (HUM-047) |
| `hold` | `HOLD` | 001 | 009 | Was eine Freigabe verweigert, obwohl ein Mensch sie wollte: 004 ein bestätigtes Geheimnis unter `hold.hard_block_checksum_secrets` (HUM-049); 001-003 sind nicht vergeben |
| `update` | `UPDATE` | 001 | 009 | Updates of Humanitl itself (HUM-382): asking GitHub for the latest release, the signed manifest, the download and the exchange of the app bundle |

## Codes

### Bereich `daemon`

#### DAEMON_001

Background service not reachable

**Auslöser.** Der Client findet keinen Socket oder kein Token unter dem Laufzeitpfad, oder die Verbindung dorthin scheitert. Oder Laufzeitverzeichnis und Token gehören nicht dem eigenen Konto, sind ein Symlink oder für Gruppe und Andere offen; dann liest der Client das Token nicht (HUM-212).

**Fix.** Ohne Unit richtet `InstallService` sie ein (`humanitl daemon install`); mit der Unit aus `daemon install` startet `CopyCommand` sie (`systemctl --user start humanitld.service`), mit dem Paket (Dienst und Socket, nicht aus einem `AppImage`) seinen Socket (`systemctl --user start humanitld.socket`); liegen Paket und Unit des Nutzers zugleich da, verdeckt diese das Paket, und `InstallService` räumt es auf. `humanitld` im Vordergrund ist der Weg für die Fehlersuche und steht in der Dokumentation, nicht im Vorschlag (HUM-189). Bei offenen Rechten `CopyCommand` mit `chmod go-rwx`; bei fremdem Besitzer oder Symlink kein Fix. Nur im `/tmp`-Rückfall `OpenUrl` auf die Anleitung, wie man ein eigenes `XDG_RUNTIME_DIR` unter dem Heimatverzeichnis für die ganze Anmeldung setzt (`docs/INSTALL.md`); es gilt nach einer neuen Anmeldung. Läuft die Kommandozeile als root, gibt es keinen dieser Vorschläge: Der Grund beginnt mit „Humanitl runs as root; start it as your own user“, denn der Hintergrunddienst gehört zum eigenen Konto.

#### DAEMON_002

Incompatible protocol version

**Auslöser.** Der Hintergrunddienst meldet eine andere Hauptversion des Vertrags als die Kommandozeile spricht.

**Fix.** `CopyCommand`: beide Seiten auf denselben Stand bringen.

#### DAEMON_003

Socket already in use

**Auslöser.** Auf dem Socket lauscht schon ein Hintergrunddienst, oder eine verwaiste Datei liegt darauf.

**Fix.** Kein Fix-Knopf: Der Text nennt die laufende Instanz und den Pfad.

#### DAEMON_004

Runtime directory or socket cannot be created

**Auslöser.** Das Laufzeitverzeichnis fehlt, ist nicht privat, lässt sich nicht anlegen, oder der Socket-Pfad ist länger als `sun_path` erlaubt.

**Fix.** Meist ohne Fix — der Text nennt Pfad und Grund; beim zu langen Pfad `SetEnv` für ein kürzeres `XDG_RUNTIME_DIR`. Gehört das Laufzeitverzeichnis einem anderen Konto oder ist es ein Symlink (HUM-212), ohne Fix; nur im `/tmp`-Rückfall `OpenUrl` auf die Anleitung, wie man ein eigenes `XDG_RUNTIME_DIR` unter dem Heimatverzeichnis für die ganze Anmeldung setzt (`docs/INSTALL.md`); es gilt nach einer neuen Anmeldung.

#### DAEMON_005

A foreign unit file is not overwritten

**Auslöser.** Unter dem Unit-Pfad liegt eine Datei, deren erste Zeile nicht die Marke von Humanitl trägt, oder etwas anderes als eine gewöhnliche Datei; mit dem Paket verdeckt sie dessen Unit. Oder die eigene Unit änderte sich zwischen Ansage und Verschieben (dann liegt sie womöglich unter `.bak`, der Befund sagt es).

**Fix.** `CopyCommand`, das die fremde Datei unter einen freien Namen beiseitelegt (`mv -n -- … .bak`); ein `--force` gibt es mit Absicht nicht.

#### DAEMON_006

Unit file cannot be written

**Auslöser.** Die Unit-Datei lässt sich nicht lesen, schreiben oder beiseitelegen (Rechte, Verzeichnis, Dateisystem, kein freier Name).

**Fix.** `CopyCommand` mit dem Pfad, sonst der Verweis auf die Dokumentation.

#### DAEMON_007

humanitld is not next to humanitl

**Auslöser.** Neben der laufenden Kommandozeile liegt kein `humanitld`, das die Unit starten könnte — oder der eigene Pfad ist gar nicht zu ermitteln.

**Fix.** `CopyCommand` mit `ls -l` auf den erwarteten Pfad; im zweiten Fall kein Fix.

#### DAEMON_008

systemd did not take the unit

**Auslöser.** `systemctl --user` hat die geschriebene Unit nicht übernommen oder nicht gestartet, oder die Unit wird aus einem anderen Verzeichnis geladen als dem, in das `humanitl` sie geschrieben hat.

**Fix.** `CopyCommand` mit `systemctl --user status humanitld`, dem Aufruf, der sagt, was systemd stört; wird die Unit aus einem anderen Verzeichnis geladen, `systemctl --user show -p UnitPath`.

#### DAEMON_009

Tasks cancelled on shutdown

**Auslöser.** Beim Beenden liefen nach der Frist noch Aufgaben des Hintergrunddienstes; der Prozess endet trotzdem.

**Fix.** Kein Fix für Nutzer: Der Text nennt die Frist; ein Bericht mit dem Log dieses Starts hilft weiter.

#### DAEMON_010

No systemd user session

**Auslöser.** `XDG_RUNTIME_DIR` fehlt, oder `systemctl --user` findet den Bus der Nutzersitzung nicht, und der Befehl braucht die Nutzersitzung.

**Fix.** `CopyCommand`: `loginctl enable-linger $USER`, damit die Nutzersitzung auch ohne Anmeldung steht. Als root endet jedes Unterkommando von `humanitl daemon` außer `install --print` vor dem ersten Schritt mit diesem Code, ohne Vorschlag: Der Grund beginnt mit „Humanitl runs as root; start it as your own user“, denn root hat keine Nutzersitzung für Humanitl, und `enable-linger` legte einen Dienst von root an.

#### DAEMON_011

Programs from the AppImage cannot be stored

**Auslöser.** `daemon install` aus einem `AppImage` kann Hintergrunddienst, Shim, Katalog und Profil nicht nach `~/.local/lib/humanitl/<version>.<stempel>/` kopieren oder `current` nicht umhängen, oder Katalog oder Profil fehlen im Bild.

**Fix.** `CopyCommand` mit `ls -ln` auf das Verzeichnis; der Text nennt den Grund. Fehlen Katalog oder Profil im Bild, `OpenUrl` auf die Veröffentlichungen: Nur ein vollständiges `AppImage` hilft.

#### DAEMON_012

journalctl not found

**Auslöser.** `humanitl daemon logs` findet kein `journalctl` im `PATH`.

**Fix.** `CopyCommand`: `sudo apt-get install systemd`, das Paket, das `journalctl` mitbringt.

#### DAEMON_013

Handed-over socket unusable

**Auslöser.** systemd übergibt per Socket-Aktivierung mehr als einen Socket, eine Nummer 3, die nicht offen ist, keinen lauschenden Unix-Stream-Socket, oder einen an einem anderen Pfad als `$XDG_RUNTIME_DIR/humanitl/daemon.sock`.

**Fix.** `CopyCommand`: `systemctl --user cat humanitld.socket` zeigt, worauf `ListenStream` zeigt.

#### DAEMON_014

Uninstall incomplete

**Auslöser.** `humanitl daemon uninstall` konnte den Dienst nicht abmelden oder eine Datei, die `daemon install` angelegt hat, nicht entfernen.

**Fix.** `CopyCommand` mit dem genauen `systemctl`-Aufruf, der scheiterte, sonst `ls -ld` auf den Pfad, der stehen blieb.

### Bereich `ipc`

#### IPC_001

Invalid token

**Auslöser.** Das Session-Token fehlt, ist unlesbar oder passt nicht zu dem des Hintergrunddienstes.

**Fix.** In der Kommandozeile `CopyCommand` mit `humanitld`, der das Token neu schreibt; im Hintergrunddienst ohne Fix.

#### IPC_002

Sending an edited version needs exactly one request

**Auslöser.** `AllowEdited` kam mit keiner oder mehr als einer Flow-Id.

**Fix.** Kein Fix: Ein bearbeiteter Anfrage-Rumpf gehört zu genau einem Fluss.

#### IPC_003

Request no longer waits for a decision

**Auslöser.** Der genannte Fluss wartet nicht mehr: entschieden, abgelaufen oder nie gehalten.

**Fix.** Kein Fix: Die Warteschlange zeigt den aktuellen Stand.

#### IPC_004

Invalid decision

**Auslöser.** Eine `Decide`-Anfrage ist in sich widersprüchlich, etwa ohne Entscheidung oder mit unbekanntem Fluss.

**Fix.** Kein Fix: Der Text nennt das Feld, das nicht stimmt.

#### IPC_005

Invalid rules request

**Auslöser.** Eine `Rules`-Anfrage verlangt etwas, das der Regelspeicher nicht tun kann, etwa eine mitgelieferte Regel zu löschen.

**Fix.** Kein Fix: Der Text nennt die Regel und den Grund.

#### IPC_006

Not available in this background service

**Auslöser.** Dieser Hintergrunddienst hat die Fähigkeit nicht, nach der gefragt wurde — keine Sandbox, keine Aufzeichnung, keine Endpunkt-Probe; oder er endet gerade und startet deshalb keine Sandbox mehr.

**Fix.** Kein Fix: Es ist eine Aussage über diesen Hintergrunddienst, nicht über die Anfrage. Endet er gerade, hilft ein neuer Start, sobald er wieder läuft.

#### IPC_007

Pause request without an operation

**Auslöser.** Eine `Intercept`-Anfrage nennt weder `status` noch `pause` noch `resume`; meist ein Client, der älter oder neuer ist als der Hintergrunddienst.

**Fix.** `CopyCommand` mit `humanitl intercept status`, das den Stand liest; sonst ohne Fix.

### Bereich `config`

#### CONFIG_001

Invalid configuration file

**Auslöser.** Eine Konfigurations- oder Profildatei ist nicht lesbar oder kein gültiges TOML.

**Fix.** Meist ohne Fix — der Text nennt Datei und Parserfehler; beim Start `ChangeSetting` auf das Vorgabeprofil.

#### CONFIG_002

Unknown key

**Auslöser.** Ein Schlüssel, ein Block oder ein Pfad steht in der Datei, den das Schema nicht kennt.

**Fix.** `ChangeSetting` auf den ähnlichsten Schlüssel, wenn es einen gibt und `humanitl config set` den Wert dort nimmt (HUM-507); sonst ohne Fix.

#### CONFIG_003

Value out of range

**Auslöser.** Ein Wert liegt außerhalb seines Bereichs, hat den falschen Typ, ein Profil hat die falsche Form, oder das Profil aus dem Repository setzt einen Schlüssel, der ihm nicht gehört.

**Fix.** `ChangeSetting` auf die Vorgabe, oder `-` für ein Feld ohne Vorgabe, wo es einen Schreibweg gibt und `humanitl config set` den Schlüssel kennt (HUM-507); beim Profil aus dem Repository bewusst keiner, ebenso bei einer Linker-Variablen in `sandbox.env` oder `[env]`: der Text nennt die Variable, die wegmuss.

#### CONFIG_004

Runtime directory is a fallback

**Auslöser.** `XDG_RUNTIME_DIR` fehlt, und der Hintergrunddienst weicht auf ein geteiltes Verzeichnis aus.

**Fix.** `SetEnv` für `XDG_RUNTIME_DIR`.

#### CONFIG_005

Outdated key

**Auslöser.** Ein Schlüssel steht in der Datei, der veraltet ist: entweder entfallen (`alias::RETIRED`) oder unter seinem alten Namen geschrieben.

**Fix.** Beim alten Namen `ChangeSetting` auf den heutigen; beim entfallenen kein Fix — es gibt keinen Nachfolger, die Zeile wird gelöscht.

#### CONFIG_006

Old and new key both set

**Auslöser.** Alter und neuer Name desselben Schlüssels stehen zugleich in der Datei.

**Fix.** Kein Fix: Der Text nennt beide; der neue gilt.

#### CONFIG_007

Profile from the repository belongs to another account

**Auslöser.** Das Profil aus dem Repository gehört einem anderen Konto als dem, das den Hintergrunddienst fährt.

**Fix.** Kein Fix: Es gilt weiter nur, was ein Projekt setzen darf.

#### CONFIG_008

Your profile hides a bundled one

**Auslöser.** Ein eigenes Profil verdeckt ein mitgeliefertes gleichen Namens und weicht davon ab.

**Fix.** `CopyCommand`, um beide zu vergleichen.

#### CONFIG_009

The project's profile choice does not apply

**Auslöser.** Das Projekt wünscht ein Profil, das es nicht wählen darf; ein anderes gilt.

**Fix.** `CopyCommand`, das den Wunsch des Projekts als Kommandozeilen-Schalter setzt — die Entscheidung bleibt beim Menschen.

#### CONFIG_010

Test root not usable

**Auslöser.** `resolver.test_ca` zeigt auf etwas, das keine brauchbare Wurzel ist.

**Fix.** `CopyCommand` zum Prüfen der Datei.

#### CONFIG_011

Test root and its flag do not match

**Auslöser.** Test-Wurzel ohne Flag oder Flag ohne Test-Wurzel: die beiden gehören zusammen.

**Fix.** Fehlt das Flag, `CopyCommand` mit dem Start samt `--allow-test-ca`; fehlt der Schlüssel, kein Fix, der Text nennt ihn mit einem Beispiel für den Pfad (HUM-507).

#### CONFIG_012

Test root without an absolute path

**Auslöser.** `resolver.test_ca` ist kein absoluter Pfad und hinge damit am Startverzeichnis des Hintergrunddienstes; schon das Laden der Konfiguration und `humanitl config set` lehnen ihn ab.

**Fix.** Kein Fix: Der Text verlangt einen absoluten Pfad und nennt ein Beispiel; den Pfad kennt nur der Mensch (HUM-507).

#### CONFIG_013

No project folder chosen

**Auslöser.** Niemand hat einen Projektordner gewählt; der Client meldet es, nicht der Hintergrunddienst.

**Fix.** Kein Fix-Knopf: Der Ordner wird im Setup gewählt.

#### CONFIG_014

Setting cannot be changed through the background service

**Auslöser.** `SetConfig` bekommt einen Schlüssel außerhalb des Formulars oder eine Variable unter `sandbox.env`, deren Wert nicht das Zertifikat in der Sandbox ist.

**Fix.** Kein Fix: Der Text nennt, was angenommen wird; alles andere steht von Hand in `config.toml` (`humanitl config edit`).

#### CONFIG_015

config.toml not written

**Auslöser.** `config.toml` ließ sich nicht ändern, ohne mehr als den einen Wert zu ändern, oder nicht schreiben; sie ist unberührt.

**Fix.** Kein Fix: Der Text nennt die Zeile, die von Hand in den Block `[sandbox.env]` gehört.

#### CONFIG_016

Fixed name mappings set

**Auslöser.** `resolver.overrides` beantwortet die genannten Namen aus der Konfiguration, statt zu fragen; der Verkehr geht an die Adresse, die dort steht.

**Fix.** `ChangeSetting` auf eine leere Tabelle (`{}`), wenn die festen Adressen nicht gemeint waren.

#### CONFIG_017

No editor found

**Auslöser.** Weder `$VISUAL` noch `$EDITOR` ist gesetzt und weder `nano` noch `vi` liegt im `PATH`, oder der genannte Editor startet nicht.

**Fix.** `SetEnv`: `EDITOR=nano`.

#### CONFIG_018

Key is a group

**Auslöser.** `humanitl config set` bekommt einen Pfad wie `hold`, unter dem weitere Schlüssel stehen, statt eines einzelnen Werts.

**Fix.** `CopyCommand`: `humanitl config get <gruppe>` zeigt die Schlüssel darunter.

#### CONFIG_019

Access key not in the system keyring

**Auslöser.** Beim Hinterlegen des Zugangsschlüssels antwortet der Schlüsselbund des Systems nicht (Secret Service, unter macOS das Keychain über `/usr/bin/security`), und der Schlüssel liegt im `0600`-Rückfall unter `$XDG_DATA_HOME/humanitl/keys`.

**Fix.** `CopyCommand`: fehlt unter Linux `secret-tool`, bringt es `sudo apt-get install libsecret-tools`; ist es da und kein Schlüsselbund antwortet, `sudo apt-get install gnome-keyring`; unter macOS entsperrt `security unlock-keychain` den Schlüsselbund; danach `humanitl llm key set` erneut. Taugt der Schlüssel selbst nicht für `security`, gibt es keinen Vorschlag.

#### CONFIG_020

Access key not changed

**Auslöser.** `LlmKey(Set)` oder `LlmKey(Clear)` bekommt einen Schlüssel, der keiner ist (leer, kürzer als 16 Zeichen, länger als 4096 Bytes, mit Leerraum), eine Anfrage ohne Operation, oder weder Schlüsselbund noch Datei lassen sich schreiben oder löschen.

**Fix.** Bei einem zu kurzen Schlüssel `openssl rand -hex 24` zum Kopieren, für einen lokalen Server mit selbst gewähltem Schlüssel; sonst nennt der Text den Grund, und ein Schlüssel ohne Leerraum oder ein beschreibbares Datenverzeichnis behebt ihn.

#### CONFIG_021

Model servers not changed

**Auslöser.** `LlmServers` oder `humanitl llm server` bekommt einen ungültigen, doppelten oder unbekannten Namen, einen Endpunkt, der keiner ist, oder soll den aktiven Server ohne Nachfolger oder während einer Session entfernen; `LlmKey` trifft einen Server, der sich beim Ablegen geändert hat oder dessen Verweis ein anderer trägt; `SetConfig` nennt einen Server, der nicht mehr aktiv ist; oder beim Laden gibt es keinen gültigen aktiven Server, einen geteilten Verweis oder einen Endpunkt, der nicht vom aktiven Server kommt; oder `llm.server` aus Session, Projekt oder Profil nennt einen Server, der nicht gespeichert ist, und die Session startet nicht (HUM-400).

**Fix.** `CopyCommand`: `humanitl llm server ls` zeigt die Namen; beim Entfernen des aktiven Servers `--use NAME` mit dem Nachfolger; bei einem nicht gespeicherten `llm.server` `humanitl llm server add NAME URL`, oder den Schlüssel an der genannten Stelle entfernen.

#### CONFIG_022

Server of the project not confirmed

**Auslöser.** `.humanitl/profile.toml` im Projektordner nennt mit `llm.server` einen gespeicherten Server, der nicht der Standard ist, und für diesen Ordner und diesen Server liegt keine Bestätigung vor. Die Session startet nicht; kein Endpunkt bekommt einen Schlüssel.

**Fix.** `CopyCommand` mit `humanitl llm server confirm NAME --project ORDNER`; die App fragt beim Start einmal nach. Wer den Server nicht will, entfernt `llm.server` aus `.humanitl/profile.toml`.

#### CONFIG_023

Setting value retired

**Auslöser.** `humanitl config set` or the settings tried to store `podman` in `sandbox.backend`. That isolation level was removed: it shared the kernel of this computer like bubblewrap and added a choice without a stronger boundary. Nothing was written.

**Fix.** `ChangeSetting` on `sandbox.backend` with the backend of this system by name, or the one of the isolation level "Own kernel" when `sandbox.min_isolation` is `kernel`; `CopyCommand` with `humanitl sandbox backends` where this system has none that meets it.

#### CONFIG_024

Setting for this project not allowed

**Auslöser.** The setting level This project is the per-project layer the background service keeps on the host, written only through `Projects.save_choice`. It may carry exactly the keys of the first-start screen (`agent.adapter`, `sandbox.mode`, `sandbox.work_mode`, `sandbox.backend`, `sandbox.min_isolation`, `hold.ask_mode`, `llm.server`, `sandbox.profile`); it may not lower `sandbox.min_isolation` below what `config.toml`, a profile or the profile from the repository require, and it may not set a value a company lock locks. The sentence names the key; nothing was saved, or the start stopped.

**Fix.** Save the choice again without the named key (`Projects.save_choice`), or raise `sandbox.min_isolation` instead of lowering it; a locked value is decided by the policy.

#### CONFIG_025

Data location not printable

**Auslöser.** A data location comes from `XDG_CONFIG_HOME`, `XDG_DATA_HOME` or `HOME`, and one of them holds a line break or another control character. `humanitl config paths` prints one location per line, and `uninstall.sh --purge` deletes exactly the locations it reads there; such a path would split into rows that name other directories. Nothing was printed.

**Fix.** Set the variable the sentence names to a path without control characters, then run the command again. No fix action: the right path is known only to the person.

#### CONFIG_026

System keyring locked

**Auslöser.** The system keyring (Secret Service) answers, and its login keyring is locked and was not unlocked: `secret-tool lookup` ends without the entry, and `secret-tool search` without `--unlock` names the entry and says that it cannot get the secret of a locked object; storing ends with "Cannot create an item in a locked collection"; `secret-tool clear` ends with 1 and leaves the entry. On a desktop with a password window (`gcr-prompter`) the keyring asks there instead; a window that nobody answers is `CONFIG_030`. A status, a probe and `humanitl doctor` never open the window: they ask `secret-tool search` first and report the locked entry. On macOS `/usr/bin/security` ends with 36 ("User interaction is not allowed") when the login Keychain is locked and no window may ask. Under this code the keyring took nothing in: a session reads no key, the key of the encrypted credential files stays where it is and nothing is changed; after removing a key from the file, an earlier entry that stays in the locked keyring is named as a warning.

**Fix.** `CopyCommand` with the program that unlocks the keyring on this desktop, only when it is in the search path: `kwalletmanager6` or `kwalletmanager5` on KDE, otherwise `seahorse`. Without one, the sentence says to unlock the keyring with the keyring program of the desktop. On macOS `security unlock-keychain`. For an earlier entry that stays, `secret-tool clear service humanitl account NAME`. Never `humanitl llm key set`: the entry is still there.

#### CONFIG_027

System keyring without a login keyring

**Auslöser.** The system keyring (Secret Service) answers, and storing ends with the path /org/freedesktop/secrets/collection/login, in English "Object does not exist at path" and in the language of gnome-keyring on other systems: there is no login keyring, and gnome-keyring could not show the window in which a person chooses the password of a new one. Under this code the keyring took nothing in: switching on the encryption of the credential files of the isolated installation refuses, and the files stay as they are. An access key goes to a file instead and says so with `CONFIG_029`.

**Fix.** None as an action: the sentence names the step. Create the login keyring with the keyring program of the desktop (on a desktop with a password window, the next attempt opens the window for a new one), or leave the encryption of the credential files off.

#### CONFIG_028

System keyring locked, key stored in a file

**Auslöser.** Storing an access key or the token of a sign-in found the system keyring locked, or the keyring asked for its password in a window that nobody answered within 120 s. The key is stored in the fallback file of this account instead (`$XDG_DATA_HOME/humanitl/keys/NAME.key`, mode 0600), and the sentence names the file. An earlier entry of the same name that stays in the locked keyring is named too; it is no longer used.

**Fix.** `CopyCommand` with the program that unlocks the keyring on this desktop, only when it is in the search path (`kwalletmanager6`, `kwalletmanager5` on KDE, otherwise `seahorse`). Storing the key again after unlocking moves it into the keyring and removes the file.

#### CONFIG_029

No login keyring, key stored in a file

**Auslöser.** Storing an access key or the token of a sign-in found no login keyring in the system keyring, and no window could ask for the password of a new one. The key is stored in the fallback file of this account instead (`$XDG_DATA_HOME/humanitl/keys/NAME.key`, mode 0600), and the sentence names the file.

**Fix.** None as an action. Once the desktop has a login keyring, storing the key again moves it there and removes the file.

#### CONFIG_030

System keyring did not answer in time

**Auslöser.** A call to the system keyring (Secret Service) ran into its time limit. Most likely the keyring asked for a password in a window that nobody answered, to unlock it or to create its login keyring; the session bus or the keyring may also not run. Where a person stores or removes something (an access key, the token of a sign-in, switching on the encryption of the credential files) Humanitl waits up to 120 s for that window, elsewhere 20 s. Whether an entry lies there is not known under this code: nothing was read, the keyring took nothing in, and nothing was changed. An access key that could not be stored goes to a file instead and says so with `CONFIG_028`. As a warning after a removal, it says that an entry which is no longer used may still lie there.

**Fix.** After a removal, `CopyCommand` with `secret-tool clear service humanitl account NAME`. Otherwise none as an action: answer the window at the next try, otherwise check that the session bus and the keyring run. Never `humanitl llm key set`: nobody knows that the entry is missing.

### Bereich `sandbox`

#### SANDBOX_001

Sandbox tool not found

**Auslöser.** `bwrap` liegt nicht im `PATH` des Hintergrunddienstes.

**Fix.** `CopyCommand` mit dem Installationsbefehl.

#### SANDBOX_002

Sandbox tool too old

**Auslöser.** Das gefundene `bwrap` ist älter als die Mindestversion des Starters.

**Fix.** `CopyCommand` mit dem Installationsbefehl.

#### SANDBOX_003

User namespaces not allowed

**Auslöser.** Unprivilegierte User-Namespaces sind auf diesem Kernel abgeschaltet.

**Fix.** `CopyCommand` mit dem `sysctl`-Aufruf.

#### SANDBOX_004

Isolation check failed

**Auslöser.** Der Isolations-Check ist fehlgeschlagen; welche der drei Garantien, sagt sein eigener Code.

**Fix.** Kein Fix: Der Start wird abgebrochen.

#### SANDBOX_005

Project folder not writable

**Auslöser.** Der Projektordner fehlt, ist kein Verzeichnis, ist kein absoluter Pfad, oder er ist bei `rw` nicht beschreibbar.

**Fix.** Beim nicht beschreibbaren Ordner `RemountReadOnly`; sonst kein Fix.

#### SANDBOX_006

Mount not allowed

**Auslöser.** Ein Profil, der Proxy-Socket oder ein Agent-Adapter will einen Pfad einhängen, den die Mount-Regeln verbieten.

**Fix.** Beim Projektordner `EditSetting` auf `sandbox.work_dir` (bis HUM-507 ein `ChangeSetting` mit leerem Wert), die Oberfläche bietet die Ordnerauswahl an; sonst kein Fix, der Text nennt Pfad und Regel.

#### SANDBOX_007

Unknown bridge direction

**Auslöser.** Ein Profil nennt eine Brücken-Richtung, die es nicht gibt.

**Fix.** Kein Fix: Erlaubt ist heute nur `in`.

#### SANDBOX_010

Unexpected launcher arguments

**Auslöser.** Die Argumentliste des Starters passt nicht zu dem, was der Launcher erwartet.

**Fix.** `ChangeSetting` auf ein Profil, dessen Argumentliste passt; im Escape-Starter ohne Fix.

#### SANDBOX_011

Placeholder cannot be created

**Auslöser.** Ein Platzhalter oder Verzeichnis für die Session lässt sich nicht anlegen, oder der Schnappschuss des Projekts kann nicht gelesen werden.

**Fix.** Meist ohne Fix — der Text nennt Pfad und Fehler; fehlt der Shim, `CopyCommand` zum Bauen.

#### SANDBOX_012

Invalid launcher command line

**Auslöser.** Die Kommandozeile des Starters ist ungültig, ein Plan wurde zweimal gestartet, oder der wartende Thread ist gescheitert.

**Fix.** Kein Fix: Der Fehler liegt im Starter oder im Plan, nicht in einer Einstellung.

#### SANDBOX_013

Isolation check without a report

**Auslöser.** Der Shim hat keinen vollständigen Bericht geliefert; die drei Garantien sind damit unbelegt.

**Fix.** Kein Fix: Der Start wird abgebrochen.

#### SANDBOX_014

Isolation check 1: a network interface exists

**Auslöser.** Check 1: In der Sandbox steht mehr als `lo` als Netzwerkschnittstelle.

**Fix.** Kein Fix: Der Hintergrunddienst beendet die Sandbox.

#### SANDBOX_015

Isolation check 2: more than one socket

**Auslöser.** Check 2: In der Sandbox steht mehr als der eine erlaubte Unix-Socket.

**Fix.** Kein Fix: Der Hintergrunddienst beendet die Sandbox.

#### SANDBOX_016

Isolation check 3: seccomp not in effect

**Auslöser.** Check 3: Der seccomp-Filter ist nicht aktiv oder lässt zu viel durch.

**Fix.** Kein Fix: Der Hintergrunddienst beendet die Sandbox.

#### SANDBOX_020

Masked path released

**Auslöser.** Ein Profil hebt eine Maske auf; der Agent darf den Pfad lesen und schreiben.

**Fix.** Kein Fix: Es ist eine Aussage über das gewählte Profil.

#### SANDBOX_021

Kernel without openat2

**Auslöser.** Der Kernel kennt `openat2` nicht; der Projektordner wird mit `openat` und `O_NOFOLLOW` gelesen.

**Fix.** Kein Fix: Die Prüfung läuft, nur langsamer und mit weniger Garantie.

#### SANDBOX_022

Symlink points out of the project

**Auslöser.** Der Agent hat einen Symlink angelegt, der aus dem Projekt hinauszeigt.

**Fix.** Kein Fix: Der Bericht nennt Ziel und Quelle.

#### SANDBOX_023

Possible secrets in the project

**Auslöser.** Im Projekt stehen nach der Session Zeichenketten, die wie Geheimnisse aussehen.

**Fix.** Kein Fix: Der Bericht nennt Datei und Fundzahl.

#### SANDBOX_024

Snapshot cut short

**Auslöser.** Ein Budget hat den Schnappschuss des Projekts vorzeitig beendet.

**Fix.** Kein Fix: Der Bericht sagt, welcher Teil gekürzt ist.

#### SANDBOX_025

Written into the project without a mask

**Auslöser.** Der Agent hat unter einen maskierten Pfad geschrieben, der im Projekt nicht existierte.

**Fix.** Kein Fix: Der Bericht nennt die Dateien.

#### SANDBOX_026

A file in the project that this computer runs

**Auslöser.** Der Agent hat Dateien geschrieben, die dieser Rechner von sich aus ausführt (Hooks, Build-Dateien).

**Fix.** Kein Fix: Der Bericht nennt die erste davon.

#### SANDBOX_027

No summary for this session

**Auslöser.** Zu dieser Sandbox ist keine Zusammenfassung aufgezeichnet.

**Fix.** Kein Fix: Entweder lief sie hier nie, oder die Session hat keine hinterlassen.

#### SANDBOX_028

Changed file not scanned

**Auslöser.** Geänderte Dateien wurden nicht nach Geheimnissen durchsucht, weil ein Budget zuschlug.

**Fix.** Kein Fix: Der Bericht nennt Zahl und erste Datei.

#### SANDBOX_029

Sandbox ended only after the deadline

**Auslöser.** Der Agent hat `SIGTERM` nicht beantwortet, und nach der Frist folgte `SIGKILL`; oder danach lag kein Exit-Status vor.

**Fix.** Kein Fix, wenn `SIGKILL` gewirkt hat oder nur der Status ausblieb; lebt der Prozess weiter, nennt der Text `ps -o stat= -p <pid>`.

#### SANDBOX_019

Refused connection attempts are not reported

**Auslöser.** Der Kernel hat dem Filter des Agenten keinen Zuhörer gegeben; verweigert wird weiter mit `EPERM`, gezählt und gemeldet wird nichts.

**Fix.** Kein Fix-Knopf: Der Text nennt den errno; `EBUSY` heißt, dass Humanitl selbst in einer Umgebung mit eigenem seccomp-Zuhörer läuft.

#### SANDBOX_030

Working copy not possible

**Auslöser.** The start asked for a working copy, and one of its conditions is missing: bubblewrap 0.11 or newer, a runtime directory on tmpfs, a writable view of the project folder, or no changes of an earlier session with a working copy still pending. On macOS the project must be clonable: an APFS volume shared with the runtime directory and every file readable. A container-engine backend has no working copy at all: the engine resolves the project path itself, so its lower layer cannot be tied to the checked folder.

**Fix.** `CopyCommand` with the install command for a newer bubblewrap, `ChangeSetting` on `sandbox.work_mode` = `rw`, `SetEnv` for `XDG_RUNTIME_DIR` = `/run/user/<uid>`, `CopyCommand` with `humanitl sandbox changes` for pending changes, on macOS `ChangeSetting` on `sandbox.mode` = `direct`, or under a container-engine backend `ChangeSetting` on `sandbox.backend` to a backend that has one.

#### SANDBOX_031

Change from a working copy not applied

**Auslöser.** Applying the changes of a session with a working copy stopped at a path: the project file changed since the start, the change is not something Humanitl writes to the host (a symbolic link out of the project, a device, FIFO or socket), a parent in the project is a symbolic link now, there are no pending changes, or the write failed.

**Fix.** `CopyCommand` with `humanitl sandbox apply --overwrite` after a look at the conflicting file, `CopyCommand` with `humanitl sandbox apply` and a smaller selection, or `CopyCommand` with `humanitl sandbox discard`.

#### SANDBOX_032

Working copy full

**Auslöser.** The changes of a session with a working copy grew over the cap of the upper layer in RAM (bytes or entries), and the background service stopped the sandbox so the agent cannot fill the memory.

**Fix.** No fix for the session; the changes so far wait under `humanitl sandbox changes`. A task that needs more space runs without `--disposable`.

#### SANDBOX_033

Working copy not available, writing directly

**Auslöser.** The default `sandbox.mode = "auto"` asks for a working copy where the system allows one, and this system does not: bubblewrap is older than 0.11, the runtime directory is not on tmpfs, the project folder is mounted read-only, or on macOS the project cannot be cloned. This session writes to the project folder directly.

**Fix.** The fix of the cause (install command for a newer bubblewrap, `SetEnv` for `XDG_RUNTIME_DIR`, `ChangeSetting` on `sandbox.work_mode` = `rw`, `ChangeSetting` on `sandbox.backend` to a backend with a working copy under a container-engine backend), or `sandbox.mode = "direct"` to choose direct mode and silence this notice.

#### SANDBOX_034

Selected sandbox backend not available

**Auslöser.** `sandbox.backend` (from `config.toml`, a profile, the environment or the start of a session) names a backend this build or this system cannot run, for example `seatbelt` on Linux. The start stops; it never takes another backend instead.

**Fix.** `ChangeSetting` on `sandbox.backend` = `auto`, the backend of this system.

#### SANDBOX_035

Sandbox backend below the isolation floor

**Auslöser.** The backend chosen by `sandbox.backend` isolates at a lower level than `sandbox.min_isolation` demands. The floor is the strictest value of all layers; the profile from the repository may raise it but never lower it.

**Fix.** `CopyCommand` with `humanitl config get --origin sandbox.min_isolation`, which names the layer that set the floor. Lowering it there, or choosing a backend that reaches it, is the person's decision; there is no button for it.

#### SANDBOX_036

Sandbox profile requires another backend

**Auslöser.** The sandbox profile requires the backend it names under `[sandbox] backend`, and the configuration chose a different one. The start stops; the profile does not override the choice, and the choice does not override the profile.

**Fix.** `ChangeSetting` on `sandbox.backend` with the backend of the profile when that one is admitted; otherwise choose a sandbox profile without a fixed backend (`sandbox.profile`).

#### SANDBOX_048

Sandbox backend not admitted yet

**Auslöser.** `sandbox.backend` names an isolation level that is not admitted yet. A backend becomes selectable only after its mount check and the escape suite against it are green in CI; until then every start refuses it, whether it comes from `config.toml`, the environment, a profile or the start of a session.

**Fix.** `ChangeSetting` on `sandbox.backend` = `auto`, the admitted backend of this system.

#### SANDBOX_041

Sandbox of an earlier session found

**Auslöser.** A sandbox of the isolation level "Own kernel" outlived its session, for example after a crash of the background service: its unit still ran or its runtime directory was still there. The background service removes what is left when it starts; the sentence says whether that worked.

**Fix.** None when it was removed; otherwise `CopyCommand` with the command that removes it by hand.

#### SANDBOX_042

Mounted folder is not the checked one

**Auslöser.** Inside the sandbox, the project folder, an entry of `mounts.ro`, `mounts.extra_ro`, `mounts.extra_rw` or the agent program has another device and inode than the one the launcher opened and checked. The folder was swapped between the check and the mount, for example renamed and replaced. The agent did not start; the sentence names the path, the expected and the found pair.

**Fix.** `EditSetting` on `sandbox.work_dir`, the folder choice: check who replaced the named path since the plan, and start the session again once the folder is the one you chose. A folder that keeps changing (a mount point that is mounted while the session starts) cannot be a mount source.

#### SANDBOX_049

Mount table differs from the plan

**Auslöser.** The shim compared the mounts inside the sandbox with the table the launcher planned, entry by entry with type, source, read-only and the flags `nosuid`, `nodev` and `noexec`, and found a difference: an extra mount, a missing one, or a second mount stacked onto a planned one. The agent did not start; the sentence names the missing and the extra entries.

**Fix.** The sentence names each extra mount point. Another backend does not help: the sandbox takes such a mount from the mount namespace it starts in. When the mount is the cover that `ProtectKernelModules` in the service unit of the background service of Humanitl 0.4.0 lays over `/usr/lib/modules` (the background service runs as a service and sees a mode `000` directory there, HUM-529): with the package, update it and run `systemctl --user daemon-reload && systemctl --user restart humanitld.service` (`CopyCommand`); without the package (archive, AppImage), `InstallService` (`humanitl daemon install`). Otherwise `OpenUrl` to this entry; find what mounts at the named point and report the sentence.

#### SANDBOX_050

User service manager unreachable

**Auslöser.** The isolation level "Own kernel" starts the micro VM as a transient unit of the user's service manager instead of loosening the hardening of the background service. That manager did not answer, is older than systemd 254, or `systemd-run` or `systemctl` is missing. The start stops and never takes another backend.

**Fix.** `CopyCommand` with `systemctl --user status`, which shows whether the user's service manager runs and answers.

#### SANDBOX_045

Own kernel: prerequisite missing

**Auslöser.** The isolation level "Own kernel" starts a micro VM with a guest kernel of its own and needs on this host: `/dev/kvm` readable and writable for this user, the machine emulator with the machine type and vsock device it uses, the file system server of the guest with `--readonly`, `--fd` and `--cache`, the vsock device with `--uds-path` and `--groups`, bubblewrap with `--bind-fd` and `--size`, a readable kernel image with virtiofs built in (`CONFIG_VIRTIO_FS=y` in the configuration beside the image, `config-<release>` beside `vmlinuz-<release>`) and the module directory of that kernel. The background service must also be able to inspect the processes of a session before it starts; under the installed service unit it cannot yet, and the sentence says so (#309). The sentence begins with everything that is missing and what to do, the reasons follow after "Details", and `humanitl doctor` has one line per prerequisite with its reason. Nothing starts. A refused start also names what to change to start at a lower level, and where, or that only the company can allow one, and `humanitl doctor` does the same while the settings ask for this level.

**Fix.** One `CopyCommand` that installs every missing package and runs the other commands needed, such as the one that adds this user to the group `kvm`; a restart that is needed as well is named in the sentence, never part of the command. It appears only when this distribution has every package in a version that works: the vsock device is in Debian from 14 on, in Ubuntu from 26.10 on and in Fedora, not in Debian 13, Arch or openSUSE. Where one is missing there, the sentence says that this level cannot be used on this version of the system, and there is no command; on a distribution Humanitl does not know, the sentence says so and names the packages. A program the settings name gets no install command either. Or, for a configured kernel image that is not there, `ChangeSetting` that removes `sandbox.qemu.kernel` (`-`, the running kernel's); where only the person knows the right path, the sentence names the setting and there is no fix (HUM-507). When the running kernel's image or modules are gone while those of another kernel are installed, an upgrade removed its package: `CopyCommand` with `systemctl reboot` into an installed kernel, since installing the package again changes nothing. When the module directory is hidden from the background service (its service unit of Humanitl 0.4.0 set `ProtectKernelModules`, HUM-529): with the package, update it and run `systemctl --user daemon-reload && systemctl --user restart humanitld.service` (`CopyCommand`); without the package (archive, AppImage), `InstallService` (`humanitl daemon install`).

#### SANDBOX_046

Own kernel: door not set up

**Auslöser.** The only way out of the micro VM is one vsock port that the background service forwards to the proxy socket of the session. The vsock device process of the session did not come up, or the background service could not open its one listener behind it. The session does not start.

**Fix.** No automatic fix; the sentence names the step that failed. `humanitl doctor` checks the prerequisites of the isolation level "Own kernel".

#### SANDBOX_047

Host check of the virtual machine failed

**Auslöser.** After the start the background service checks the processes of the session from the host: each sees only `lo`, the monitor holds only the descriptors of the plan, and the runtime directory of the session holds only the declared sockets. One of these did not hold; the session was stopped.

**Fix.** No automatic fix; the sentence names what was found. `ChangeSetting` on `sandbox.backend` = `auto` and report the sentence.

#### SANDBOX_051

Writable extension not possible at the isolation level "Own kernel"

**Auslöser.** The sandbox profile lists folders under `mounts.extra_rw`, and the backend is the isolation level "Own kernel". Its guest gets the folders of the host through a read-only share of the root and one writable share for the project at `/work`; a writable extension would be another writable way to the host that nothing reviews. The start stops instead of mounting the folder read-only without saying so.

**Fix.** `ChangeSetting` on `sandbox.backend` = `auto` for a session that needs the folder writable; otherwise move the entry from `mounts.extra_rw` to `mounts.extra_ro` in the sandbox profile, or put the folder into the project.

#### SANDBOX_052

Own kernel: limits cannot be enforced

**Auslöser.** The unit of a kernel-level session binds at most a fixed amount of memory and a fixed number of processes and threads (`MemoryMax`, `MemorySwapMax`, `TasksMax`), and the cgroup v2 controllers `memory` and `pids` are not delegated to the user's service manager, its cgroup cannot be read, or the running unit's cgroup does not carry the planned `memory.max`, `memory.swap.max` and `pids.max` (a slice in between withholds a controller). systemd would ignore the limits without saying so; a session without its limits does not start, and the agent never runs.

**Fix.** `CopyCommand` with the systemd drop-in that delegates `cpu`, `cpuset`, `io`, `memory` and `pids` to user sessions, then a new login.

#### SANDBOX_053

Start without a project folder

**Auslöser.** The start names no project folder: the request carries no `work_dir`, and `sandbox.work_dir` names none. The background service does not take its own working directory or the home directory instead, because a launcher of the desktop starts it there and the agent would see a folder nobody chose. Nothing started, and the project register has no entry for it.

**Fix.** Choose a folder: open the start window of the app (`humanitl app`), run `humanitl go` or `humanitl run` inside the project folder, or pass `--work DIR`; `CopyCommand` with `humanitl run --work <dir>`.

#### SANDBOX_054

Cleanup plan in use or out of date

**Auslöser.** Cleanup deletes only a plan the background service listed item by item and a person confirmed. `Projects.cleanup` computes the plan again in the deleting transaction and compares its digest, which binds the identity and version of every item (session and flow ids, blob hashes, the id of the waiting layer, project id with version, the hash of the settings for this project). A difference, a running session or changes that wait without the explicit choice stop it, and nothing is deleted. The project folder and the tamper-evident log are never part of a plan.

**Fix.** Show the plan again (`humanitl projects clean` or `humanitl projects forget`) and confirm the new one; stop the running session first (`humanitl sandbox stop`), or decide the waiting changes (`humanitl sandbox changes`, `apply`, `discard`) or include them explicitly with `--include-waiting-changes`.

#### SANDBOX_055

Own kernel: vsock device silent

**Auslöser.** The background service reaches the guest of the isolation level "Own kernel" only through the vsock device of the session. The guest had said on the door that it listens, a line that travels through the device's queues, and then a `CONNECT` of the background service to the guest's report port got no answer at all for ten seconds; a working device answers within milliseconds, with `OK` or a refusal. Version 0.3.0 of the vsock device program behaves like this after its event thread has ended (a request that reached it while the guest's driver was still setting up its queues; fixed in the upstream repository after 0.3.0); the process lives on and answers nothing. Without the report the guarantees are unproven, and the session does not start. A guest kernel that hangs right after its ready line looks the same from the host; the sentence names the stage and the time waited.

**Fix.** No automatic fix: start the session again. If it repeats, install a vsock device program newer than 0.3.0, or point the setting of the isolation level "Own kernel" that names it at a build from the upstream repository that carries the fix, and report the sentence.

#### SANDBOX_056

Setup cannot finish with this isolation level

**Auslöser.** The first-run setup was to be finished with an isolation level that no sandbox backend of this computer can start right now. Either no backend offers this level here (the kernel policy exists only on macOS), or every backend that does lacks something; the sentence names the level and, where there is one, what the backend lacks. Or the person chose a lower level than the settings ask for: the setup never lowers a setting, and the sentence says where to change it. No isolation setting was changed: the lowest isolation level stays as it was, and the setup counts as not finished.

**Fix.** `CopyCommand` with `humanitl doctor`, which names every requirement of the level on this computer; or choose a level the setup marks as available here. For a level below the settings the step changes every value that asks for more, where one command does.

#### SANDBOX_057

Isolation level was removed

**Auslöser.** The settings still choose the Podman isolation level, which this version no longer has: it shared the kernel of this computer like bubblewrap and added a choice without a stronger boundary. The session does not start until a person has chosen again, because Humanitl never moves a saved choice to another isolation level on its own. The sentence names where the choice is stored.

**Fix.** `ChangeSetting` on `sandbox.backend`: the backend of this system, bubblewrap on Linux and the same level as before, or `qemu` for "Own kernel", the stronger one and the only one that meets `sandbox.min_isolation = "kernel"`. `SetEnv` when an environment variable holds the old value; `CopyCommand` with `humanitl settings --project` and the folder when the project's own setting holds it, and with a command that shows or removes the old value where this system has no level the settings allow, or where a leftover runtime from the environment asks for an own kernel; `ChangeSetting` on `sandbox.profile` when a sandbox profile requires it.

#### SANDBOX_058

AppArmor blocks the sandbox

**Auslöser.** This system gives user namespaces only to programs with an AppArmor profile (`kernel.apparmor_restrict_unprivileged_userns = 1`, the default since Ubuntu 23.10), and the sandbox needs one. The .deb package installs and loads a profile for the programs of Humanitl and what they start. It is missing, turned off or not loaded here, or Humanitl was installed without root (archive, AppImage) and nobody could load one. The background service runs, but no session starts.

**Fix.** `CopyCommand` that loads the profile of the package, or, for an installation without root, writes one for these programs and what they start; the line shows the whole profile. The profile keeps the restriction for programs that do not go through Humanitl. A program that already runs in the same account can reach the right through Humanitl; it gives no root and no way out of a sandbox. Programs in a folder of the person can also be replaced by another program of that account; the files of the package belong to root. Turning the restriction off for the whole system is offered only where AppArmor does not know the rule.

#### SANDBOX_059

Mount target is a link on this computer

**Auslöser.** The sandbox would mount a file or folder onto a path that is a link on this computer, and it cannot follow that link safely, so no sandbox started. The sentence names the path and where the link leads. Either a file or folder of the project is a link whose mask cannot be placed: it leads to the project folder itself or to a folder that holds another protected path, such as `.git`, where the mask would hide the work of the agent; or it leads to a place outside the project that the sandbox may write, in whole or in part. Or an entry of the sandbox profile or of `mounts.extra_ro`/`mounts.extra_rw` runs through a link to a place that does not exist, or through links that go in a circle or are more than 40 in a row. As a warning: a masked path of the project is a link to a place outside the project; nothing of the project lies there, the mask is left out, and the path is listed as unprotected. A masked path of the project that is a link to nothing, or a link in a circle, stops nothing: it counts as missing, gets no mask and is listed as unprotected.

**Fix.** For a link in the project: replace it with the file or folder itself, or remove it. For an entry of the settings: name the path the link points to instead; `humanitl sandbox argv` shows every mount of the line.

#### SANDBOX_060

A sandbox of this level did not start on this computer

**Auslöser.** Before it offers or confirms an isolation level, the first-run setup starts one empty sandbox of that level, and that start failed. The level is not offered until a start works. The sentence names the original finding (`SANDBOX_012`, `SANDBOX_013` or `DOCTOR_014`) and the line of the sandbox backend, for example bubblewrap's own error message.

**Fix.** `CopyCommand` with `humanitl doctor --probe`, which starts the same empty sandbox again and shows every requirement of the level; report the line of the sandbox backend if it does not say what to change.

### Bereich `proxy`

#### PROXY_001

Body over the limit

**Auslöser.** Reserviert für einen Rumpf über der Grenze, bis zu der Humanitl ihn hält oder aufzeichnet. Heute baut diesen Befund niemand: Die Grenzen aus `limits.*` greifen ohne eigene Meldung, gekürzt wird mit Vermerk am Fluss.

**Fix.** Kein Fix: Solange nichts den Code baut, erscheint er nirgends.

#### PROXY_002

Target mismatch

**Auslöser.** Ziel des `CONNECT`, SNI und `Host` beziehungsweise `:authority` passen nicht zusammen (Domain Fronting).

**Fix.** Kein Fix: Die Anfrage wird blockiert.

#### PROXY_003

Upstream connection failed

**Auslöser.** Die Verbindung zum Ziel kommt nicht zustande, oder es ist keine Adresse angeheftet. Am Fluss: das Zertifikat des Ziels stammt von einer Stelle, der dieser Rechner nicht vertraut.

**Fix.** Bei unbekannter Stelle `CopyCommand` mit `sudo update-ca-certificates` (die CA vorher als `.crt` nach `/usr/local/share/ca-certificates/`), bei `tls.trust_system_store = false` `ChangeSetting` auf `true`; sonst kein Fix, der Text nennt Ziel und Ursache.

#### PROXY_005

Invalid state change of a request

**Auslöser.** Ein Fluss soll einen Übergang nehmen, den sein Zustand nicht erlaubt.

**Fix.** Kein Fix: Die Anfrage wird blockiert statt in einem unklaren Zustand fortgesetzt.

#### PROXY_007

HTTP/2 not available

**Auslöser.** Reserviert für den Fall, dass HTTP/2 nach oben verlangt, aber nicht verfügbar ist. Heute baut ihn niemand — der Proxy spricht nach oben HTTP/1.1, und `experimental.h2_upstream` hat keinen Leser im Weg dorthin (HUM-108).

**Fix.** Kein Fix: Der Code wartet auf den Weg, den er beschreiben soll.

#### PROXY_008

Private target address refused

**Auslöser.** Das Ziel löst auf eine private Adresse auf, und keine Regel erlaubt das.

**Fix.** `AddRule` mit `allow_private` für genau diesen Host.

#### PROXY_009

Not a meta request

**Auslöser.** Ein Fluss soll als vom Proxy selbst beantwortet gelten, ging aber nicht an `humanitl.internal`.

**Fix.** Kein Fix: Es ist ein Fehler im Hintergrunddienst, keine Eingabe des Nutzers.

#### PROXY_010

Connection limit reached

**Auslöser.** Die Zahl gleichzeitiger Verbindungen aus der Sandbox hat `limits.max_client_connections` erreicht.

**Fix.** `ChangeSetting` auf die doppelte Grenze, höchstens die Obergrenze der Prüfung; steht sie schon dort, kein Fix (HUM-507).

#### PROXY_011

Request body stalled

**Auslöser.** Ein Anfrage-Rumpf ist stehengeblieben und hat die Frist überschritten.

**Fix.** `ChangeSetting` auf die doppelte Frist, höchstens die Obergrenze der Prüfung; steht sie schon dort, kein Fix (HUM-507).

#### PROXY_012

Decision proxy unreachable

**Auslöser.** `egress.proxy` is set, so every allowed request of the agent leaves through that proxy, and the background service could not open a connection to it within `limits.connect_timeout_secs`. The request did not go out directly instead; the agent got `502`.

**Fix.** `CopyCommand` with `humanitl egress check` once the proxy runs; otherwise set `egress.proxy` to the address it listens on (`humanitl config set egress.proxy URL`), or remove it with `-` to leave without it.

#### PROXY_013

Decision proxy refused the tunnel

**Auslöser.** Humanitl asked the decision proxy for a tunnel to the target with `CONNECT`, and the proxy answered with another status than `200`, or not with HTTP at all. The sentence names the status; the agent got `502`.

**Fix.** No automatic fix; the sentence names the target and the status. `humanitl egress check` repeats the question.

#### PROXY_014

Decision proxy wants credentials

**Auslöser.** The decision proxy answered `407 Proxy Authentication Required`. Either `egress.proxy_auth_ref` is empty, or the credentials it names are not the ones the proxy expects. The agent got `502`; it never sees the `407`.

**Fix.** `CopyCommand` with `humanitl egress auth set`, which stores `USER:PASSWORD` in the keyring and sets `egress.proxy_auth_ref`.

#### PROXY_015

Certificate does not match the decision proxy CA

**Auslöser.** Through the tunnel of the decision proxy, Humanitl speaks TLS with the name of the target and checks the certificate against the CA in `egress.proxy_ca` and the usual anchors. The certificate came from neither: `egress.proxy_ca` is empty or names another CA than the one the proxy signs with. That CA is trusted only on this way, never on a direct connection.

**Fix.** `EditSetting` on `egress.proxy_ca`: the app opens the field, the command line prints `humanitl config set egress.proxy_ca <value>`; the sentence names the PEM file to put there, for mitmproxy the absolute path of `~/.mitmproxy/mitmproxy-ca-cert.pem` (HUM-507).

#### PROXY_016

Local name refused before the decision proxy

**Auslöser.** Behind a decision proxy, names that are local by definition (`localhost`, `*.localhost`, `*.local`, `*.internal`, `*.home.arpa`, a name without a dot such as `metadata`) mean the machine where they are resolved or connected to: its own services, its network or the metadata service of a cloud. Humanitl refuses them before any resolution and before forwarding, with either value of `egress.proxy_resolve`, as it refuses private address literals (`PROXY_008`). The agent got `502`.

**Fix.** `AddRule` with `allow_private` for exactly this host, if the agent should reach it.

#### PROXY_017

Decision proxy settings unusable

**Auslöser.** `egress.proxy` is set, and a setting it needs cannot be used: `egress.proxy_ca` cannot be read or holds no certificate, or the keyring does not hand out the credentials `egress.proxy_auth_ref` names. The background service read them at its start; every allowed request fails with this finding and nothing leaves directly.

**Fix.** `EditSetting` on the named key (on `egress.proxy` when there is no decision proxy to check): the app opens the field, the command line prints `humanitl egress auth set` or `humanitl config set KEY <value>` (HUM-507); then restart the background service (`humanitl daemon restart`).

#### PROXY_018

TLS through the decision proxy failed

**Auslöser.** Through the tunnel of the decision proxy, Humanitl speaks TLS with the name of the target. The handshake failed for another reason than an unknown CA, such as a certificate that names another host, or it did not finish within `limits.header_timeout_secs`. The sentence names the proxy, the target and the reason; the agent got `502`.

**Fix.** `CopyCommand` with `humanitl egress check`, and check that the proxy terminates TLS for this host with a certificate for its name.

#### PROXY_019

Decision proxy answered too late

**Auslöser.** The request went through the decision proxy, and the head of its answer did not arrive within `egress.proxy_response_timeout_secs`, also after a streamed upload. A person deciding at the proxy may need longer. The agent got `502`.

**Fix.** `ChangeSetting` on `egress.proxy_response_timeout_secs` with a longer wait.

### Bereich `tls`

#### TLS_001

Client refused the Humanitl CA

**Auslöser.** Ein Client in der Sandbox hat die Humanitl-CA abgelehnt (`unknown_ca` oder `bad_certificate`).

**Fix.** `SetEnv` mit der CA-Variablen, die dieses Werkzeug liest.

#### TLS_002

Client keeps aborting the handshake

**Auslöser.** Ein Client bricht den Handschlag zu demselben Host wiederholt ab.

**Fix.** `AddRule`: den Host blocken, damit der Agent schnell scheitert statt zu hängen.

#### TLS_003

Client without SNI

**Auslöser.** Ein Client hat ohne SNI verbunden; nichts bindet den Handschlag dann an den Host des Tunnels.

**Fix.** Kein Fix: Die Verbindung wird abgewiesen, weil ihre Anfragen keinem Ziel zuzuordnen wären.

#### TLS_004

CA directory not writable

**Auslöser.** Das CA-Verzeichnis ist nicht beschreibbar.

**Fix.** `CopyCommand` mit dem Pfad.

#### TLS_005

CA files unusable

**Auslöser.** Die CA-Dateien sind unbrauchbar: Zertifikat oder Schlüssel lassen sich nicht lesen.

**Fix.** Bei verdorbenem Material `CopyCommand`, das das CA-Verzeichnis löscht, damit es neu entsteht; sonst kein Fix.

### Bereich `llm`

#### LLM_001

LLM endpoint not reachable

**Auslöser.** Der Endpunkt antwortet nicht, löst nicht auf, die Frist läuft ab, oder sein Zertifikat stammt von einer Stelle, der dieser Rechner nicht vertraut.

**Fix.** Bei der Probe `CopyCommand` mit einem `curl`, das dasselbe versucht; bei unbekannter Stelle wie `PROXY_003`. In der Session `ChangeSetting` auf `llm.endpoint` mit der geltenden Adresse, ohne sie `EditSetting` auf das Feld (HUM-507).

#### LLM_002

LLM endpoint asks for a login

**Auslöser.** Der Endpunkt verlangt eine Anmeldung (`401` oder `403`), ohne Schlüssel oder mit einem, den er ablehnt.

**Fix.** `EditSetting` auf `llm.api_key_ref` (bis HUM-507 ein `ChangeSetting` mit leerem Wert): in der Oberfläche ein Knopf, der die Einstellungen am Feld „Zugangsschlüssel“ öffnet; auf der Kommandozeile `humanitl llm key set`.

#### LLM_003

LLM endpoint is not a known API

**Auslöser.** Die Verbindung steht, aber die Modellliste des Endpunkts antwortet nicht als bekannte API.

**Fix.** `ChangeSetting` auf die Basis-Adresse der OpenAI-kompatiblen API.

#### LLM_004

No model configured

**Auslöser.** `llm.models` ist leer; der Agent bekommt einen Platzhalter statt eines Modells.

**Fix.** `ChangeSetting` auf `llm.endpoint` oder `CopyCommand` mit einem `curl` auf `/models` — erst fragen, dann eintragen.

#### LLM_005

Findings in a passthrough request

**Auslöser.** Eine durchgereichte Anfrage an das Sprachmodell trägt Funde, vor denen in dieser Session am selben Endpunkt noch nicht oder vor mindestens 15 Minuten gewarnt wurde: Geheimnisse oder personenbezogene Daten. Funde, vor denen kürzlich gewarnt wurde, lösen keine neue Warnung aus, stehen aber weiter an jeder Anfrage in der Aufzeichnung.

**Fix.** Kein Fix: Die Anfrage ist bereits gesendet; der Befund macht es sichtbar.

#### LLM_006

LLM endpoint is not on a private network

**Auslöser.** Der Endpunkt liegt nicht in einem privaten Netz.

**Fix.** `ChangeSetting` auf `llm.endpoint`, wo die Probe ihn baut; der Verkehr dorthin geht an der Warteschlange vorbei.

#### LLM_007

LLM endpoint is not a readable HTTP address

**Auslöser.** `llm.endpoint` ist keine lesbare HTTP-Adresse.

**Fix.** `ChangeSetting` auf eine absolute `http`- oder `https`-Adresse.

#### LLM_008

The network search cannot run

**Auslöser.** Die Suche im Netz kann nicht stattfinden: keine Vorgaberoute, keine lesbare Routing-Tabelle, oder ein Netz jenseits des eigenen `/24`.

**Fix.** Kein Fix: Der Text nennt beide Netze und die Grenze.

#### LLM_009

Access key not available

**Auslöser.** `llm.api_key_ref` ist gesetzt, aber der Schlüsselbund oder die Datei unter `$XDG_DATA_HOME/humanitl/keys` liefert keinen Schlüssel dazu.

**Fix.** `CopyCommand`: `humanitl llm key set` hinterlegt ihn neu, wenn der Speicher sagt, dass es ihn nicht gibt oder er nicht taugt; bei offenen Rechten der Datei ein `chmod 600`. Antwortet der Speicher mit einem anderen Fehler, keine.

#### LLM_010

Inference goes to a provider outside this machine

**Auslöser.** The agent's model endpoint is a provider outside this machine, for example `api.anthropic.com`. Prompts, the files the agent reads and the output of its tools go to that provider as part of its requests to the model. Humanitl isolates the system and holds every other connection that no rule allows; the inference itself is deliberately allowed. The first start with a combination of agent and provider asks for a confirmation, kept by the background service. In `humanitl doctor` it is a warning for a model server outside this machine (`llm.endpoint`) and a notice for the agent's own provider without `llm.endpoint` (GitHub #265).

**Fix.** No fix needed; to keep inference on this machine or in your network, set `llm.endpoint` to a local server, or mark a saved server of your own network with `llm.servers.NAME.local = true`.

#### LLM_011

Cloud inference not confirmed

**Auslöser.** The agent of this start would send its inference to a provider outside this machine (`LLM_010`), this combination of agent and provider was never confirmed, and the start request neither confirms it (`Start.acknowledge_cloud_inference`) nor says that the notice was shown (`Start.cloud_notice_shown`). Nothing started.

**Fix.** `CopyCommand` with `humanitl run --yes`, which confirms and starts; in the app the start asks once. A client of its own shows the notice and sets one of the two fields.

#### LLM_012

No model server set

**Auslöser.** The agent sends its inference to the model server Humanitl sets (`agents.<id>.inference = "model-server"`), and none is set: `llm.endpoint` is empty and no saved server is chosen. The agent would start and fail at every prompt. Nothing started.

**Fix.** `ChangeSetting` on `llm.endpoint` with the address of a model server (or `humanitl llm server add NAME URL`); for an agent whose adapter knows its own providers (OpenCode) the sentence also names `agents.<id>.inference = "own"`, which sends the inference to those providers behind the cloud inference notice (`LLM_010`).

#### LLM_013

Agent has no own-provider mode

**Auslöser.** `agents.<id>.inference` is `own`, and Humanitl knows no own providers for this agent yet: it cannot name the hosts and paths a passthrough would need, so it would hold every request to the model. Nothing started.

**Fix.** `ChangeSetting` on `agents.<id>.inference` with `model-server`, and a model server in `llm.endpoint`.

#### LLM_014

Cloud inference locked

**Auslöser.** `llm.cloud` is `block` on some level (Mine, This project, a profile, the session or a company lock; the strictest level wins, so no other level switches it off), and the inference would leave this machine or network: the model server is not local, or the agent uses its own providers. Nothing was done; a confirmation of the cloud inference notice does not lift the lock. The sentence names the level that set the lock.

**Fix.** Choose a model server on this machine or in your network (`humanitl llm server use NAME`, or a saved server marked `local = true`), or `agents.<id>.inference = "model-server"`. Only the level that set the lock can switch it off.

#### LLM_015

Model server not used: the agent has its own key

**Auslöser.** The agent of this session has an access key of its own (`agents.<id>.api_key_ref`), so its session speaks to the agent's own provider with that key and not to a model server. The model server named for this session is not used, and its key goes nowhere. The sentence names the server and the agent.

**Fix.** `CopyCommand` with `humanitl agents key remove AGENT`, after which the agent takes the model server and its key again.

### Bereich `rules`

#### RULES_001

Invalid rules file

**Auslöser.** Die Regeldatei ist unlesbar, kein gültiges YAML, oder eine Regel überlebt den Umlauf nicht.

**Fix.** Kein Fix: Der Text nennt die Stelle.

#### RULES_002

Suspicious host pattern

**Auslöser.** Ein Host-Muster sieht verdächtig aus: eine IP im Glob oder ein `xn--`-Label.

**Fix.** Kein Fix: Der Text nennt die Schreibweise, die wirklich passt.

#### RULES_003

Invalid host pattern

**Auslöser.** Ein Host-Muster ist ungültig und passt auf nichts.

**Fix.** Kein Fix: Der Text nennt den Fehler im Muster.

#### RULES_005

Invalid path pattern

**Auslöser.** Ein Pfadmuster ist ungültig, etwa ohne führenden Schrägstrich.

**Fix.** Kein Fix: Der Text nennt die Form, die gilt.

#### RULES_006

Unknown rules file version

**Auslöser.** Die Regeldatei nennt eine Version, die es nicht gibt.

**Fix.** Kein Fix: Es gibt genau eine Version.

#### RULES_007

Duplicate rule id

**Auslöser.** Zwei Regeln tragen dieselbe Id.

**Fix.** Kein Fix: Jede Regel braucht ihre eigene.

#### RULES_008

Rule is too broad

**Auslöser.** Eine Regel wirkt so breit, dass sie mehr erlaubt, als der Mensch vermutlich meint.

**Fix.** Kein Fix: Der Text nennt, worauf sie zusätzlich passt.

#### RULES_009

Rules file not writable

**Auslöser.** Die Regeldatei lässt sich nicht schreiben; der Satz auf der Platte bleibt unverändert.

**Fix.** Kein Fix: Der Text nennt Pfad und Grund.

#### RULES_010

Bundled rule cannot be changed

**Auslöser.** Eine mitgelieferte Regel soll geändert oder gelöscht werden.

**Fix.** Kein Fix: Mitgelieferte Regeln werden deaktiviert, nicht entfernt.

#### RULES_011

Rules reloaded

**Auslöser.** Der Regelsatz wurde neu geladen; die Zahl der Regeln steht im Text.

**Fix.** Kein Fix: Es ist eine Meldung, kein Fehler.

#### RULES_012

Dry run could not read the recording

**Auslöser.** Der Probelauf fand keine Aufzeichnung, gegen die er die Regel prüfen könnte.

**Fix.** Kein Fix: Ohne Verkehr gibt es nichts zu prüfen.

### Bereich `findings`

#### FINDINGS_001

Detector rules unusable

**Auslöser.** Das eingebaute Regelwerk der Detektoren ist unbrauchbar; das ist ein Fehler im Bau.

**Fix.** Kein Fix: Der Text nennt die Datei und den Parserfehler.

#### FINDINGS_002

Scan incomplete

**Auslöser.** Der Scan war unvollständig: Der Rumpf war größer als die Vorschau-Grenze oder das Entpacken lief gegen die Verhältnis-Grenze.

**Fix.** `ChangeSetting` auf `limits.preview_cap_bytes` beziehungsweise `limits.max_decompress_ratio`.

#### FINDINGS_003

Finding in a note

**Auslöser.** In der Notiz an den Agenten steckt ein möglicher Geheimniswert; sie geht trotzdem hinaus.

**Fix.** Kein Fix: Die Entscheidung steht. Wer den Wert nicht senden will, blockt erneut mit einer anderen Notiz.

### Bereich `catalog`

#### CATALOG_001

Domain catalogue unreadable

**Auslöser.** Der mitgelieferte Domain-Katalog ist nicht lesbar.

**Fix.** Kein Fix: Ohne Katalog fehlen nur die Namen, nicht die Entscheidung.

#### CATALOG_002

Ranking unreadable

**Auslöser.** Die Rangliste der Domains ist nicht lesbar.

**Fix.** Kein Fix: Die Sortierung fällt auf die Reihenfolge der Funde zurück.

### Bereich `terminal`

#### TERM_001

A second writing terminal client was refused

**Auslöser.** Ein zweiter schreibender Terminal-Client meldet sich an derselben Session an.

**Fix.** `CopyCommand` mit `humanitl sandbox attach --read-only`: zusehen geht, schreiben nicht.

#### TERM_002

Sandbox terminal not reachable

**Auslöser.** Das Terminal der Sandbox ist nicht erreichbar; die Session hat keines oder es ist schon zu.

**Fix.** Kein Fix: Der Text nennt die Session.

#### TERM_003

Terminal unsuitable for a full-screen view

**Auslöser.** A full-screen view of `humanitl` needs a terminal that can place the cursor and has at least the minimum size the view names. This terminal is smaller, or `TERM` is unset or `dumb`. Nothing was changed on the terminal; the sentence names the measured and the needed size and the command that does the same without a full-screen view.

**Fix.** `CopyCommand` with the command that needs no full-screen view; otherwise enlarge the window and run the command again.

### Bereich `recorder`

#### RECORDER_001

Recording not available

**Auslöser.** Die Aufzeichnung ist nicht verfügbar: Datenbank fehlt, ist gesperrt oder unlesbar — oder dieser Hintergrunddienst läuft ohne Aufzeichnung.

**Fix.** Wo es einen gibt, nennt der Fix den Pfad der Datenbank.

#### RECORDER_002

Invalid filter

**Auslöser.** Ein Filter der Historie ist ungültig.

**Fix.** Kein Fix: Der Text nennt das Feld.

#### RECORDER_003

Recording could not write

**Auslöser.** Die Aufzeichnung konnte nicht schreiben; der Fluss bleibt unvollständig.

**Fix.** Wo der Schreiber steht, `CopyCommand` zum Neustart des Hintergrunddienstes; sonst nennt der Text nur den Fehler.

#### RECORDER_004

Blob store not usable

**Auslöser.** Der Blob-Speicher ist nicht benutzbar; große Rümpfe können nicht abgelegt werden.

**Fix.** `CopyCommand` mit `ls -ld` und `df -h` auf das Verzeichnis — Rechte oder Platz.

#### RECORDER_005

Recording works again

**Auslöser.** Der Schreib-Thread hat nach einer gemeldeten Störung wieder eine Transaktion ohne Fehler geschrieben.

**Fix.** Kein Fix: Was während der Störung geschah, fehlt in der History und wird nicht nachgetragen.

#### RECORDER_006

Old sign-in data may still be in the recording

**Auslöser.** Der Hintergrunddienst konnte die Zugangsdaten, die eine frühere Fassung im Klartext aufgezeichnet hat, nicht ganz aus der Datei der Aufzeichnung entfernen, meist weil der Platz fehlt. Angezeigt werden sie nirgends.

**Fix.** `CopyCommand` mit `humanitl daemon restart`, sobald im Datenverzeichnis wieder Platz frei ist.

### Bereich `limits`

#### LIMIT_001

Request body over the size limit for a decision

**Auslöser.** Eine Anfrage ist größer als `limits.hold_body_cap_bytes`: angekündigt über `Content-Length` oder beim Puffern bemerkt.

**Fix.** `AddRule` mit `action: ask` und `stream: true` für Host, Methode und Pfad der Anfrage; ohne wirksame Regel oder unter `hold.hard_block_checksum_secrets` (dort greift `stream: true` nie) `ChangeSetting` auf `limits.hold_body_cap_bytes`, doppelt so hoch, höchstens so hoch, wie die Prüfung annimmt; darüber kein Fix (HUM-507).

#### LIMIT_002

Queue full

**Auslöser.** Eine neue Anfrage müsste auf eine Entscheidung warten, während die Warteschlange schon `limits.hold_max_flows` Flüsse oder `limits.hold_max_bytes` Bytes hält, oder ein Rumpf passt beim Puffern nicht mehr in `limits.hold_max_bytes`.

**Fix.** Kein Fix-Knopf: Die Warteschlange abarbeiten. Eine höhere Grenze hilft nur, wenn die wartenden Anfragen wirklich gebraucht werden.

#### LIMIT_003

Decompression ratio exceeded

**Auslöser.** Ein gepackter Rumpf hätte beim Entpacken mehr als `limits.max_decompress_ratio` mal so viele Bytes ergeben, wie er gepackt groß ist.

**Fix.** Kein Fix: Ein solches Verhältnis ist das Merkmal einer Entpack-Bombe, und eine höhere Grenze wäre der falsche Rat.

#### LIMIT_004

Response of the target went silent

**Auslöser.** Das Ziel hat nach den Antwort-Kopfzeilen länger als `limits.body_timeout_secs` kein Stück des Rumpfs mehr geschickt, oder bei einem gestreamten Upload kein Stück mehr angenommen (`limits.body_timeout_secs`) beziehungsweise nach dem ganzen Rumpf keine Kopfzeilen geschickt (`limits.header_timeout_secs`).

**Fix.** `ChangeSetting` auf die Grenze, die ablief, mit dem doppelten Wert, höchstens der Obergrenze der Prüfung; steht sie schon dort, kein Fix (HUM-507).

#### LIMIT_005

Request head too late

**Auslöser.** Ein Client hat eine Verbindung geöffnet und den Kopf seiner Anfrage nicht innerhalb von `limits.header_timeout_secs` geschickt.

**Fix.** Kein Fix-Knopf: `limits.header_timeout_secs` nur erhöhen, wenn ein Werkzeug auf einer langsamen Leitung wirklich so lange braucht.

#### LIMIT_006

Event buffer overflowed

**Auslöser.** Ein Abonnent des Ereignisstroms hat mehr als `limits.event_buffer` Ereignisse nicht abgeholt.

**Fix.** Kein Fix: Die Oberfläche lädt über `ListFlows` nach.

### Bereich `audit`

#### AUDIT_001

Tamper-evident log broken

**Auslöser.** Die Prüfung von `audit.jsonl` findet einen Record, der nicht zu Vorgänger, Hash, MAC oder Anker passt, oder die Datei endet vor einem Anker; beim Start ist es der letzte Record, hinter den der Schreiber den nächsten setzt. Beim Export steht im Log eine Zeile, die kein Record ist, auch eine leere; der Export bricht dann ab und schreibt nichts. Ein Log, dessen Records nicht zusammenpassen, exportiert er dagegen unverändert, den Bruch meldet erst die Prüfung.

**Fix.** `CopyCommand`, der die Datei samt Zeitstempel beiseitelegt; sie bleibt als Beleg liegen, und das Protokoll beginnt neu. Beim Export ein `CopyCommand` mit `humanitl audit verify --file` auf das Log.

#### AUDIT_002

Incomplete last line set aside

**Auslöser.** Beim Start endet `audit.jsonl` nicht mit einem Zeilenumbruch; der Rest hinter dem letzten vollständigen Record wurde in eine eigene Datei verschoben.

**Fix.** Kein Fix nötig: Der Text nennt die Datei mit dem Rest, und das Protokoll läuft weiter.

#### AUDIT_003

Audit data not canonical

**Auslöser.** Die Daten eines Records enthielten eine Zahl, die keine Ganzzahl ist; geschrieben wurde der Record mit einem Platzhalter statt der Daten.

**Fix.** Kein Fix für Nutzer: ein Programmfehler; der Text nennt die Art des Records.

#### AUDIT_004

Audit log in use by another background service

**Auslöser.** Beim Start hält ein anderer Prozess die exklusive Sperre auf `audit.jsonl`.

**Fix.** `CopyCommand` mit `humanitl daemon status`: den laufenden Hintergrunddienst finden und beenden.

#### AUDIT_005

Audit key unusable

**Auslöser.** Die Schlüsseldatei ist ein Symlink oder keine reguläre Datei, trägt Rechte für Gruppe oder Andere, gehört einem anderen Nutzer, hat nicht genau 32 Bytes oder lässt sich nicht anlegen.

**Fix.** `CopyCommand`: `rm` für einen verbrannten Schlüssel, sonst `ls -ln` auf die Datei oder `mkdir`/`chmod` auf das Verzeichnis.

#### AUDIT_006

Audit log not writable

**Auslöser.** Datei, Verzeichnis oder Anker-Tabelle des Audit-Logs lassen sich nicht öffnen, lesen, schreiben oder auf die Platte bringen.

**Fix.** `CopyCommand` mit `ls -ld` und `df -h` auf das Verzeichnis — Rechte oder Platz.

#### AUDIT_007

Tamper-evident log continued past the last anchor

**Auslöser.** Beim Start endet `audit.jsonl` vor einem Anker aus `audit_anchors`; das Protokoll läuft hinter diesem Anker weiter, und die Prüfung meldet die Lücke weiter als Bruch.

**Fix.** Kein Fix nötig: Der Text nennt, wo das Log endete und hinter welchem Anker das Protokoll weiterläuft.

#### AUDIT_008

Audit export not writable

**Auslöser.** Die Zieldatei von `humanitl audit export` liegt schon da, ihr Verzeichnis fehlt, oder das Schreiben scheitert.

**Fix.** `CopyCommand`, das die vorhandene Datei beiseitelegt; sonst nennt der Text den Pfad und den Grund.

#### AUDIT_009

Invalid audit request

**Auslöser.** Eine `Audit`-Anfrage nennt keine Operation, ein unbekanntes Exportformat, einen relativen Zielpfad, eine Host-Schwärzung oder einen unlesbaren Zeitpunkt oder Cursor.

**Fix.** `CopyCommand` mit `humanitl audit --help`; der Text nennt das Feld, das nicht stimmt.

### Bereich `doctor`

#### DOCTOR_001

Sandbox tool missing or too old

**Auslöser.** Die Prüfung dieses Rechners fand kein `bubblewrap` oder ein zu altes.

**Fix.** `CopyCommand` mit dem Installationsbefehl.

#### DOCTOR_002

User namespaces not available

**Auslöser.** Unprivilegierte Namensräume stehen auf diesem Rechner nicht zur Verfügung.

**Fix.** `CopyCommand` mit dem `sysctl`-Aufruf.

#### DOCTOR_003

Kernel without usable seccomp

**Auslöser.** Der Kernel hat kein brauchbares seccomp; die dritte Garantie wäre nicht zu halten.

**Fix.** `OpenUrl` auf die Dokumentation zu seccomp — ohne den Kernel hilft keine Einstellung.

#### DOCTOR_004

Runtime directory missing or not private

**Auslöser.** Das Laufzeitverzeichnis fehlt oder ist nicht privat.

**Fix.** `SetEnv` oder der Hinweis auf die Rechte.

#### DOCTOR_005

No systemd user session

**Auslöser.** Es gibt keine systemd-Nutzersitzung, in der der Hintergrunddienst starten könnte.

**Fix.** `CopyCommand` je nach Lage: `humanitld` von Hand, `systemctl --user --failed` oder `loginctl enable-linger`.

#### DOCTOR_006

Background service not reachable or on another protocol

**Auslöser.** Der Hintergrunddienst antwortet nicht oder spricht einen anderen Vertrag.

**Fix.** `CopyCommand` mit dem Startbefehl.

#### DOCTOR_007

Agent command not on PATH

**Auslöser.** Das Agent-Kommando liegt weder im `PATH` des Hintergrunddienstes noch in `~/.opencode/bin`, `~/.local/bin` oder `~/bin` (HUM-278). Geprüft wird nur ein Agent, dessen Programm von diesem Rechner kommt; ein isoliert installierter hat seine eigene Zeile (GitHub #265).

**Fix.** `CopyCommand` mit `humanitl config set agent.command`, der Pfad ist ein Platzhalter, und der Installationsbefehl steht im Text; bei einem Adapter, dessen Programm ein Skript ist (pi, HUM-274), der Installationsbefehl des Adapters selbst, weil der Hintergrunddienst ein Skript nie einbindet.

#### DOCTOR_008

Language model not reachable

**Auslöser.** Das Sprachmodell war nicht erreichbar, als jemand danach gefragt hat — oder es ist gar keines eingetragen und der Agent braucht eines. Ein Agent mit eigenem Anbieter, etwa Claude Code, braucht ohne `llm.endpoint` keines; dann ist die Zeile in Ordnung (GitHub #265).

**Fix.** `CopyCommand` mit dem `curl` auf den Endpunkt; ohne Eintrag `ChangeSetting` auf `llm.endpoint`.

#### DOCTOR_009

No room for the tray icon

**Auslöser.** Die Arbeitsumgebung bietet keinen Platz für das Anzeigesymbol.

**Fix.** `CopyCommand` für das fehlende Portal oder die Erweiterung; ohne sie bleibt das Fenster der Weg.

#### DOCTOR_010

Renderer and graphics driver do not agree

**Auslöser.** Renderer und Grafiktreiber vertragen sich nicht; das Fenster bliebe schwarz.

**Fix.** `OpenUrl` auf die Dokumentation zu Impeller und dem Software-Renderer.

#### DOCTOR_011

Little space in the data directory

**Auslöser.** Im Datenverzeichnis ist wenig Platz; Aufzeichnung und Blobs wachsen dort.

**Fix.** `ChangeSetting` auf eine kürzere `recorder.retention_days` — oder Platz schaffen.

#### DOCTOR_012

Check could not run

**Auslöser.** Eine Prüfung ließ sich auf diesem Rechner nicht durchführen; niemand hat sie bestanden oder verfehlt.

**Fix.** Der Fix nennt den Befehl, der sie ausführen würde.

#### DOCTOR_013

Language model not contacted

**Auslöser.** Das Sprachmodell wurde nicht angesprochen, weil niemand darum gebeten hat.

**Fix.** `CopyCommand` mit `humanitl doctor --probe-llm`.

#### DOCTOR_014

Probe start failed

**Auslöser.** `humanitl doctor --probe` started an empty sandbox with the shim and `true` under an admitted backend, and either the start failed or one of the three guarantees from the shim's five `CHECK` lines did not hold. A real session under this backend would be refused the same way.

**Fix.** The fix of the inner finding when it has one (an install command, a setting); otherwise `OpenUrl` on this page.

#### DOCTOR_015

Probe start of the isolation level "Own kernel" failed

**Auslöser.** `humanitl doctor --probe` started an empty session at the isolation level "Own kernel" with the shim as init of the guest and `true` as the command, and either the micro VM did not start, it ended without the shim's report, or one of the three guarantees did not hold, from the guest's `CHECK` lines or from the host check of the VM monitor. A real session under this level would be refused the same way.

**Fix.** The fix of the inner finding when it has one (a package, a setting of the isolation level "Own kernel"); otherwise `OpenUrl` on this page.

#### DOCTOR_016

Service does not fit this system

**Auslöser.** AppArmor's restriction of user namespaces (`kernel.apparmor_restrict_unprivileged_userns`) was turned on or off after the background service was set up. Turned on, the service does not start and ends with `218/CAPABILITIES`. Turned off, it runs, but without the part of its hardening that needs a user namespace. The .deb package follows the switch at the next login; the unit of the archive and the AppImage keeps the state of the day it was written.

**Fix.** `InstallService`: `humanitl daemon install` writes and loads the unit for the system as it is now.

### Bereich `cli`

#### CLI_001

Call refused by the background service

**Auslöser.** Ein Aufruf ist am Hintergrunddienst gescheitert, oder eine Ausgabe ließ sich nicht schreiben.

**Fix.** Kein Fix: Der Text nennt den Aufruf und den Grund.

#### CLI_002

Terminal questions are not possible here

**Auslöser.** `--ask terminal` ist für diese Session nicht möglich, etwa bei einem Vollbild-Agenten.

**Fix.** Kein Fix: Der Text nennt die beiden Modi, die gehen.

#### CLI_003

Subcommand not available yet

**Auslöser.** Ein Unterkommando gibt es noch nicht; das Issue dazu steht im Text.

**Fix.** `OpenUrl` auf das Issue.

#### CLI_004

Invalid call

**Auslöser.** Der Aufruf ist ungültig: unbekanntes Unterkommando, fehlendes Argument, widersprüchliche Schalter.

**Fix.** `CopyCommand` mit der Form, die gilt.

#### CLI_006

The runtime could not start

**Auslöser.** Die Kommandozeile konnte ihre Laufzeit nicht bauen; der Grund des Betriebssystems steht im Text.

**Fix.** Kein Fix: Der Text nennt, was das Betriebssystem gemeldet hat.

#### CLI_005

A session is already running

**Auslöser.** In diesem Hintergrunddienst läuft schon eine Session.

**Fix.** `CopyCommand` `humanitl go --dir ORDNER` mit dem Ordner der laufenden Session, sonst `humanitl sandbox attach`: Beide hängen sich an sie an. Beendet wird sie, wo sie gestartet wurde.

#### CLI_007

Desktop app not installed or not starting

**Auslöser.** `humanitl app` hands the folder to a desktop app that is connected to the background service, and otherwise starts the app: `humanitl-app` next to the own program or on `PATH`, on macOS `open -a Humanitl`. No app was connected, and the app was not found there or did not start; the text names where it looked and what the system said.

**Fix.** `OpenUrl` on the installation guide; the desktop app comes with the package `humanitl` (Linux) or the `Humanitl.app` from the release (macOS).

### Bereich `ui`

#### UI_002

No room for the tray icon

**Auslöser.** Die Arbeitsumgebung bietet keinen Platz für das Anzeigesymbol im Systembereich, oder macOS erlaubt der App keine Mitteilungen.

**Fix.** `OpenUrl` zur AppIndicator-Erweiterung, unter macOS `CopyCommand` zu den Mitteilungs-Einstellungen. Das Fenster bleibt der Weg zur Warteschlange.

#### UI_003

The folder dialog did not open

**Auslöser.** Die Wahl des Projektordners brach mit einem Fehler ab, der im Text steht. Eine Arbeitsumgebung ohne Ordnerdialog oder eine, die nicht antwortet, löst das nicht aus: Dann öffnet die App ihren eigenen Dialog.

**Fix.** `CopyCommand` mit `humanitl run`, im Projektordner auszuführen.

### Bereich `agent`

#### AGENT_001

Agent command not found

**Auslöser.** Das Agent-Kommando ist weder im `PATH`, in `~/.opencode/bin`, `~/.local/bin`, `~/bin` noch über `agent.command` gesetzt (HUM-278).

**Fix.** `CopyCommand` mit `humanitl config set agent.command`, der Pfad ist ein Platzhalter, und der Installationsbefehl steht im Text; bei einem Adapter, dessen Programm ein Skript ist (pi, HUM-274), der Installationsbefehl des Adapters selbst, weil der Hintergrunddienst ein Skript nie einbindet.

#### AGENT_002

Agent command not executable

**Auslöser.** `agent.command` zeigt auf etwas, das auf diesem Rechner nicht ausführbar ist.

**Fix.** `ChangeSetting` zurück auf das Standardkommando des Adapters.

#### AGENT_003

Bundled agent template unusable

**Auslöser.** Eine mitgelieferte Vorlage des Adapters ist unbrauchbar; das ist ein Fehler im Bau.

**Fix.** Kein Fix: Der Text nennt die Datei.

#### AGENT_004

Agent command not reachable in the sandbox

**Auslöser.** Gesucht wird zuerst in der Sandbox: ihr Suchpfad (`sandbox.env` vor `[env]` des Profils), ihre Einhängungen und die Verweise des Profils, relative Einträge gegen `[mounts].work.dst`. Erst wenn dort nichts liegt, gilt der Host, und der Befund nennt beides. Zwei Fälle: das Kommando liegt unter keiner Einhängung, oder es liegt unter einer, deren Verzeichnis der Suchpfad nicht nennt. Was sich nicht entscheiden lässt, erzeugt keinen Befund (HUM-139).

**Fix.** `CopyCommand`, das es an eine eingehängte Stelle installiert; steht die Einhängung und fehlt nur der Suchpfad, kein Fix, der Text nennt die Zeile `PATH` für `[sandbox.env]` in `config.toml`, denn `humanitl config set` schreibt keinen Eintrag dieser Tabelle (HUM-507).

#### AGENT_005

Agent did not start

**Auslöser.** Der Shim meldet auf dem Berichtskanal `EXEC fail`, oder das Kommando endet ohne dieses Signal mit Exit-Code `127` oder `126`, ohne ein einziges Byte geschrieben zu haben. Der Befund nennt das Kommando und den `PATH` der Sandbox; den `PATH` hält er zurück, wenn ein Mensch ihn geschrieben hat (`sandbox.env` oder ein eigenes Profil), wie die Umgebungstabelle.

**Fix.** `CopyCommand` mit `humanitl sandbox run -- /bin/sh -c 'command -v …'`: fragt dieselbe Sandbox, wo das Kommando liegt. Was eingehängt wird, entscheidet das Profil.

#### AGENT_006

Node.js missing in the sandbox

**Auslöser.** The command resolves to a script that starts Node.js through its `#!` line, and the sandbox finds no executable `node` on its `PATH` (or at the absolute path the line names). The finding names the script, the sandbox `PATH` and where a `node` lies on the host, if anywhere. The same code says that an agent installed in isolation from an npm package has no Node.js to run on (GitHub #307).

**Fix.** No fix when a mounted `node` is only missing from the path: the sentence names the `PATH` line for `[sandbox.env]` in `config.toml`, since `humanitl config set` writes no entry of that table (HUM-507); `CopyCommand` that installs the host's `node` under `/usr/local/bin` when it is not mounted, the installer of pi when the `#!` line names an absolute `node` outside the mounts, otherwise `OpenUrl` to the Node.js download page. For a copy installed in isolation, `OpenUrl` to that page as well; the sentence names the version its package needs (GitHub #307).

#### AGENT_007

pi web extension not installed

**Auslöser.** `agents.pi.options.web_access` is `on`, and no directory the sandbox reaches holds the package `pi-web-access`. pi starts without `web_search` and `fetch_content`.

**Fix.** `CopyCommand` with `sudo npm install -g --ignore-scripts pi-web-access`, which puts the package under `/usr/local`, where the sandbox sees it read-only.

#### AGENT_008

Agent not installed in isolation

**Auslöser.** The source of this agent is the copy installed in isolation, and the isolated installation holds no installed version of it: there is no `current` link, or the version it names has no directory or no `manifest.json`. A session never falls back to a program on the host. In `humanitl doctor` it fails only for a chosen agent: the default agent, the last used one and the agents with their own `agents.<id>.source`, and every agent where the last used one cannot be read; for every other agent it is a notice (GitHub #265).

**Fix.** `CopyCommand` with `humanitl agents install <id>` (HUM-519); or, without a company lock, `CopyCommand` with `humanitl agents source <id> host`.

#### AGENT_009

Agent installed in isolation not logged in

**Auslöser.** The isolated installation of this agent holds an installed version and no stored login. The agent starts and asks for a login itself; a login made in a session goes back into the isolated installation only through the guard of the write-back, and only where the adapter declares the format of its credential file. `humanitl agents login <id>` logs in once for every session. In `humanitl doctor` it is a warning only for a chosen agent (the default agent, the last used one and the agents with their own `agents.<id>.source`) and a notice for every other (GitHub #265).

**Fix.** `CopyCommand` with `humanitl agents login <id>` (HUM-520).

#### AGENT_010

Agent source fixed by your company

**Auslöser.** A company lock fixes the source of this agent to the isolated installation. Starting the program on this computer and setting its source back to `host` (on this computer) are refused, on every way: a start, `humanitl agents source`, `humanitl config set`, the settings of the app and `ChangeSetting`. A lock may only name the isolated installation; one that names the source on this computer is refused itself. The same code refuses a write of any other setting a company lock fixes to one value, through `SetConfig` or `humanitl config set`; such a setting is read only in every client, and the sentence names the key and the lock.

**Fix.** None. Your company decides; ask whoever manages its settings.

#### AGENT_013

Isolated agent installation unusable

**Auslöser.** The background service checks the isolated installation each time it opens it: owner (this user or root), no write permission for other users, no symbolic link out of the isolated installation, in a version directory only regular files, directories and relative links inside it, a readable `manifest.json`, and at most 64 MiB of configuration and credentials to copy into a session. At a start it also reads the stored configuration files Humanitl lays its own settings over, at most 1 MiB each and never through a link out of the isolated installation, and prepares the places of its own files: a file that cannot be read or is no valid TOML, or a link or directory in the way, stops the start. The sentence names the first path that failed, never the content.

**Fix.** `CopyCommand` with `humanitl agents remove <id>` and a new install, or with `chmod go-w` on the named path when only its mode is wrong; `humanitl agents logout <id>` when the stored login is damaged; for a stored configuration file, `mv` that sets it aside and keeps it.

#### AGENT_015

Agent or sandbox without installing in isolation

**Auslöser.** The source of this agent is the copy installed in isolation, and either its adapter declares no recipe for installing in isolation yet, or the chosen sandbox backend cannot bind the isolated installation into a session. The isolation level "Own kernel" also refuses a session while another agent installed in isolation has a copy on this computer, because it cannot hide that copy. The setting is valid and kept; loading the configuration says so as a notice, and a start stops here.

**Fix.** Without a recipe: `CopyCommand` with `humanitl agents source <id> host` when no company lock fixes the source. At the isolation level "Own kernel" the step changes the value where it is set: the source of the agent when the agent is also on this computer and nothing else is then in the way, otherwise the level, with `sandbox.min_isolation` before `sandbox.backend` when both ask for it. Every layer that asks for the level is changed, the minimum of all projects first. For a value of the project that is `humanitl settings --project FOLDER`, for one of the environment `SetEnv`; where no command changes every place, the sentence names them and there is no step. With a company lock the sentence says what only the company can change.

#### AGENT_017

Command names an agent of your computer

**Auslöser.** The source of this agent is the copy installed in isolation, or a company lock fixes it there, and the command of the session names a program of the host: a path on the host, a wrapper or a symbolic link whose target an adapter recognises as its agent, or a bind of such a program. A command may add arguments and may name the program installed in isolation by its bare name (`claude --model x`); nothing else of that agent starts.

**Fix.** `ChangeSetting` on `agent.command` with the bare program name, or `CopyCommand` with `humanitl run -- <name>`; without a company lock also `CopyCommand` with `humanitl agents source <id> host`.

#### AGENT_018

Isolated agent installation in use

**Auslöser.** The running session took this agent from the isolated installation; its program directory and its configuration are bound into the sandbox. The isolated installation is removed only when no session uses it.

**Fix.** `CopyCommand` with `humanitl sandbox stop`, then remove again.

#### AGENT_011

Agent install or update failed

**Auslöser.** Install and update of an agent installed in isolation run in a sandbox, and the background service takes the result over only when every check passes: the version is the one asked for and only an update changes an installed one; where the vendor signs, the background service itself verified its own copy of the vendor's manifest with the host's `gpg` and the key the adapter fixes, and the program's SHA-256 matches that manifest (the session only downloads, and no verdict of it counts); the program tree holds only regular files, directories and relative links inside it, no socket, FIFO, device, hard link, set-ID bit or name that is not UTF-8, within its caps. A missing `gpg` is a failure, never an unsigned install. The sentence names the step that failed; the isolated installation is as it was before. At the step `run` it also carries the exit status of the install and the end of its output: at most the last three lines and 400 characters, without control characters or escape sequences, with the secrets the background service knows masked.

**Fix.** `CopyCommand` with `humanitl agents install <id>` to run again after a failed download; `humanitl agents update <id>` when a version is installed already; install `gnupg` on the host when `gpg` is missing. A failed signature, checksum or tree check has no fix to go around it.

#### AGENT_012

Credential write-back refused

**Auslöser.** Only one file goes from a session back into the isolated installation, the credential file the adapter names, and only checked: opened without following a link, a regular file of at most 64 KiB, a JSON object with only the keys of the adapter's format, every value of its type and form, every required key present; after the first login also exactly the keys of the stored file. This file failed a check, and the stored login stays as it was. Nothing else a session writes ever reaches the isolated installation.

**Fix.** `CopyCommand` with `humanitl agents login <id>` when the stored login no longer works; otherwise none, the session keeps its own copy until it ends.

#### AGENT_014

Agent login failed

**Auslöser.** The login of an agent installed in isolation runs in a sandbox, and only the credential file it leaves, checked by the guard of the write-back, reaches the isolated installation. The login failed, left no such file, or the adapter declares no login run or credential format yet, so nothing would be taken back. A callback URL pasted from the browser is delivered inside the session only when it is exactly the agent's callback on its own loopback, and only on a backend whose sandbox has a loopback of its own; under Seatbelt on macOS only the device flow works.

**Fix.** `CopyCommand` with `humanitl agents login <id>` to try again, or `humanitl agents logout <id>` first when the stored login is damaged; where the device flow is off at the vendor, the sentence names the setting that turns it on.

#### AGENT_016

Credential of another account or older

**Auslöser.** Two sessions can renew the same login, and some vendors swap the refresh token on each renewal. The background service never writes an older token over a newer one: the file of this session expires earlier than the stored one, or, where the format carries no expiry, another session stored a file after this session started. Or the file names another account than the one logged in; only a login run changes the account. The stored login stays as it was.

**Fix.** `CopyCommand` with `humanitl agents login <id>` when the agent asks for a login again.

#### AGENT_019

Configuration run not taken over

**Auslöser.** The configuration of an agent installed in isolation changes only through a configuration run that the person confirms: the agent runs on a writable copy without a project, the background service lists every changed file and highlights the keys that run commands, and only a confirmation replaces `config/` of the isolated installation, in one step. This session, or its confirmation, did not get that far, and `config/` is as it was.

**Fix.** `CopyCommand` with `humanitl agents config <id>` to run it again.

#### AGENT_020

Credential encryption not possible

**Auslöser.** With agents.encrypt_credentials = true the credential files of the isolated installation lie encrypted with ChaCha20-Poly1305, and the key lies only in the system keyring (Secret Service on Linux, the login Keychain on macOS), never in a file next to the data. Either the keyring did not answer, so the setting was refused, or an encrypted file did not open with the key from the keyring: another key, a damaged file or a format this background service does not know. Nothing was changed, and no file was written in plain text instead.

**Fix.** `CopyCommand` with the package of `secret-tool` when it is missing, or `humanitl agents login <id>` when a file does not open with the stored key; otherwise none, unlock the keyring and try again.

#### AGENT_021

Program for installing an agent is missing

**Auslöser.** Installing or updating an agent in isolation runs in a sandbox that downloads and unpacks with programs of this computer (`curl`, `tar` with `gzip` or `unzip`, `sha256sum`, or `npm` and `node` for an agent its vendor ships as an npm package), and where the vendor signs, the background service checks the signature with this computer's `gpg`. Before the sandbox starts, the background service looks each program up the way the install will find it: in the search path of that sandbox, over the folders of this computer that sandbox sees, and `gpg` in the fixed places the background service starts it from. At least one is missing; the sentence names each, and in `humanitl doctor` only the agents whose installation needs it: a warning that names the chosen agents (the default agent, the last used one and those with their own `agents.<id>.source`) that are to come from the isolated installation and are not installed yet, otherwise a notice (GitHub #265). Where the sandbox starts from an image and not from the folders of this computer, only `gpg` is looked up. No sandbox started, and the isolated installation is as it was.

**Fix.** `CopyCommand` with the install command of the system's package manager (`sudo apt install …`, `sudo dnf install …`, `sudo pacman -S …`, `sudo zypper install …`, on macOS `brew install …`) where `/etc/os-release` names the family, on macOS where Homebrew is installed, and the package of every missing program is known; otherwise none, and the sentence says why: install the named programs with the system's own package manager, then run the install again.

#### AGENT_022

Version check of an agent failed

**Auslöser.** Humanitl asked the vendor of an agent installed in isolation for its current version, at the same address the installation asks, and got none. The sentence names the address and what went wrong: no answer, a status other than 200, a redirect to a host the agent's recipe does not name, or an answer without a version Humanitl can read. Nothing was installed or changed; the installed version keeps working. With `agents.auto_update` on, the next check comes a day later.

**Fix.** `CopyCommand` with `humanitl agents status --check` to ask again now.

#### AGENT_023

Agent cannot be installed in isolation here

**Auslöser.** The setup shows this agent without the offer to install it in isolation. The sentence names the reason: the adapter of the agent has no recipe for installing it in isolation yet, the sandbox on macOS cannot give an install a working folder of its own yet, or the isolation level "Own kernel" cannot bind a copy installed in isolation yet and starts the agent from this computer. Nothing is wrong with the setup; the agent can still be used from this computer.

**Fix.** `CopyCommand` with the command that installs the agent on this computer, where its adapter names one; otherwise install it as its vendor describes.

#### AGENT_024

Node.js is too old for this agent

**Auslöser.** The agent runs on the Node.js of this computer, and its own package says that it needs a newer one than a session finds. The sentence names both versions and where the Node.js lies. An installation or update took nothing over and left what was installed as it was; an agent that is installed already does not start, because it would end with a syntax error of its own. Humanitl reads the requirement from the package (`engines.node`) and asks the `node` in the search path of the session for its version.

**Fix.** `CopyCommand` with `humanitl agents install <id> --version VERSION` (or `update`) where an older release of the agent is known to run with the Node.js that is there; otherwise `OpenUrl` to the Node.js download page. Install Node.js for the whole computer, on Linux under `/usr` or `/usr/local`: the sandbox does not see one in your home folder, where nvm puts it. `docs/guides/agent-profiles.md` shows how.

### Bereich `edit`

#### EDIT_001

Target of the edited request differs

**Auslöser.** Host, Port oder Schema der bearbeiteten Anfrage weichen nach der Normalisierung von der wartenden ab.

**Fix.** Kein Fix: Wer ein anderes Ziel will, stellt eine neue Anfrage; über diese hier hat niemand für dieses Ziel entschieden.

#### EDIT_002

Invalid method in the edited request

**Auslöser.** Die Methode ist leer, länger als 16 Zeichen oder enthält etwas anderes als Großbuchstaben.

**Fix.** Kein Fix-Knopf: Der Text nennt die abgelehnte Methode; die Oberfläche schreibt sie in Großbuchstaben.

#### EDIT_003

Invalid path in the edited request

**Auslöser.** Der Pfad beginnt nicht mit `/`, oder er enthält ein Leerzeichen oder ein Steuerzeichen.

**Fix.** Kein Fix-Knopf: Der Text nennt die Stelle; Query-Werte gehören URL-kodiert.

#### EDIT_005

Edited body over the limit

**Auslöser.** Der Body der bearbeiteten Anfrage ist größer als die Grenze, gegen die der Hold gepuffert hat (`limits.hold_body_cap_bytes`).

**Fix.** `ChangeSetting` auf `limits.hold_body_cap_bytes`, oder weniger schicken.

#### EDIT_006

Hidden header value changed in the edited request

**Auslöser.** Eine Kopfzeile der bearbeiteten Anfrage trägt noch Punkte (`••••`), und sie passen zu keinem Wert der wartenden Anfrage mehr oder zu mehreren. Punkte, die für einen verborgenen Wert stehen, gehen nie hinaus; die Anfrage ist blockiert.

**Fix.** Kein Fix-Knopf: Den gezeigten Text unverändert lassen, dann geht der Wert des Agenten hinaus, oder den ganzen Wert selbst eintragen. Der Agent kann die Anfrage erneut stellen.

### Bereich `hold`

#### HOLD_004

Confirmed secret locked

**Auslöser.** Die Anfrage oder ihre bearbeitete Fassung trägt einen prüfsummen-bestätigten Fund der Art IBAN, Kreditkarte, API-Schlüssel oder JWT, und `hold.hard_block_checksum_secrets` ist an.

**Fix.** `ChangeSetting` auf `hold.hard_block_checksum_secrets = false`; sonst geht die Anfrage nur ohne den Wert hinaus, im Editor ersetzt oder vom Agenten neu gestellt.

### Bereich `update`

#### UPDATE_001

Update check failed

**Auslöser.** Asking `api.github.com` for the latest release, or fetching its manifest and signature from `github.com`, failed: no answer, an error status, a redirect outside GitHub, a body over its cap, or a release without `update-macos.json` and `update-macos.json.sig`.

**Fix.** `OpenUrl` on the releases page, where the newest version can be downloaded by hand; the check repeats on its own the next day.

#### UPDATE_002

Update manifest refused

**Auslöser.** The manifest of the latest release carries no valid Ed25519 signature of the Humanitl release key, cannot be read, names a version that is not newer than this one or differs from the release tag, names a download outside `https://github.com/nurkert/Humanitl/releases/download/`, or needs a newer macOS than this Mac runs.

**Fix.** No automatic fix: nothing is installed. `OpenUrl` on the releases page; a refused signature is worth a report, because only a release built by the project's pipeline carries one.

#### UPDATE_003

Downloaded update refused

**Auslöser.** The zip that was downloaded is larger or smaller than the manifest says, its SHA-256 differs, it does not unpack to `Humanitl/Humanitl.app`, the app fails `codesign --verify --deep --strict`, lacks the entitlement `com.apple.security.files.user-selected.read-only`, or its version is not the one the manifest names.

**Fix.** No automatic fix: the download is deleted and the installed app stays as it was. Try again later, or `OpenUrl` on the releases page for the manual download.

#### UPDATE_004

Update cannot be installed here

**Auslöser.** `Apply` was asked on Linux, where the package manager installs updates, or the background service does not run from a `Humanitl.app`, runs from a disk image under `/Volumes` or from App Translocation, or may not write the folder that holds the app.

**Fix.** Under Linux `CopyCommand` with the upgrade command of the package manager (apt, dnf, AUR); on macOS `OpenUrl` on the releases page, or move Humanitl.app to /Applications first.

#### UPDATE_005

Update could not be installed

**Auslöser.** Unpacking the zip or moving the new app into place failed after all checks passed, for example on a full disk or a folder that changed meanwhile. The previous app was restored under its old name; if even that failed, the sentence names where it lies.

**Fix.** No automatic fix; the sentence names the step and the path. Try again, or `OpenUrl` on the releases page for the manual download.

