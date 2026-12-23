//! Werkzeug, das nur die Unit-Tests dieser Crate benutzen.
//!
//! Die Integrationstests unter `tests/` sind eigene Crates und sehen dieses
//! Modul nicht; sie haben dieselbe Funktion in `tests/common/mod.rs`.

#[allow(clippy::expect_used)]
/// Legt ein ausführbares Programm an, ohne dass ein Deskriptor dieses
/// Prozesses darauf offen bleibt.
///
/// **Warum nicht einfach `std::fs::write`.** Ein Testbinary hat viele Fäden,
/// und ein `fork` in einem anderen Faden erbt jeden offenen Deskriptor. Fällt
/// er in das Fenster, in dem die Datei hier zum Schreiben offen ist, hält das
/// Kind sie bis zu seinem eigenen `exec` offen, und unser `exec` bekommt
/// `ETXTBSY` -- „Text file busy". `O_CLOEXEC` hilft nicht, weil das Fenster
/// zwischen `fork` und `exec` liegt. Am 2026-09-07 sind die CI und
/// `verify-commit` daran rot geworden
/// (`find_program_reads_path_from_the_given_env_only` und
/// `a_hanging_call_is_cut_off_and_reported_as_a_timeout`), lokal war es unter
/// Last nie zu sehen; die Suche nach der Ursache kostete beide Male dieselbe
/// Zeit (HUM-134).
///
/// Geschrieben wird deshalb über einen eigenen Prozess: Sein Deskriptor gehört
/// ihm, kein anderer Faden dieses Prozesses kann ihn erben, und wenn `cp`
/// zurück ist, hat niemand die Datei mehr zum Schreiben offen.
///
/// Drei Feinheiten, jede aus dem Review dieses Standes:
/// * Der Name der Quelle wird **angehängt** und nicht ersetzt: Mit
///   `with_extension` trügen `test.sh` und `test.py` denselben Quellnamen, und
///   ein `foo.source` wäre seine eigene Quelle -- das `cp` scheiterte, und das
///   Aufräumen löschte das Programm.
/// * Ein vorhandenes Ziel wird vorher entfernt, damit `cp` eine neue Datei
///   anlegt statt die alte zu leeren; die alte könnte gerade ausgeführt
///   werden, und dann wäre `ETXTBSY` zurück.
/// * Die Quelle wird gelöscht, damit im Verzeichnis nur steht, was der Test
///   angelegt hat.
pub(crate) fn write_program(path: &std::path::Path, body: &str) {
    use std::os::unix::fs::PermissionsExt as _;

    let mut name = path.file_name().expect("a file name").to_os_string();
    name.push(".source");
    let source = path.with_file_name(name);
    std::fs::write(&source, body).expect("the source of the program");
    let _ = std::fs::remove_file(path);
    let status = std::process::Command::new("cp")
        .arg(&source)
        .arg(path)
        .status()
        .expect("cp runs");
    assert!(status.success(), "cp failed: {status}");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .expect("the program is executable");
    std::fs::remove_file(&source).expect("the source is gone");
}

/// Ob der Prozess `pid` noch lebt (HUM-457): Er steht in `/proc` und ist
/// kein Zombie. Ein Zombie läuft nicht mehr; er wartet nur darauf, dass sein
/// Elternprozess ihn einsammelt.
#[cfg(target_os = "linux")]
pub(crate) fn process_alive(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    // Der Zustand steht nach der Klammer um den Namen, und der Name darf
    // selbst Klammern enthalten: also nach der letzten.
    let state = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().next());
    !matches!(state, Some("Z" | "X") | None)
}

thread_local! {
    /// Die Liste, die [`with_admitted`] in diesem Faden einsetzt.
    static ADMITTED: std::cell::Cell<Option<&'static [&'static str]>> =
        const { std::cell::Cell::new(None) };
}

/// Die Liste der zugelassenen Stufen, die `crate::backend::admitted` in
/// diesem Faden statt `crate::ADMITTED_BACKENDS` prüft, falls
/// [`with_admitted`] eine eingesetzt hat.
pub(crate) fn admitted_override() -> Option<&'static [&'static str]> {
    ADMITTED.with(std::cell::Cell::get)
}

/// Führt `run` aus, während in diesem Faden nur die Stufen in `admitted`
/// zugelassen sind (HUM-493).
///
/// Seit HUM-449 ist jede Stufe dieses Builds zugelassen; ohne diesen Eingriff
/// bliebe der Weg der Ablehnung (`SANDBOX_048`) bis zum nächsten Backend
/// ungeprüft. Die Liste gilt je Faden, damit parallel laufende Tests sie nicht
/// sehen, und wird auch nach einem Panik in `run` zurückgesetzt.
pub(crate) fn with_admitted<R>(admitted: &'static [&'static str], run: impl FnOnce() -> R) -> R {
    /// Setzt beim Verlassen die Liste von vorher wieder ein.
    struct Restore(Option<&'static [&'static str]>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ADMITTED.with(|list| list.set(self.0));
        }
    }
    let _restore = Restore(ADMITTED.with(|list| list.replace(Some(admitted))));
    run()
}

/// Ein Wegwerf-Ordner und sein Ort ohne Verweise.
///
/// Die Suche nach Programmen des Systems nennt den Ort, den
/// `canonicalize` liefert. Unter macOS liegt der Ordner für Temporäres hinter
/// einem Verweis (`/var` zeigt auf `/private/var`), und ein Test, der mit
/// `tempdir().path()` vergleicht, wäre dort rot. Wer mit dem Ergebnis einer
/// solchen Suche vergleicht, nimmt den zweiten Wert; der erste hält den
/// Ordner am Leben.
#[allow(clippy::expect_used)]
pub(crate) fn real_tempdir() -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::tempdir().expect("tempdir");
    let real = std::fs::canonicalize(temp.path()).expect("the temporary folder resolves");
    (temp, real)
}
