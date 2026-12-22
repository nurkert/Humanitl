-- Zugangsdaten in Kopfzeilen stehen nicht mehr im Klartext (GitHub #312).
--
-- Seit GitHub #312 maskiert die Aufzeichnung den Wert jeder Kopfzeile, die
-- Zugangsdaten trägt (`humanitl_core::credential_header`). Was eine frühere
-- Fassung geschrieben hat, bereinigt `credential_rows::Rework` im
-- Schreib-Thread, während der Hintergrunddienst schon arbeitet: `SQL` kann die
-- Kopfzeilen nicht zerlegen, und eine große Aufzeichnung braucht Minuten.
-- Diese Migration merkt nur vor, was in welcher Reihenfolge (`turn`) zu tun
-- ist. `position` ist der Stand eines Schritts; er streicht seine Zeile, wenn
-- er fertig ist, und danach läuft nichts davon noch einmal.
CREATE TABLE IF NOT EXISTS pending_steps (
  step     TEXT PRIMARY KEY,
  turn     INTEGER NOT NULL,
  position INTEGER NOT NULL
) WITHOUT ROWID;

INSERT OR IGNORE INTO pending_steps (step, turn, position) VALUES
  ('mask_headers', 1, -9223372036854775808),
  ('clear_prefixes', 2, -9223372036854775808),
  ('rewrite_file', 3, 0),
  ('truncate_log', 4, 0);
