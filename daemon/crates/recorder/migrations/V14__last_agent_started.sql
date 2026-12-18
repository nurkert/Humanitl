-- Wann in einem Projekt zuletzt ein Agent startete (GitHub #214).
--
-- `last_started` ist der letzte Start, auch einer mit eigenem Befehl
-- (`humanitl run -- make test`); `last_agent` bleibt dabei stehen, weil kein
-- Agent lief. Der zuletzt benutzte Agent auf diesem Rechner war bis hierhin
-- `last_agent` der Zeile mit dem spätesten `last_started`: Ein eigener Befehl
-- in einem Ordner, der zuletzt pi startete, machte pi so wieder zum zuletzt
-- benutzten, auch wenn danach anderswo Codex lief. `last_agent_started` ist
-- der Zeitpunkt des letzten Starts mit Agent, und nach ihm wird sortiert.
--
-- Bestandszeilen mit Agent bekommen `last_started`: Ob ihr letzter Start ein
-- eigener Befehl war, steht nirgends. Der nächste Start mit Agent setzt den
-- richtigen Wert. Zeiten in Unix-Millisekunden UTC wie überall.
ALTER TABLE projects ADD COLUMN last_agent_started INTEGER;

UPDATE projects SET last_agent_started = last_started
WHERE last_agent IS NOT NULL AND last_started IS NOT NULL;
