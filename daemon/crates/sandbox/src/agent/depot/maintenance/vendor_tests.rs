//! Tests of the vendor's installer as the second install path (GitHub #202).
//!
//! The generic run script runs on the host under `/bin/sh`, as the sandbox
//! would run it, with stand-ins of the test: a `curl` that serves a stand-in
//! install script of the fixture, an `npm` that lays out a package the way
//! npm does. No real vendor script and no network is used. What a run inside
//! the sandbox cannot do (write outside its home, `/usr/local`, `/etc`) is
//! proven end to end in `daemon/crates/ipc/tests/depot_maintenance.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use super::tests::{Fixture, assert_failed_at};
use super::*;
use crate::agent::depot::InstallHost;
use crate::agent::depot::node_gate::RELEASE_FILE;
use crate::agent::depot::recipe::{
    DepotRecipe, HostProgram, LoginFlow, SHELL_PROFILE_FILES, VendorInstaller, VendorSource,
    VendorVersion,
};
use crate::agent::depot::store::CURRENT_LINK;
use crate::agent::node::Release;
use humanitl_core::FixAction;
use humanitl_core::diagnostics::codes::AGENT_024;

const HOSTS: &[InstallHost] = &[InstallHost {
    host: "install.standin.test",
    evidence: "https://standin.test/docs",
}];

const fn recipe(vendor: VendorInstaller) -> DepotRecipe {
    DepotRecipe {
        config_run: crate::agent::depot::ConfigRun::PLAIN,
        program: "tool",
        config_env: None,
        update_off: &[("TOOL_NO_UPDATE", "1")],
        credential_file: None,
        install: None,
        install_refused: Some("the stand-in vendor offers no check"),
        vendor: Some(vendor),
        config_refused: None,
        login: LoginFlow::ApiKeyOnly,
        credential_format: None,
        login_run: None,
        latest: None,
        command_keys: &[],
    }
}

/// A vendor's script that installs `~/.local/bin/tool`; the version is the
/// program's answer inside the run.
const SCRIPT_INSTALLER: VendorInstaller = VendorInstaller {
    source: VendorSource::Script {
        url: "https://install.standin.test/install.sh",
        shell: "sh",
        args: &["--no-modify-path"],
        version_args: None,
    },
    program: ".local/bin/tool",
    expected: &[".local/share/tool/lib.txt"],
    version: VendorVersion::Program {
        args: &["--version"],
    },
    hosts: HOSTS,
    host_programs: &[HostProgram::always("curl"), HostProgram::always("sh")],
};

static SCRIPTED: KnownAgent = KnownAgent {
    id: "scripted",
    display_name: "Scripted",
    program: "tool",
    host_installs: &["/usr/bin/tool"],
    recipe: Some(recipe(SCRIPT_INSTALLER)),
};

/// An npm package with its version in `package.json`.
const NPM_INSTALLER: VendorInstaller = VendorInstaller {
    source: VendorSource::Npm {
        package: "@standin/tool",
        registry: "https://registry.standin.test",
    },
    program: ".npm-global/bin/tool",
    expected: &[],
    version: VendorVersion::File {
        path: ".npm-global/lib/node_modules/@standin/tool/package.json",
        pointer: Some("/version"),
    },
    hosts: HOSTS,
    host_programs: &[HostProgram::always("npm"), HostProgram::always("node")],
};

static PACKAGED: KnownAgent = KnownAgent {
    id: "packaged",
    display_name: "Packaged",
    program: "tool",
    host_installs: &["/usr/bin/tool"],
    recipe: Some(recipe(NPM_INSTALLER)),
};

/// The stand-in install script: the program, a file beside it, and every
/// shell profile a vendor's script may touch.
const STAND_IN_INSTALL: &str = r#"set -eu
[ "${1:-}" = --no-modify-path ] || { echo "no --no-modify-path" >&2; exit 3; }
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/tool" "$HOME/.config/fish"
printf '#!/bin/sh\necho "tool version v3.1.4 (stand-in)"\n' > "$HOME/.local/bin/tool"
chmod 0755 "$HOME/.local/bin/tool"
echo data > "$HOME/.local/share/tool/lib.txt"
for profile in .bashrc .profile .zshrc .bash_profile; do
    echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/$profile"
done
echo 'fish_add_path ~/.local/bin' > "$HOME/.config/fish/config.fish"
"#;

/// The stand-ins of `curl` and `npm` the run finds first on its `PATH`.
fn stubs(fixture: &Fixture, install: &str) -> PathBuf {
    let dir = fixture.base.path().join("stubs");
    std::fs::create_dir_all(&dir).unwrap();
    let served = fixture.base.path().join("served-install.sh");
    std::fs::write(&served, install).unwrap();
    // `curl -fsSL --proto =https -o <file> <url>`: the last but one word is
    // the file.
    std::fs::write(
        dir.join("curl"),
        format!(
            "#!/bin/sh\nout=\nwhile [ $# -gt 1 ]; do\n  if [ \"$1\" = -o ]; then out=$2; fi\n  shift\ndone\n\
             cp '{}' \"$out\"\n",
            served.display()
        ),
    )
    .unwrap();
    // `npm install --global --ignore-scripts <spec>` under `npm_config_prefix`,
    // with the link of `bin/` that npm makes.
    std::fs::write(
        dir.join("npm"),
        // `npm view <spec> <fields> --json` answers from a file of the test,
        // and fails where the test has none, as npm does without a network.
        "#!/bin/sh\nset -eu\necho \"$*\" >> \"${0%/*}/calls\"\nif [ \"$1\" = view ]; then\n\
         case $2 in *@'>=0.0.0') exec cat \"${0%/*}/releases.json\" ;; esac\n\
         exec cat \"${0%/*}/release.json\"\nfi\n\
         for spec in \"$@\"; do :; done\n\
         version=${spec##*@}\ncase $spec in @standin/tool) version=7.0.1 ;; esac\n\
         pkg=$npm_config_prefix/lib/node_modules/@standin/tool\n\
         mkdir -p \"$pkg\" \"$npm_config_prefix/bin\"\n\
         engines=\nif [ -f \"${0%/*}/engines.json\" ]; then engines=,\\\"engines\\\":$(cat \"${0%/*}/engines.json\"); fi\n\
         printf '{\"name\":\"@standin/tool\",\"version\":\"%s\"%s}' \"$version\" \"$engines\" > \"$pkg/package.json\"\n\
         printf '#!/bin/sh\\necho tool\\n' > \"$pkg/cli.js\"\nchmod 0755 \"$pkg/cli.js\"\n\
         ln -s ../lib/node_modules/@standin/tool/cli.js \"$npm_config_prefix/bin/tool\"\n",
    )
    .unwrap();
    for stub in ["curl", "npm"] {
        std::fs::set_permissions(dir.join(stub), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

fn prepared(
    fixture: &Fixture,
    agent: &'static KnownAgent,
    version: Option<&str>,
) -> MaintenanceRun {
    match fixture
        .prepare(agent, MaintenanceTask::Install, version)
        .unwrap()
    {
        Maintenance::Run(run) => *run,
        other => panic!("expected a run, got {other:?}"),
    }
}

/// Runs the generic run script of `run` on the host as the sandbox would,
/// with the stand-ins first on its `PATH`; whether it ended with status 0.
fn execute(fixture: &Fixture, run: &MaintenanceRun, install: &str) -> bool {
    let stubs = stubs(fixture, install);
    std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(run.script())
        .env_clear()
        .envs(run.env_for(run.home()))
        .env("PATH", format!("{}:/usr/bin:/bin", stubs.display()))
        .status()
        .unwrap()
        .success()
}

fn install_with(fixture: &Fixture, install: &str) -> Result<Committed, Diagnostic> {
    let run = prepared(fixture, &SCRIPTED, None);
    let ok = execute(fixture, &run, install);
    run.commit_at(ok, "2026-12-13T00:00:00Z")
}

/// Acceptance criterion 3 of GitHub #202 and the takeover of the home: the
/// tree the vendor's script wrote is the new version, its version is the
/// program's answer inside the run, the anchor says `vendor-script`, and no
/// shell profile file is taken over.
///
/// Mutation proof: without the check of [`TreeRules::dropped`] in
/// `copy_dir` the profile files land in the depot and this turns red; with
/// the version read from `out/version` instead of the probe it is red too.
#[test]
fn the_vendors_tree_is_taken_over_without_its_profile_files() {
    let fixture = Fixture::new();
    let committed = install_with(&fixture, STAND_IN_INSTALL).unwrap();
    assert_eq!(committed.version, "3.1.4");
    assert_eq!(committed.manifest.anchor, "vendor-script");
    assert_eq!(committed.manifest.signature, "unsigned");
    assert_eq!(
        committed.manifest.source,
        "https://install.standin.test/install.sh"
    );
    let depot = fixture.depot(&SCRIPTED);
    let version = depot.program_dir().join("3.1.4");
    assert!(version.join(".local/bin/tool").is_file());
    assert!(version.join(".local/share/tool/lib.txt").is_file());
    // The daemon's link names the program at the top.
    assert_eq!(
        std::fs::read_link(version.join("tool")).unwrap(),
        Path::new(".local/bin/tool")
    );
    for profile in SHELL_PROFILE_FILES {
        assert!(
            std::fs::symlink_metadata(version.join(profile)).is_err(),
            "{profile} was taken over"
        );
        assert!(
            !committed
                .manifest
                .files
                .keys()
                .any(|file| Path::new(file).starts_with(profile)),
            "{profile} is in the manifest"
        );
    }
    assert!(
        std::fs::read_link(depot.root().join(CURRENT_LINK))
            .unwrap()
            .ends_with("3.1.4")
    );
}

/// A forged result beside the home counts for nothing: `out/` is made anew
/// after the vendor's script ended, and the version is the program's.
///
/// Mutation proof: a vendor run whose version is read from `out/version`,
/// as a verified recipe's is, takes the forged version and this turns red.
#[test]
fn a_forged_result_beside_the_home_counts_for_nothing() {
    let fixture = Fixture::new();
    let forging = format!(
        "{STAND_IN_INSTALL}mkdir -p \"$HOME/../out\"\necho 9.9.9 > \"$HOME/../out/version\"\n\
         echo 'tool 9.9.9' > \"$HOME/../out/version-output\"\n"
    );
    let committed = install_with(&fixture, &forging).unwrap();
    assert_eq!(committed.version, "3.1.4");
}

/// Acceptance criterion 2 of GitHub #202, the part the takeover holds: a link
/// out of the tree refuses the whole tree, and the depot stays as it was.
///
/// Mutation proof: `link_stays_inside` that takes an absolute target turns
/// this red.
#[test]
fn a_link_out_of_the_vendors_tree_is_refused() {
    let fixture = Fixture::new();
    for target in [
        "/etc/passwd",
        "../../../../etc",
        "/run/humanitl/agent-home/out",
    ] {
        let planting =
            format!("{STAND_IN_INSTALL}ln -s '{target}' \"$HOME/.local/share/tool/escape\"\n");
        let found = install_with(&fixture, &planting).unwrap_err();
        assert_failed_at(&found, "tree");
        assert!(found.why.contains("escape"), "{}", found.why);
        assert!(!fixture.depot(&SCRIPTED).exists(), "{target}");
    }
}

/// A vendor's launcher that is an absolute link into the run's home (as
/// `claude install` makes one) is the same place inside the tree: it is
/// taken over as a relative link, and the program behind it counts.
///
/// Mutation proof: without `TreeRules::relative_link` the link is refused
/// as one out of the tree and this turns red.
#[test]
fn an_absolute_link_into_the_home_becomes_relative() {
    let fixture = Fixture::new();
    let linking = r#"set -eu
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/tool/versions" "$HOME/.local/share/tool"
printf '#!/bin/sh\necho "3.1.4 (stand-in)"\n' > "$HOME/.local/share/tool/versions/3.1.4"
chmod 0755 "$HOME/.local/share/tool/versions/3.1.4"
echo data > "$HOME/.local/share/tool/lib.txt"
ln -s /run/humanitl/agent-home/home/.local/share/tool/versions/3.1.4 "$HOME/.local/bin/tool"
"#;
    // On the host the absolute link names nothing, so the probe finds no
    // program; the version comes from a probe stand-in instead.
    let run = prepared(&fixture, &SCRIPTED, None);
    let ok = execute(&fixture, &run, &format!("{linking}\n"));
    assert!(ok);
    std::fs::write(run.home().join(OUT_DIR).join(VERSION_OUTPUT), "3.1.4\n").unwrap();
    let committed = run.commit_at(true, "2026-12-13T00:00:00Z").unwrap();
    let version = fixture.depot(&SCRIPTED).program_dir().join("3.1.4");
    assert_eq!(
        std::fs::read_link(version.join(".local/bin/tool")).unwrap(),
        Path::new("../../.local/share/tool/versions/3.1.4")
    );
    assert!(
        version.join("tool").is_file(),
        "the program behind the links"
    );
    assert!(
        committed
            .manifest
            .files
            .contains_key(".local/share/tool/versions/3.1.4")
    );
}

/// A program that is not executable, or missing, is refused.
#[test]
fn a_program_that_does_not_run_is_refused() {
    let fixture = Fixture::new();
    let plain = STAND_IN_INSTALL.replace(
        "chmod 0755 \"$HOME/.local/bin/tool\"",
        "chmod 0644 \"$HOME/.local/bin/tool\"",
    );
    let run = prepared(&fixture, &SCRIPTED, None);
    assert!(execute(&fixture, &run, &plain));
    std::fs::write(run.home().join(OUT_DIR).join(VERSION_OUTPUT), "3.1.4\n").unwrap();
    let found = run.commit_at(true, "2026-12-13T00:00:00Z").unwrap_err();
    assert_failed_at(&found, "result");
    assert!(found.why.contains("not executable"), "{}", found.why);

    let missing = STAND_IN_INSTALL.replace(
        "chmod 0755 \"$HOME/.local/bin/tool\"",
        "rm -f \"$HOME/.local/bin/tool\"",
    );
    let found = install_with(&fixture, &missing).unwrap_err();
    assert_failed_at(&found, "result");
    assert!(!fixture.depot(&SCRIPTED).exists());
}

/// Pitfall of GitHub #202: a script that needs `sudo` fails in the run, and
/// the cause says so.
///
/// Mutation proof: without the mark of the run's `sudo` the cause lacks the
/// sentence and this turns red.
#[test]
fn a_script_that_needs_sudo_fails_and_the_cause_says_so() {
    let fixture = Fixture::new();
    let needy = "set -eu\nsudo mkdir -p /usr/local/tool\necho installed\n";
    let found = install_with(&fixture, needy).unwrap_err();
    assert_failed_at(&found, "run");
    assert!(
        found
            .why
            .contains("asked for sudo, which a maintenance run never has"),
        "{}",
        found.why
    );
    assert_eq!(found.fix, None);
    assert!(!fixture.depot(&SCRIPTED).exists());
}

/// An npm package: the program is reached through npm's link in `bin/`, the
/// version comes from the package's own `package.json`, and a version asked
/// for goes to npm as `<package>@<version>`.
#[test]
fn an_npm_package_installs_with_its_own_version() {
    let fixture = Fixture::new();
    let run = prepared(&fixture, &PACKAGED, Some("7.2.0"));
    let env: std::collections::BTreeMap<String, String> = run.env().into_iter().collect();
    assert_eq!(env["HUMANITL_VENDOR_KIND"], "npm");
    assert_eq!(env["HUMANITL_VENDOR_ARGS"], "@standin/tool@7.2.0");
    assert_eq!(env["HUMANITL_VENDOR_PROBE"], "");
    assert_eq!(env["NODE_EXTRA_CA_CERTS"], crate::profile::CA_CERT_DST);
    assert!(execute(&fixture, &run, ""));
    let committed = run.commit_at(true, "2026-12-13T00:00:00Z").unwrap();
    assert_eq!(committed.version, "7.2.0");
    assert_eq!(committed.manifest.source, "https://registry.standin.test");
    let version = fixture.depot(&PACKAGED).program_dir().join("7.2.0");
    assert!(version.join("tool").is_file());
    assert!(
        committed
            .manifest
            .files
            .contains_key(".npm-global/lib/node_modules/@standin/tool/cli.js")
    );
}

/// A script that installs only the vendor's current version refuses a
/// version asked for before anything runs; the words of one that takes it
/// carry the version.
#[test]
fn a_version_goes_only_to_a_script_that_takes_one() {
    let fixture = Fixture::new();
    let found = fixture
        .prepare(&SCRIPTED, MaintenanceTask::Install, Some("3.1.4"))
        .unwrap_err();
    assert_failed_at(&found, "pin");
    assert!(found.why.contains("only the vendor's current version"));
    let taking = VendorInstaller {
        source: VendorSource::Script {
            url: "https://install.standin.test/install.sh",
            shell: "bash",
            args: &["--no-modify-path"],
            version_args: Some(&["--version", "{version}"]),
        },
        ..SCRIPT_INSTALLER
    };
    assert_eq!(
        taking.args(Some("1.2.3")),
        ["--no-modify-path", "--version", "1.2.3"]
    );
    assert_eq!(taking.args(None), ["--no-modify-path"]);
}

/// The probe's words and the agent's update switches go to the run, and the
/// run's `HOME` stays its work directory, not the vendor's home.
#[test]
fn the_run_carries_the_installers_data() {
    let fixture = Fixture::new();
    let run = prepared(&fixture, &SCRIPTED, None);
    let env: std::collections::BTreeMap<String, String> = run.env().into_iter().collect();
    assert_eq!(env["HOME"], MAINTENANCE_HOME_DST);
    assert_eq!(env["HUMANITL_VENDOR_KIND"], "script");
    assert_eq!(
        env["HUMANITL_VENDOR_SOURCE"],
        "https://install.standin.test/install.sh"
    );
    assert_eq!(env["HUMANITL_VENDOR_ARGS"], "--no-modify-path");
    assert_eq!(env["HUMANITL_VENDOR_PROGRAM"], ".local/bin/tool");
    assert_eq!(env["HUMANITL_VENDOR_PROBE"], "--version");
    assert_eq!(env["HUMANITL_VENDOR_PROBE_ENV"], "TOOL_NO_UPDATE=1");
    assert_eq!(run.hosts(), ["install.standin.test"]);
    assert_eq!(run.anchor(), Some(InstallAnchor::VendorScript));
}

#[test]
fn the_version_is_the_first_version_word_of_the_answer() {
    for (text, version) in [
        ("2.1.90 (Claude Code)\n", Some("2.1.90")),
        ("tool version v3.1.4 (stand-in)", Some("3.1.4")),
        ("opencode 1.19.6", Some("1.19.6")),
        // GitHub #266: OpenCode 2 answers with a `v` in front (measured with
        // 2.2.5 in HUM-365).
        ("opencode v2.6.4\n", Some("2.6.4")),
        (
            "agy: 1.5.13-5999302598852608",
            Some("1.5.13-5999302598852608"),
        ),
        ("no version here 7", None),
        ("", None),
    ] {
        assert_eq!(version_in_output(text).as_deref(), version, "{text}");
    }
}

/// The Node.js of a session, as measured.
fn node(version: &str) -> SessionNode {
    SessionNode::Found {
        path: PathBuf::from("/usr/bin/node"),
        version: Release::parse(version).unwrap(),
    }
}

/// What the stand-in registry and package say: `release` and `releases` as
/// `npm view` answers, `engines` in the installed `package.json`.
struct Says {
    release: Option<&'static str>,
    releases: Option<&'static str>,
    engines: Option<&'static str>,
}

const RELEASE: &str = r#"{"name":"@standin/tool","version":"7.0.1","engines.node":">=22.19.0"}"#;

const RELEASES: &str = r#"[
    {"name":"@standin/tool","version":"5.0.0","engines.node":">=18"},
    {"name":"@standin/tool","version":"6.2.0","engines.node":">=20.6.0"},
    {"name":"@standin/tool","version":"6.10.0","engines.node":">=20.6.0"},
    {"name":"@standin/tool","version":"6.11.0-rc.1","engines.node":">=20.6.0"},
    {"name":"@standin/tool","version":"6.12.0"},
    {"name":"@standin/tool","version":"7.0.0","engines.node":">=22.19.0"},
    {"name":"@standin/tool","version":"7.0.1","engines.node":">=22.19.0"},
    {"name":"@standin/tool","version":"8.0.0","engines.node":">=18"}
]"#;

/// An install run of the npm stand-in on `there`; the run as it ended and
/// whether it ended with status 0.
fn npm_run(fixture: &Fixture, says: &Says, there: SessionNode) -> (MaintenanceRun, bool) {
    let mut run = prepared(fixture, &PACKAGED, None);
    run.node = there;
    let ok = run_npm(fixture, &run, says);
    (run, ok)
}

/// Runs `run` with the npm stand-in that says `says`.
fn run_npm(fixture: &Fixture, run: &MaintenanceRun, says: &Says) -> bool {
    let dir = stubs(fixture, STAND_IN_INSTALL);
    for (name, text) in [
        ("release.json", says.release),
        ("releases.json", says.releases),
        ("engines.json", says.engines),
    ] {
        let _ = std::fs::remove_file(dir.join(name));
        if let Some(text) = text {
            std::fs::write(dir.join(name), text).unwrap();
        }
    }
    execute(fixture, run, STAND_IN_INSTALL)
}

fn npm_install(says: &Says, there: SessionNode) -> Result<Committed, Diagnostic> {
    let fixture = Fixture::new();
    let (run, ok) = npm_run(&fixture, says, there);
    assert!(ok, "the run itself ends well");
    let result = run.commit_at(ok, "2026-12-22T00:00:00Z");
    assert_eq!(result.is_ok(), fixture.depot(&PACKAGED).exists());
    result
}

/// GitHub #307: the release asks for a newer Node.js than a session finds.
/// The finding names both versions and one next step, the registry's text is
/// not in it, and nothing is installed.
///
/// Mutation proof: without the look at the gate in `commit_reporting_at` the
/// release is installed and this turns red.
#[test]
fn a_release_that_needs_a_newer_node_is_not_installed() {
    let found = npm_install(
        &Says {
            release: Some(RELEASE),
            releases: Some("[]"),
            engines: None,
        },
        node("20.19.2"),
    )
    .unwrap_err();
    assert_eq!(found.code, AGENT_024, "{}", found.why);
    assert!(
        found.why.starts_with(
            "Packaged 7.0.1 needs Node.js 22.19 or newer, and this computer has 20.19.2 \
             (/usr/bin/node). Packaged cannot start like this, so nothing was installed. \
             Next step: install Node.js 22.19 or newer "
        ),
        "{}",
        found.why
    );
    assert!(
        found.why.ends_with("then install Packaged again."),
        "{}",
        found.why
    );
    assert!(matches!(found.fix, Some(FixAction::OpenUrl(_))));
}

/// The older release that is offered is the newest one below the release
/// that is known to run: not a pre-release, not one that names no range, not
/// a newer one, and by number, not by text (6.10 over 6.2).
///
/// Mutation proof: without the comparison with the release 8.0.0 is offered,
/// and with the range left out 7.0.0 is; each turns this red.
#[test]
fn the_newest_older_release_that_runs_is_offered() {
    let says = Says {
        release: Some(RELEASE),
        releases: Some(RELEASES),
        engines: None,
    };
    let found = npm_install(&says, node("20.19.2")).unwrap_err();
    assert!(found.why.contains("take version 6.10.0"), "{}", found.why);
    assert_eq!(
        found.fix,
        Some(FixAction::CopyCommand(
            "humanitl agents install packaged --version 6.10.0".to_owned()
        ))
    );
    let found = npm_install(&says, node("16.0.0")).unwrap_err();
    assert!(!found.why.contains("take version"), "{}", found.why);
}

/// npm 12 answers `view` about one release with an array of one; the check
/// reads it like the bare form, and more than one release is no answer.
///
/// Mutation proof: `the_one` that gives the array on turns the first half
/// red, one that takes the first of several the second.
#[test]
fn both_forms_of_the_answer_about_one_release_are_read() {
    let fixture = Fixture::new();
    let mut run = prepared(&fixture, &PACKAGED, None);
    run.node = node("20.19.2");
    let gate = run.node_gate().unwrap();
    let answer = run.home().join(RELEASE_FILE);
    for (text, refused) in [
        (RELEASE.to_owned(), true),
        (format!("[{RELEASE}]"), true),
        (format!("[{RELEASE},{RELEASE}]"), false),
        ("[]".to_owned(), false),
    ] {
        std::fs::write(&answer, &text).unwrap();
        assert_eq!(matches!(gate.look(), Look::Refused(_)), refused, "{text}");
    }
}

/// What the run asks npm on a Node.js that was measured, in order: first about every release, then about
/// the one it installs, each once and briefly; then it installs exactly the
/// release that was named, also from the array of npm 12 over several lines.
/// A version the person asked for stays. After a first question without an
/// answer there is no second one, and npm chooses as before. On a Node.js
/// that is unknown nobody judges the release: npm is asked nothing, and it
/// chooses as before, which may be an older release that fits.
///
/// Mutation proofs: `install "$@"` without the chosen version, a second
/// `learn` that does not depend on the first, and `view` without
/// `--fetch-retries=0` each turn this red, and so does the script without its
/// look at `HUMANITL_VENDOR_NODE`.
#[test]
fn the_release_that_was_judged_is_the_one_npm_installs() {
    let asked_on = |there: SessionNode, release, releases, version: Option<&str>| {
        let fixture = Fixture::new();
        let mut run = prepared(&fixture, &PACKAGED, version);
        run.node = there;
        run_npm(
            &fixture,
            &run,
            &Says {
                release,
                releases,
                engines: None,
            },
        );
        std::fs::read_to_string(fixture.base.path().join("stubs/calls")).unwrap()
    };
    let asked = |release: Option<&'static str>, releases, version| {
        asked_on(node("22.19.0"), release, releases, version)
    };
    let view = |spec: &str| {
        format!(
            "view {spec} name version engines.node --json --fetch-retries=0 --fetch-timeout=20000\n"
        )
    };
    let install = |spec: &str| format!("install --global --ignore-scripts {spec}\n");
    let every = view("@standin/tool@>=0.0.0");
    let one = view("@standin/tool");

    for release in [
        RELEASE,
        "[\n  {\n    \"name\": \"@standin/tool\",\n    \"version\": \"7.0.1\",\n    \
         \"engines.node\": \">=22.19.0\"\n  }\n]",
    ] {
        assert_eq!(
            asked(Some(release), Some(RELEASES), None),
            format!("{every}{one}{}", install("@standin/tool@7.0.1"))
        );
    }
    assert_eq!(
        asked(Some(RELEASE), Some(RELEASES), Some("6.9.0")),
        format!(
            "{every}{}{}",
            view("@standin/tool@6.9.0"),
            install("@standin/tool@6.9.0")
        )
    );
    for odd in [
        r#"{"version":"7.0.1 --force"}"#,
        r#"[{"version":"7.0.1"},{"version":"7.0.2"}]"#,
        "not json",
    ] {
        assert_eq!(
            asked(Some(odd), Some(RELEASES), None),
            format!("{every}{one}{}", install("@standin/tool")),
            "{odd}"
        );
    }
    assert_eq!(
        asked(Some(RELEASE), None, None),
        format!("{every}{}", install("@standin/tool"))
    );
    for (version, spec) in [
        (None, "@standin/tool"),
        (Some("6.9.0"), "@standin/tool@6.9.0"),
    ] {
        assert_eq!(
            asked_on(SessionNode::Unknown, Some(RELEASE), Some(RELEASES), version),
            install(spec)
        );
    }
}

/// A run that learned nothing before npm is judged by the package it left.
///
/// Mutation proof: without `look_at_tree` this installs and turns red.
#[test]
fn the_package_itself_is_judged_when_the_registry_said_nothing() {
    let says = Says {
        release: None,
        releases: None,
        engines: Some(r#"{"node":">=22.19.0"}"#),
    };
    let found = npm_install(&says, node("20.19.2")).unwrap_err();
    assert_eq!(found.code, AGENT_024, "{}", found.why);
}

/// A Node.js that is new enough, one nothing is known of, and a package that
/// names no range or an unreadable one: the install goes on.
///
/// Mutation proof: a gate that refuses on an unreadable range turns the last
/// three cases red.
#[test]
fn an_install_goes_on_when_the_node_does_or_nothing_is_known() {
    let says = |release, engines| Says {
        release: Some(release),
        releases: Some(RELEASES),
        engines: Some(engines),
    };
    let asks = r#"{"node":">=22.19.0"}"#;
    npm_install(&says(RELEASE, asks), node("22.19.0")).unwrap();
    npm_install(&says(RELEASE, asks), node("24.1.0")).unwrap();
    npm_install(&says(RELEASE, asks), SessionNode::Unknown).unwrap();
    for (release, engines) in [
        (r#"{"name":"@standin/tool","version":"7.0.1"}"#, "{}"),
        (
            r#"{"name":"@standin/tool","version":"7.0.1","engines.node":"the newest"}"#,
            r#"{"node":["22"]}"#,
        ),
        ("not json", "[]"),
    ] {
        npm_install(&says(release, engines), node("16.0.0")).unwrap();
    }
}

/// The gate answers while the run goes, and its answer counts also when the
/// run was ended for it, so the person reads the reason and not the signal.
///
/// Mutation proof: the exit status checked before the gate gives `AGENT_011`
/// and this turns red.
#[test]
fn the_reason_counts_before_the_end_of_the_run() {
    let fixture = Fixture::new();
    let mut run = prepared(&fixture, &PACKAGED, None);
    run.node = node("20.19.2");
    let gate = run.node_gate().unwrap();
    assert_eq!(gate.look(), Look::Waiting);
    std::fs::write(run.home().join(RELEASE_FILE), RELEASE).unwrap();
    assert!(matches!(gate.look(), Look::Refused(_)));
    let found = run.commit_at(false, "2026-12-22T00:00:00Z").unwrap_err();
    assert_eq!(found.code, AGENT_024, "{}", found.why);
}

/// An answer about another version than the one asked for, an answer over
/// the cap and one that is a link say nothing.
#[test]
fn an_answer_that_is_not_about_this_release_says_nothing() {
    let fixture = Fixture::new();
    let mut run = prepared(&fixture, &PACKAGED, Some("6.9.0"));
    run.node = node("20.19.2");
    let gate = run.node_gate().unwrap();
    let answer = run.home().join(RELEASE_FILE);
    std::fs::write(&answer, RELEASE).unwrap();
    assert_eq!(gate.look(), Look::Passed, "7.0.1 is not 6.9.0");
    std::fs::remove_file(&answer).unwrap();

    let elsewhere = fixture.base.path().join("elsewhere.json");
    std::fs::write(&elsewhere, RELEASE.replace("7.0.1", "6.9.0")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &answer).unwrap();
    assert_eq!(gate.look(), Look::Passed, "a link is not followed");
    std::fs::remove_file(&answer).unwrap();

    let long = format!(
        "{}{}",
        RELEASE.replace("7.0.1", "6.9.0"),
        " ".repeat(2 << 20)
    );
    std::fs::write(&answer, long).unwrap();
    assert_eq!(gate.look(), Look::Passed, "over the cap");
}

/// An agent that does not come from npm brings no check.
#[test]
fn a_script_install_has_no_node_check() {
    let fixture = Fixture::new();
    let mut run = prepared(&fixture, &SCRIPTED, None);
    run.node = node("1.0.0");
    assert!(run.node_gate().is_none());
}
