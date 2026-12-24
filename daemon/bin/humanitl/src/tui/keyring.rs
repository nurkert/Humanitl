//! Was ein Stand des Daemons über den Schlüsselbund sagt (GitHub #334), für
//! die Befehle und die Bildschirme im Terminal.

use humanitl_ipc::v1;

/// Der Hinweis, solange etwas im Schlüsselbund abgelegt oder entfernt wird: Ein gesperrter
/// fragt in einem Fenster nach seinem Passwort.
pub fn keyring_window_hint() -> String {
    format!(
        "If the system keyring asks for its password in a window, answer it there; Humanitl \
         waits up to {} s.",
        humanitl_config::secret::PERSON_TIMEOUT.as_secs()
    )
}

/// Ob der Schlüssel hinter einem gesperrten Schlüsselbund liegt: hinterlegt,
/// nur nicht lesbar (`CONFIG_026`, GitHub #334).
pub fn keyring_locked(status: &v1::LlmKeyStatus) -> bool {
    status.set && names_locked_keyring(&status.diagnostics)
}

/// Dasselbe für die Zugangsdaten des Entscheidungs-Proxys.
pub fn credentials_locked(status: &v1::EgressStatus) -> bool {
    status.auth_set && names_locked_keyring(&status.diagnostics)
}

fn names_locked_keyring(found: &[v1::Diagnostic]) -> bool {
    found.iter().any(|found| found.code == "CONFIG_026")
}

/// Ob der Schlüsselbund nicht rechtzeitig nach dem Eintrag `key_ref` befragt
/// werden konnte (`CONFIG_030`): Dann weiß niemand, ob etwas hinterlegt ist.
/// Ohne Verweis ist nichts hinterlegt; der Befund spricht dann nach einem
/// Entfernen von einem früheren Eintrag.
pub fn keyring_silent(key_ref: &str, found: &[v1::Diagnostic]) -> bool {
    !key_ref.is_empty() && found.iter().any(|found| found.code == "CONFIG_030")
}

/// Ob die Antwort auf das Ablegen sagt, dass der Schlüssel liegt. Schwieg
/// der Schlüsselbund erst beim Nachlesen (`CONFIG_030`), ist er abgelegt: Ein
/// gescheitertes Ablegen ist ein Fehler des Aufrufs, keine Antwort.
pub fn stored_now(answer: &v1::LlmKeyStatus) -> bool {
    answer.set || keyring_silent(&answer.key_ref, &answer.diagnostics)
}
