//! Tests of the cause a failed install names (GitHub #188): the host
//! programs checked before the run, and the run's exit status and last
//! output in `AGENT_011`.
//!
//! The stand-in recipes run under `/bin/sh` on the host, as in the other
//! tests of this module; nothing reaches a network or a real vendor.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

use humanitl_core::diagnostics::codes::AGENT_021;
use humanitl_core::{FixAction, SecretMasks};

use super::tests::{Fixture, assert_failed_at};
use super::*;
use crate::agent::SandboxView;
use crate::agent::depot::recipe::{DepotRecipe, HostProgram, LoginFlow};
use crate::agent::depot::run_output::{RunOutput, RunTail};
use crate::agent::depot::{InstallHost, SignedManifest};
use crate::os_release::PackageManager;

const PLATFORMS: &[(HostPlatform, &str)] = &[(HostPlatform::LinuxX64, "linux-x64")];

const HOSTS: &[InstallHost] = &[InstallHost {
    host: "downloads.standin.test",
    evidence: "https://standin.test/docs",
}];

/// A recipe whose run writes two lines, one of them coloured and with a
/// secret in it, and ends with status 7, as a failed download would.
const FAILING_SCRIPT: &str = r#"echo "stand-in: fetching version"
printf '\033[31mstand-in: the download of %s failed\033[0m\n' "$STANDIN_TOKEN" >&2
exit 7
"#;

const fn stand_in(install: &InstallRecipe) -> DepotRecipe {
    DepotRecipe {
        program: "standin",
        config_env: Some("STANDIN_CONFIG_DIR"),
        update_off: &[],
        credential_file: None,
        install: Some(*install),
        install_refused: None,
        vendor: None,
        config_refused: None,
        login: LoginFlow::ApiKeyOnly,
        credential_format: None,
        login_run: None,
        latest: None,
        command_keys: &[],
    }
}

const fn recipe(script: &'static str, programs: &'static [HostProgram]) -> InstallRecipe {
    InstallRecipe {
        script,
        host_programs: programs,
        hosts: HOSTS,
        program: "standin",
        expected: &[],
        platforms: PLATFORMS,
        signature: None,
        checksums: None,
        release_digest: None,
        source: "https://downloads.standin.test/releases",
    }
}

static FAILING: KnownAgent = KnownAgent {
    id: "failing",
    display_name: "Failing",
    program: "standin",
    host_installs: &["/usr/bin/standin"],
    recipe: Some(stand_in(&recipe(FAILING_SCRIPT, &[]))),
};

/// A recipe that declares a program no host has, beside one every host has.
static NEEDY: KnownAgent = KnownAgent {
    id: "needy",
    display_name: "Needy",
    program: "standin",
    host_installs: &["/usr/bin/standin"],
    recipe: Some(stand_in(&recipe(
        "exit 0\n",
        &[
            HostProgram::always("env"),
            HostProgram::always("no-such-program-188"),
        ],
    ))),
};

static CONTENT: KnownAgent = KnownAgent {
    id: "content",
    display_name: "Content",
    program: "standin",
    host_installs: &["/usr/bin/standin"],
    recipe: Some(stand_in(&recipe("exit 0\n", &[HostProgram::always("env")]))),
};

static SIGNED_ONLY: KnownAgent = KnownAgent {
    id: "signedonly",
    display_name: "Signed",
    program: "standin",
    host_installs: &["/usr/bin/standin"],
    recipe: Some(stand_in(&InstallRecipe {
        signature: Some(SignedManifest {
            fingerprint: "0123456789ABCDEF0123456789ABCDEF01234567",
            checksum_pointer: "/platforms/{platform}/checksum",
            version_pointer: "/version",
            evidence: "https://standin.test/docs",
        }),
        ..recipe("exit 0\n", &[])
    })),
};

/// The search of the bundled profile on this host: `/usr` as the sandbox
/// sees it, `/bin` a link into it.
fn search() -> HostSearch {
    HostSearch::new(
        SandboxView::same_path(
            vec![PathBuf::from("/usr")],
            vec![(PathBuf::from("/bin"), PathBuf::from("usr/bin"))],
        ),
        "/usr/local/bin:/usr/bin:/bin",
    )
}

fn prepared(fixture: &Fixture, agent: &'static KnownAgent) -> MaintenanceRun {
    match fixture
        .prepare(agent, MaintenanceTask::Install, None)
        .unwrap()
    {
        Maintenance::Run(run) => *run,
        other => panic!("expected a run, got {other:?}"),
    }
}

/// Runs the script of `run` on the host as the sandbox would and keeps what
/// it wrote the way the daemon does: both streams into one [`RunTail`].
fn run_and_keep(run: &MaintenanceRun, masks: &SecretMasks, token: &str) -> RunEnd {
    let output = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(run.script())
        .env_clear()
        .envs(run.env_for(run.home()))
        .env("PATH", "/usr/bin:/bin")
        .env("STANDIN_TOKEN", token)
        .output()
        .unwrap();
    let mut tail = RunTail::for_task(run.kind().task).expect("an install keeps its output");
    tail.push(&output.stdout);
    tail.push(&output.stderr);
    RunEnd::new(output.status.code(), false, Some(&tail), masks)
}

/// Acceptance criterion 1: an install whose recipe declares a program that
/// does not exist is refused before anything runs, and the finding names
/// the program.
#[test]
fn an_install_with_a_missing_host_program_is_refused_before_the_run() {
    let fixture = Fixture::new();
    let run = prepared(&fixture, &NEEDY);
    let found = run
        .check_host_programs_with(&search(), Some(PackageManager::Apt.into()))
        .unwrap_err();
    assert_eq!(found.code, AGENT_021, "{}", found.why);
    assert!(
        found
            .why
            .starts_with("the install of Needy needs programs of this computer that are missing: no-such-program-188;"),
        "{}",
        found.why
    );
    // What is there is not named as missing.
    assert!(!found.why.contains("env"), "{}", found.why);
    // A name out of a recipe never becomes a package name in a command
    // for `sudo`: the table of packages does not know this program, so the
    // finding carries no command and says why.
    assert_eq!(found.fix, None);
    assert!(
        found
            .why
            .contains("no package is known here for no-such-program-188"),
        "{}",
        found.why
    );
    // Nothing ran and nothing was written: the script would have made
    // `out/` in the run's home, and no depot exists.
    assert!(!fixture.depot(&NEEDY).exists());
    let home = run.home().to_path_buf();
    assert_eq!(std::fs::read_dir(home.join(OUT_DIR)).unwrap().count(), 0);
    drop(run);
    assert!(!home.exists(), "the work directory goes with the run");

    // The same check lets a run through whose programs are all there.
    let content = prepared(&fixture, &CONTENT);
    content
        .check_host_programs_with(&search(), Some(PackageManager::Apt.into()))
        .unwrap();
}

/// Review of GitHub #188: on a backend whose sandbox starts from an image,
/// the same recipe on the same host is not refused. The run sees the
/// image's `/usr`, not this computer's, so a program missing here proves
/// nothing; the run itself names its cause if the image lacks it too.
#[test]
fn a_run_that_starts_from_an_image_is_not_refused_for_a_program_of_this_computer() {
    let fixture = Fixture::new();
    let run = prepared(&fixture, &NEEDY);
    assert_eq!(
        run.missing_host_programs(&search()),
        ["no-such-program-188"],
        "the control: this computer lacks it"
    );
    let from_image = search().seeing_host_system(false);
    assert!(run.missing_host_programs(&from_image).is_empty());
    run.check_host_programs_with(&from_image, Some(PackageManager::Apt.into()))
        .unwrap();
    // `gpg` is the daemon's program and is checked whatever the sandbox
    // starts from.
    let signed = prepared(&fixture, &SIGNED_ONLY).with_gpg(None);
    let found = signed
        .check_host_programs_with(&from_image, Some(PackageManager::Apt.into()))
        .unwrap_err();
    assert_eq!(found.code, AGENT_021, "{}", found.why);
    assert!(found.why.contains("missing: gpg;"), "{}", found.why);
}

/// A signed recipe needs the host's `gpg`, which the daemon runs: without
/// it the install is refused before the run, not after the download.
#[test]
fn a_signed_install_without_gpg_is_refused_before_the_run() {
    let fixture = Fixture::new();
    let run = prepared(&fixture, &SIGNED_ONLY).with_gpg(None);
    let found = run
        .check_host_programs_with(&search(), Some(PackageManager::Zypper.into()))
        .unwrap_err();
    assert_eq!(found.code, AGENT_021);
    assert!(found.why.contains("missing: gpg;"), "{}", found.why);
    assert_eq!(
        found.fix,
        Some(FixAction::CopyCommand(
            "sudo zypper install gpg2".to_owned()
        ))
    );
    let with_gpg = prepared(&Fixture::new(), &SIGNED_ONLY).with_gpg(Some("/usr/bin/gpg".into()));
    with_gpg.check_host_programs_with(&search(), None).unwrap();
}

/// Acceptance criterion 2: a run that ends with an error gives `AGENT_011`
/// whose cause holds the exit status and the last output of the run, in one
/// line, without the colour the run wrote and with a known secret masked.
///
/// Mutation proof (GitHub #188): a `RunEnd::new` that drops the output
/// (`RunOutput::NotKept` for every run) turns this red.
#[test]
fn a_failed_run_names_its_exit_status_and_its_last_output() {
    const TOKEN: &str = "sk-standin-0123456789abcdef";
    let fixture = Fixture::new();
    let masks = SecretMasks::default();
    masks.add(TOKEN);
    let run = prepared(&fixture, &FAILING);
    let end = run_and_keep(&run, &masks, TOKEN);
    assert_eq!(end.code, Some(7));
    let found = run.commit_at(end, "t").unwrap_err();
    assert_failed_at(&found, "run");
    assert_eq!(
        found.why,
        "the install or update of failing failed at the step run: the maintenance run ended \
         with exit status 7; its last output: stand-in: fetching version | stand-in: the \
         download of •••• failed; nothing was taken over, the isolated installation is as it was"
    );
    assert!(!found.why.chars().any(char::is_control), "{:?}", found.why);
    assert!(
        !found.why.contains("output in the terminal"),
        "{}",
        found.why
    );
    assert!(!fixture.depot(&FAILING).exists());
}

/// A run that ended with status 0 is taken over as before, whatever it
/// wrote; and a run whose sandbox failed a check is not, whatever its
/// status.
#[test]
fn the_status_decides_and_the_output_only_explains() {
    let fixture = Fixture::new();
    let run = prepared(&fixture, &FAILING);
    let found = run
        .commit_at(
            RunEnd {
                code: Some(0),
                check_failed: true,
                output: RunOutput::Lines("all good".to_owned()),
            },
            "t",
        )
        .unwrap_err();
    assert_failed_at(&found, "run");
    assert!(
        found.why.contains("failed an isolation check"),
        "{}",
        found.why
    );
}
