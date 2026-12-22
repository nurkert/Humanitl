//! Die Doctor-Zeile `isolation_level`: Nennt die Konfiguration noch die
//! entfallene Isolationsstufe mit Podman (GitHub #297, ADR-0031)?
//!
//! Die Zeile steht nur dann im Bericht, ganz vorn und als `FAIL`: Solange die
//! Wahl gespeichert ist, lehnt jeder Start sie mit `SANDBOX_057` ab, und kein
//! Backend der Liste ist gewählt, dessen Gruppe es sonst sagte. Ohne sie sähe
//! ein Rechner, auf dem nichts startet, gesund aus.

use humanitl_config::Resolved;

use crate::{convert, v1};

/// Der Bezeichner der Zeile.
pub const DOCTOR_ID: &str = "isolation_level";

/// Setzt die Zeile an den Anfang, wenn `resolved` noch die entfallene Stufe
/// wählt; sonst bleibt der Bericht, wie er ist.
pub fn insert_doctor_line(report: &mut v1::DoctorReport, resolved: &Resolved) {
    let Err(refused) = humanitl_sandbox::refuse_removed_level(resolved) else {
        return;
    };
    report.checks.insert(
        0,
        v1::DoctorCheck {
            id: DOCTOR_ID.to_owned(),
            status: v1::CheckStatus::Fail.into(),
            evidence: "the chosen isolation level no longer exists; no session starts until \
                       another one is chosen"
                .to_owned(),
            diagnostic: Some(convert::diagnostic_to_proto(&refused)),
        },
    );
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_config::{Sources, load};

    use super::*;

    fn report_for(backend: &str) -> v1::DoctorReport {
        let resolved = load(&Sources::empty().with_cli([("sandbox.backend", backend)]))
            .expect("an old choice still loads");
        let mut report = v1::DoctorReport {
            checks: vec![v1::DoctorCheck {
                id: "userns".to_owned(),
                ..v1::DoctorCheck::default()
            }],
            ..v1::DoctorReport::default()
        };
        insert_doctor_line(&mut report, &resolved);
        report
    }

    /// Der Doctor öffnet mit einer alten Wahl und sagt rot, dass nichts
    /// startet, samt dem nächsten Schritt; ohne sie bleibt der Bericht gleich.
    #[test]
    fn a_saved_removed_level_is_the_first_and_a_failing_line() {
        let report = report_for(humanitl_sandbox::REMOVED_BACKEND);
        let line = &report.checks[0];
        assert_eq!(line.id, DOCTOR_ID);
        assert_eq!(line.status, i32::from(v1::CheckStatus::Fail));
        let found = line.diagnostic.as_ref().expect("a finding");
        assert_eq!(found.code, "SANDBOX_057");
        assert!(found.fix.is_some());
        assert_eq!(report_for("auto").checks.len(), 1);
    }
}
