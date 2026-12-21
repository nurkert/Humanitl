-- Die Wartung des Agent-Depots behält keine Bodies (GitHub #281).
--
-- Installation, Update, Anmeldung und Konfiguration eines isoliert
-- installierten Agenten laufen in einer Sandbox ohne Projekt. Seit GitHub
-- #281 zeichnet der Proxy ihre Flüsse ohne Bodies auf; diese Migration nimmt
-- einmal heraus, was eine frühere Fassung dort schon aufgezeichnet hat.
--
-- Erkannt wird eine solche Sitzung an ihrem leeren `work_dir`: Der Daemon
-- legt die Zeile seiner Sitzung ohne Ordner an (HUM-532), und erst ein Start
-- mit Projekt trägt ihn ein. Jede Sandbox außer der Wartung startet mit
-- Projekt, und ein Fluss kommt nur aus einer Sandbox über den Proxy. Ein Fluss
-- trägt aber nur die Sitzung des Daemons, nicht die Sandbox: Eine Wartung in
-- einer Sitzung, in der danach auch ein Projekt startete, ist hier nicht von
-- der Arbeit des Agenten zu trennen und behält ihre Bodies, bis die
-- Aufbewahrungsfrist oder das Aufräumen des Projekts sie nimmt.
--
-- Kopfzeilen, Größen, Status und Zeiten bleiben; nur `body_inline` und
-- `blob_sha256` werden leer, und ein Fund im Body verliert seinen
-- `display_prefix`, den Anfang des gefundenen Werts und damit ein Stück des
-- Bodys. `value_hash` bleibt: eine Einwegprüfsumme, über die
-- `findings.ignored_hashes` einen Wert stummschaltet. Die Blob-Dateien kann `SQL` nicht löschen. Sie
-- kommen nach `pending_blob_removals`, und `Recorder::open` entfernt jede,
-- auf die danach keine Zeile mehr zeigt (der Speicher ist
-- inhaltsadressiert, und derselbe Body kann in einer anderen Sitzung stehen),
-- direkt nach dieser Migration und bei jedem späteren Start, solange die
-- Tabelle eine Zeile hat.
CREATE TABLE pending_blob_removals (
  sha256 BLOB PRIMARY KEY
) WITHOUT ROWID;

INSERT OR IGNORE INTO pending_blob_removals (sha256)
SELECT DISTINCT m.blob_sha256
FROM messages m
JOIN flows f ON f.id = m.flow_id
JOIN sessions s ON s.id = f.session_id
WHERE s.work_dir = '' AND m.blob_sha256 IS NOT NULL;

UPDATE messages SET body_inline = NULL, blob_sha256 = NULL
WHERE (body_inline IS NOT NULL OR blob_sha256 IS NOT NULL)
  AND flow_id IN (
    SELECT f.id FROM flows f JOIN sessions s ON s.id = f.session_id WHERE s.work_dir = ''
  );

UPDATE findings SET display_prefix = ''
WHERE location = 'body' AND display_prefix <> ''
  AND flow_id IN (
    SELECT f.id FROM flows f JOIN sessions s ON s.id = f.session_id WHERE s.work_dir = ''
  );
