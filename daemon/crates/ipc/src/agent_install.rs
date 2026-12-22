//! The doctor line `agent_install`: are the programs there that installing
//! an agent in isolation needs (GitHub #188)?
//!
//! An install run downloads and unpacks with programs of this computer, and
//! a signed recipe needs its `gpg`. Before a run the daemon looks them up
//! and refuses with `AGENT_021`
//! ([`humanitl_sandbox::agent::depot::host_programs`]); this line says the
//! same before anyone tries, for every agent that has an install recipe. It
//! reads the sandbox profile and looks at files; it starts nothing.
//!
//! `WARN` and never `FAIL`: no session needs these programs, only an install
//! or update in isolation. And `WARN` only where an agent the person chose
//! and that is not installed yet needs the missing program; otherwise the
//! line is `OK` with `AGENT_021` as a notice (GitHub #265,
//! [`crate::doctor_agents`]). A sandbox profile that cannot be read is `WARN`
//! with `DOCTOR_012`, never `OK`: nothing was looked at. The same holds where
//! the configured backend starts a session from an image and not from the
//! system folders of this computer ([`humanitl_sandbox::sees_host_system`]):
//! the programs of an install script are then the image's, and the line says
//! "not measured" with that reason.

use humanitl_config::SandboxRef;
use humanitl_core::{FixAction, Severity};
use humanitl_sandbox::SandboxProfile;
use humanitl_sandbox::agent::depot::host_programs::{self, HostSearch};
use humanitl_sandbox::agent::depot::{known_agents, maintenance, verify};

use crate::doctor_agents::DoctorAgents;
use crate::{convert, v1};

/// The identifier of the line.
pub const DOCTOR_ID: &str = host_programs::DOCTOR_ID;

/// The prefix of the lines per agent of the isolated installation
/// (`crate::agents::insert_doctor_lines`); this line follows them.
const DEPOT_LINE_PREFIX: &str = "agent-depot-";

/// Where a maintenance run of this configuration looks for the programs of
/// an install script: in `profile`, the sandbox profile of the configuration,
/// and only when the backend that `sandbox` and the profile choose starts a
/// session from the system folders of this computer. The same search as
/// before a run.
#[must_use]
pub fn host_search(sandbox: &SandboxRef, profile: &SandboxProfile) -> HostSearch {
    HostSearch::of_profile(profile).seeing_host_system(humanitl_sandbox::sees_host_system(
        sandbox,
        &profile.sandbox.backend,
    ))
}

/// The line for a maintenance run that looks with `search`
/// ([`host_search`]); `None` when the sandbox profile of the configuration
/// cannot be read. `agents` says which agents the person chose and which
/// are installed ([`DoctorAgents::stake`]).
#[must_use]
pub fn doctor_line(search: Option<&HostSearch>, agents: &DoctorAgents) -> v1::DoctorCheck {
    let Some(search) = search else {
        return to_check(&host_programs::unmeasured(
            "the sandbox profile of the configuration cannot be read",
            Some(FixAction::CopyCommand(
                "humanitl config get sandbox.profile".to_owned(),
            )),
        ));
    };
    let weighed: Vec<_> = known_agents()
        .iter()
        .map(|agent| (*agent, agents.stake(agent)))
        .collect();
    let line = host_programs::doctor_line(
        &weighed,
        maintenance::host_platform(),
        search,
        verify::host_gpg().as_deref(),
        host_programs::Installer::of_this_computer(),
    );
    to_check(&line)
}

/// `WARN` for a warning, `OK` for a notice or nothing (GitHub #265).
fn to_check(line: &host_programs::DoctorLine) -> v1::DoctorCheck {
    let status = if line
        .finding
        .as_ref()
        .is_some_and(|found| found.severity >= Severity::Warning)
    {
        v1::CheckStatus::Warn
    } else {
        v1::CheckStatus::Ok
    };
    v1::DoctorCheck {
        id: DOCTOR_ID.to_owned(),
        status: status.into(),
        evidence: line.evidence.clone(),
        diagnostic: line.finding.as_ref().map(convert::diagnostic_to_proto),
    }
}

/// Puts the line `agent_install` behind the lines per agent of the isolated
/// installation; without them behind `rules`, else `inference`, else
/// `egress`, else at the end. The place is the same whichever of those lines
/// the caller inserted before.
pub fn insert_doctor_line(
    report: &mut v1::DoctorReport,
    search: Option<&HostSearch>,
    agents: &DoctorAgents,
) {
    let line = doctor_line(search, agents);
    let after = |id: &str| report.checks.iter().position(|check| check.id == id);
    let at = report
        .checks
        .iter()
        .rposition(|check| check.id.starts_with(DEPOT_LINE_PREFIX))
        .or_else(|| after(crate::rules_doctor::DOCTOR_ID))
        .or_else(|| after(crate::cloud::DOCTOR_ID))
        .or_else(|| after("egress"))
        .map_or(report.checks.len(), |index| index + 1);
    report.checks.insert(at, line);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_core::Diagnostic;
    use humanitl_core::diagnostics::codes::AGENT_021;

    use super::*;

    fn check(id: &str) -> v1::DoctorCheck {
        v1::DoctorCheck {
            id: id.to_owned(),
            status: v1::CheckStatus::Ok.into(),
            evidence: String::new(),
            diagnostic: None,
        }
    }

    fn ids(report: &v1::DoctorReport) -> Vec<&str> {
        report
            .checks
            .iter()
            .map(|check| check.id.as_str())
            .collect()
    }

    /// A missing program is a warning with `AGENT_021`, never a failure.
    #[test]
    fn a_missing_program_is_a_warning_with_its_finding() {
        let warning = Diagnostic::builder(AGENT_021, Severity::Warning)
            .why("installing Stand-in in isolation needs programs of this computer")
            .build();
        let line = to_check(&host_programs::DoctorLine {
            evidence: "curl missing for installing Stand-in in isolation".to_owned(),
            finding: Some(warning),
        });
        assert_eq!(line.id, "agent_install");
        assert_eq!(line.status, i32::from(v1::CheckStatus::Warn));
        assert_eq!(line.diagnostic.unwrap().code, "AGENT_021");

        let fine = to_check(&host_programs::DoctorLine {
            evidence: "curl found for installing Stand-in in isolation".to_owned(),
            finding: None,
        });
        assert_eq!(fine.status, i32::from(v1::CheckStatus::Ok));
        assert_eq!(fine.diagnostic, None);
    }

    /// `ok` means looked at and in order: without a profile nothing was
    /// looked at, and the line says so.
    #[test]
    fn a_profile_that_cannot_be_read_is_not_measured_never_ok() {
        let line = doctor_line(None, &DoctorAgents::default());
        assert_eq!(line.status, i32::from(v1::CheckStatus::Warn));
        assert!(
            line.evidence.starts_with("not measured: "),
            "{}",
            line.evidence
        );
        assert_eq!(line.diagnostic.unwrap().code, "DOCTOR_012");
    }

    #[test]
    fn the_line_follows_the_lines_of_the_isolated_installation() {
        let report_of = |ids: &[&str]| v1::DoctorReport {
            checks: ids.iter().copied().map(check).collect(),
            ..v1::DoctorReport::default()
        };
        let mut report = report_of(&[
            "llm",
            "egress",
            "inference",
            "rules",
            "agent-depot-claude",
            "agent-depot-codex",
            "tray",
        ]);
        insert_doctor_line(&mut report, None, &DoctorAgents::default());
        assert_eq!(
            ids(&report),
            [
                "llm",
                "egress",
                "inference",
                "rules",
                "agent-depot-claude",
                "agent-depot-codex",
                "agent_install",
                "tray"
            ]
        );

        // Without them: behind `rules`, `inference`, `egress`, in this
        // order, else at the end.
        for (before, expected) in [
            (
                &["llm", "egress", "inference", "rules", "tray"][..],
                &[
                    "llm",
                    "egress",
                    "inference",
                    "rules",
                    "agent_install",
                    "tray",
                ][..],
            ),
            (
                &["llm", "egress", "inference", "tray"],
                &["llm", "egress", "inference", "agent_install", "tray"],
            ),
            (
                &["llm", "egress", "tray"],
                &["llm", "egress", "agent_install", "tray"],
            ),
            (&["llm", "tray"], &["llm", "tray", "agent_install"]),
            (&[], &["agent_install"]),
        ] {
            let mut report = report_of(before);
            insert_doctor_line(&mut report, None, &DoctorAgents::default());
            assert_eq!(ids(&report), expected);
        }
    }

    /// The bundled profile on this machine: the line names the programs of
    /// the known recipes, found or missing, and is never a failure.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_line_of_the_bundled_profile_names_the_programs() {
        let text = include_str!("../../../../profiles/sandbox/default.toml");
        let profile: SandboxProfile = toml::from_str(text).unwrap();
        let search = host_search(&SandboxRef::default(), &profile);
        assert!(search.measures());
        let line = doctor_line(Some(&search), &DoctorAgents::default());
        assert_ne!(line.status, i32::from(v1::CheckStatus::Fail));
        assert!(line.evidence.contains("curl"), "{}", line.evidence);
        assert!(line.evidence.ends_with("in isolation"), "{}", line.evidence);
    }

    /// Review of GitHub #188: where the configured backend starts a session
    /// from an image, `/usr` of this computer says nothing about an install
    /// run. The line is then "not measured" with that reason (or names a
    /// missing `gpg`, which the daemon runs here), never `OK` and never a
    /// word about a program of the script.
    ///
    /// Mutation proof: a `host_search` that leaves out the question to the
    /// backend gives the ordinary line with `curl` in it, and this fails.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_backend_that_starts_from_an_image_is_not_measured() {
        const IMAGE: &str = "registry.test/base@sha256:\
             0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let text = include_str!("../../../../profiles/sandbox/default.toml");
        let profile: SandboxProfile = toml::from_str(text).unwrap();
        // Every backend this build admits, each with an image named as its
        // root: exactly one of them takes it, and none does without it.
        let mut from_image = Vec::new();
        for stage in humanitl_sandbox::ADMITTED_BACKENDS {
            let name = stage.split('/').next().unwrap();
            let sandbox: SandboxRef = toml::from_str(&format!("backend = \"{name}\"")).unwrap();
            assert!(host_search(&sandbox, &profile).measures(), "{name}");
            let with_image = humanitl_sandbox::with_image_root(&sandbox, IMAGE);
            if !host_search(&with_image, &profile).measures() {
                from_image.push(with_image);
            }
        }
        assert_eq!(from_image.len(), 1, "{from_image:?}");
        let search = host_search(&from_image[0], &profile);
        assert!(!search.measures());
        let line = doctor_line(Some(&search), &DoctorAgents::default());
        assert_eq!(line.status, i32::from(v1::CheckStatus::Warn));
        assert!(!line.evidence.contains("curl"), "{}", line.evidence);
        let found = line.diagnostic.expect("never an OK");
        if verify::host_gpg().is_some() {
            assert_eq!(
                line.evidence,
                format!(
                    "{}: {}",
                    humanitl_sandbox::doctor::NOT_MEASURED,
                    host_programs::NOT_FROM_HOST
                )
            );
            assert_eq!(found.code, "DOCTOR_012");
        } else {
            assert!(
                line.evidence.starts_with("gpg missing for installing "),
                "{}",
                line.evidence
            );
            assert_eq!(found.code, "AGENT_021");
        }
    }
}
