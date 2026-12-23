#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use humanitl_core::diagnostics::codes::SANDBOX_059;

use super::{Place, linked_target, resolve_in_view, retargets, trust_targets};
use crate::launcher::{PolicyMode, PolicyOrigin, PolicyRow};

/// Ein Bind vom Host, Quelle gleich Ziel, wie `mounts.ro` ihn schreibt.
fn bound(path: &str) -> PolicyRow {
    PolicyRow::new(
        PolicyMode::ReadOnly,
        Some(PathBuf::from(path)),
        PathBuf::from(path),
        PolicyOrigin::Profile,
    )
}

/// Ein Verweis der Tabelle, wie `mounts.symlinks` ihn schreibt.
fn table_link(target: &str, link: &str) -> PolicyRow {
    let mut row = PolicyRow::new(
        PolicyMode::Symlink,
        None,
        PathBuf::from(link),
        PolicyOrigin::Profile,
    );
    row.link = Some(PathBuf::from(target));
    row
}

/// Die Einhängungen des mitgelieferten Profils vor dem Bundle, soweit sie
/// `/etc` berühren.
fn profile_rows() -> Vec<PolicyRow> {
    vec![
        bound("/usr"),
        bound("/etc/ssl"),
        bound("/etc/alternatives"),
        bound("/etc/localtime"),
        table_link("usr/lib", "/lib"),
    ]
}

fn file(root: &Path, path: &str) {
    let at = root.join(path.trim_start_matches('/'));
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, b"bundle of the host").unwrap();
}

fn link(root: &Path, path: &str, to: &str) {
    let at = root.join(path.trim_start_matches('/'));
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    symlink(to, at).unwrap();
}

fn paths(found: &[PathBuf]) -> Vec<&str> {
    found.iter().map(|path| path.to_str().unwrap()).collect()
}

/// Debian und Ubuntu: Der Pfad ist eine Datei unter dem Bind von
/// `/etc/ssl`. Das Bundle kommt genau dorthin, wie vor #346.
#[test]
fn a_file_under_the_bound_folder_is_covered_where_it_is() {
    let root = tempfile::tempdir().unwrap();
    file(root.path(), "/etc/ssl/certs/ca-certificates.crt");
    assert_eq!(
        paths(&trust_targets(&profile_rows(), root.path())),
        ["/etc/ssl/certs/ca-certificates.crt"]
    );
}

/// Fedora 45: Der Pfad ist ein Verweis nach `/etc/pki`, das kein Bind vom
/// Host ist, und die Pfade unter `/etc/pki` hat der Host auch. Das Bundle
/// kommt auf das Ziel des Verweises und auf die anderen Pfade, nie auf den
/// Verweis selbst; nur diese Dateien von `/etc/pki`.
#[test]
fn a_link_is_covered_at_its_target_and_every_present_path_too() {
    let root = tempfile::tempdir().unwrap();
    let pem = "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem";
    file(root.path(), pem);
    file(root.path(), "/etc/pki/tls/private/host.key");
    link(root.path(), "/etc/ssl/certs/ca-certificates.crt", pem);
    link(root.path(), "/etc/ssl/certs/ca-bundle.crt", pem);
    link(root.path(), "/etc/pki/tls/certs/ca-bundle.crt", pem);
    link(root.path(), "/etc/pki/tls/cert.pem", pem);
    link(root.path(), "/etc/ssl/cert.pem", "/etc/pki/tls/cert.pem");
    let targets = trust_targets(&profile_rows(), root.path());
    assert_eq!(
        paths(&targets),
        [
            pem,
            "/etc/pki/tls/certs/ca-bundle.crt",
            "/etc/pki/tls/cert.pem",
        ]
    );
    assert!(
        targets
            .iter()
            .all(|target| !target.starts_with("/etc/pki/tls/private")),
        "{targets:?}"
    );
    // Jeder Pfad, den der Host hat, führt in der Sandbox auf ein Ziel des
    // Bundles, auch über den Verweis unter `/etc/ssl`.
    for path in super::TRUST_STORE_PATHS {
        if root.path().join(path.trim_start_matches('/')).is_file() {
            let found = resolve_in_view(&profile_rows(), root.path(), Path::new(path)).unwrap();
            assert!(targets.contains(&found.path), "{path} leads to {found:?}");
        }
    }
}

/// Ein relativer Verweis, wie Arch und openSUSE ihn setzen, und einer, der
/// unter dem Bind bleibt: Dort liegt die Datei des Hosts, und das Bundle
/// kommt auf sie.
#[test]
fn a_relative_link_inside_the_bound_folder_is_covered_at_the_host_file() {
    let root = tempfile::tempdir().unwrap();
    file(root.path(), "/etc/ssl/certs/bundle.pem");
    link(
        root.path(),
        "/etc/ssl/certs/ca-certificates.crt",
        "bundle.pem",
    );
    let found = resolve_in_view(
        &profile_rows(),
        root.path(),
        Path::new("/etc/ssl/certs/ca-certificates.crt"),
    )
    .unwrap();
    assert_eq!(found.path, Path::new("/etc/ssl/certs/bundle.pem"));
    assert_eq!(found.place, Place::HostFile);
    assert!(found.through_host_link);
    assert_eq!(
        paths(&trust_targets(&profile_rows(), root.path())),
        ["/etc/ssl/certs/bundle.pem"]
    );
}

/// Ein Host ohne jedes Bundle und ohne `/etc/ssl`: Das Bundle kommt auf den
/// gewohnten Pfad, den `bwrap` dann selbst anlegt. Mit `/etc/ssl`, aber
/// ohne die Datei, ginge das im nur lesbaren Bind nicht; dann keines.
#[test]
fn a_missing_bundle_is_covered_only_where_bwrap_can_create_it() {
    let root = tempfile::tempdir().unwrap();
    let rows = vec![bound("/usr")];
    assert_eq!(
        paths(&trust_targets(&rows, root.path())),
        ["/etc/ssl/certs/ca-certificates.crt"]
    );
    std::fs::create_dir_all(root.path().join("etc/ssl/certs")).unwrap();
    assert!(trust_targets(&profile_rows(), root.path()).is_empty());
}

/// Der Verweis einer Quelle selbst zählt nicht: `bwrap` folgt ihm, und in
/// der Sandbox liegt an `/etc/localtime` eine Datei. Ein Ziel unter einem
/// Bind, das auf dem Host ein Verweis ist, nennt der Plan vorher.
#[test]
fn only_a_link_below_a_bind_stops_the_plan() {
    let root = tempfile::tempdir().unwrap();
    file(root.path(), "/usr/share/zoneinfo/UTC");
    link(root.path(), "/etc/localtime", "/usr/share/zoneinfo/UTC");
    let pem = "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem";
    file(root.path(), pem);
    link(root.path(), "/etc/ssl/certs/ca-certificates.crt", pem);
    let mut rows = profile_rows();
    rows.push(bound(pem));
    assert_eq!(
        linked_target(&rows, root.path(), Path::new("/work")),
        Ok(())
    );

    rows.push(bound("/etc/ssl/certs/ca-certificates.crt"));
    let refused = linked_target(&rows, root.path(), Path::new("/work")).unwrap_err();
    assert_eq!(refused.code, SANDBOX_059);
    assert!(
        refused.why.contains("/etc/ssl/certs/ca-certificates.crt") && refused.why.contains(pem),
        "{}",
        refused.why
    );
}

/// Verweise der Tabelle werden aufgelöst wie in der Sandbox, und eine
/// Schleife endet.
#[test]
fn table_links_resolve_and_a_loop_ends() {
    let root = tempfile::tempdir().unwrap();
    file(root.path(), "/usr/lib/ssl/cert.pem");
    let found =
        resolve_in_view(&profile_rows(), root.path(), Path::new("/lib/ssl/cert.pem")).unwrap();
    assert_eq!(found.path, Path::new("/usr/lib/ssl/cert.pem"));
    assert_eq!(found.place, Place::HostFile);
    assert!(!found.through_host_link);

    link(root.path(), "/etc/ssl/a", "/etc/ssl/b");
    link(root.path(), "/etc/ssl/b", "/etc/ssl/a");
    assert_eq!(
        resolve_in_view(&profile_rows(), root.path(), Path::new("/etc/ssl/a")),
        None
    );
}

/// Das Projekt unter `root`, eingehängt auf `/work`: direkt beschreibbar
/// oder als untere Schicht einer Wegwerf-Sandbox nur lesbar.
fn project(writable: bool) -> PolicyRow {
    PolicyRow::new(
        if writable {
            PolicyMode::ReadWrite
        } else {
            PolicyMode::ReadOnly
        },
        Some(PathBuf::from("/home/u/proj")),
        PathBuf::from("/work"),
        PolicyOrigin::Session,
    )
}

fn mask(path: &str) -> PolicyRow {
    PolicyRow::new(
        PolicyMode::Masked,
        None,
        PathBuf::from(path),
        PolicyOrigin::Profile,
    )
}

fn dir(root: &Path, path: &str) {
    std::fs::create_dir_all(root.join(path.trim_start_matches('/'))).unwrap();
}

/// Wohin `retargets` die Maske über `target` legt, im Projekt `writable`.
#[allow(
    clippy::option_option,
    reason = "not listed, listed without a place, listed with one"
)]
fn moved(root: &Path, writable: bool, target: &str) -> Option<Option<PathBuf>> {
    let rows = vec![project(writable), mask(target)];
    retargets(&rows, root, Path::new("/work"), &[])
        .unwrap()
        .get(Path::new(target))
        .cloned()
}

/// Ein `..` gilt erst nach dem Stück davor, wie im Kernel: `.vscode` auf
/// `sub/../real` mit `sub` auf `other/dir` ist `other/real`, nicht `real`.
/// Eine Rechnung über den Text ließe die Maske auf einen Ort fallen, den es
/// nicht gibt, und der Agent schriebe durch `.vscode/tasks.json`.
#[test]
fn a_parent_step_after_a_link_resolves_like_the_kernel() {
    let root = tempfile::tempdir().unwrap();
    dir(root.path(), "/home/u/proj/other/dir");
    dir(root.path(), "/home/u/proj/other/real");
    link(root.path(), "/home/u/proj/sub", "other/dir");
    link(root.path(), "/home/u/proj/.vscode", "sub/../real");
    let found = resolve_in_view(&[project(true)], root.path(), Path::new("/work/.vscode")).unwrap();
    assert_eq!(found.path, Path::new("/work/other/real"));
    assert_eq!(found.place, Place::HostDir);
    for writable in [true, false] {
        assert_eq!(
            moved(root.path(), writable, "/work/.vscode"),
            Some(Some(PathBuf::from("/work/other/real"))),
            "writable: {writable}"
        );
    }
}

/// Ein Verweis in einem Ordner darüber und eine Kette von Verweisen enden
/// beide dort, wo die Datei im Projekt liegt.
#[test]
fn a_linked_parent_and_a_chain_end_in_the_project() {
    let root = tempfile::tempdir().unwrap();
    dir(root.path(), "/home/u/proj/gitdir/hooks");
    link(root.path(), "/home/u/proj/.git", "gitdir");
    file(root.path(), "/home/u/proj/c");
    link(root.path(), "/home/u/proj/b", "c");
    link(root.path(), "/home/u/proj/.env", "b");
    let proj = root.path().join("home/u/proj");
    link(
        root.path(),
        "/home/u/proj/.npmrc",
        proj.join("c").to_str().unwrap(),
    );
    for writable in [true, false] {
        assert_eq!(
            moved(root.path(), writable, "/work/.git/hooks"),
            Some(Some(PathBuf::from("/work/gitdir/hooks")))
        );
        assert_eq!(
            moved(root.path(), writable, "/work/.env"),
            Some(Some(PathBuf::from("/work/c")))
        );
        // Ein absoluter Verweis auf den Projektordner des Hosts: In der
        // Sandbox zeigt er ins Leere, auf dem Host auf `c`, und `c` kann der
        // Agent unter `/work` schreiben.
        assert_eq!(
            moved(root.path(), writable, "/work/.npmrc"),
            Some(Some(PathBuf::from("/work/c")))
        );
    }
    assert_eq!(moved(root.path(), true, "/work/plain"), None);
}

/// Ein Verweis des Projekts bringt keine Maske aus `/work` hinaus: kein
/// beschreibbares tmpfs über `/etc`, kein leeres `/usr`, keine Maske über
/// einer Datei des Systems. Die Maske entfällt; das Projekt hat dort nichts.
#[test]
fn a_project_link_never_moves_a_mask_out_of_work() {
    let root = tempfile::tempdir().unwrap();
    dir(root.path(), "/home/u/proj");
    link(root.path(), "/home/u/proj/.vscode", "/etc");
    link(root.path(), "/home/u/proj/.idea", "/usr");
    // Eine Datei, die es auf jedem Rechner der CI gibt, auch unter macOS: Ein
    // absoluter Verweis führt aus `root` hinaus.
    link(root.path(), "/home/u/proj/.env", "/etc/hosts");
    file(root.path(), "/etc/passwd");
    link(root.path(), "/home/u/proj/.envrc", "../../../etc/passwd");
    for writable in [true, false] {
        for target in ["/work/.vscode", "/work/.idea", "/work/.env", "/work/.envrc"] {
            assert_eq!(
                moved(root.path(), writable, target),
                Some(None),
                "{target}, writable: {writable}"
            );
        }
    }
}

/// Zeigt der Verweis in einen anderen Ordner, den die Sandbox beschreiben
/// darf, schriebe der Agent an der Maske vorbei: Der Plan hält an. Ein
/// Verweis ins Leere ebenso.
#[test]
fn a_project_link_into_a_writable_bind_or_nowhere_stops_the_plan() {
    let root = tempfile::tempdir().unwrap();
    dir(root.path(), "/home/u/proj");
    dir(root.path(), "/home/u/shared/conf");
    let shared = root.path().join("home/u/shared/conf");
    link(
        root.path(),
        "/home/u/proj/.vscode",
        shared.to_str().unwrap(),
    );
    link(root.path(), "/home/u/proj/.env", "missing");
    let extra = PolicyRow::new(
        PolicyMode::ReadWrite,
        Some(PathBuf::from("/home/u/shared")),
        PathBuf::from("/home/u/shared"),
        PolicyOrigin::Profile,
    );
    let rows = vec![extra.clone(), project(true), mask("/work/.vscode")];
    let refused = retargets(&rows, root.path(), Path::new("/work"), &[]).unwrap_err();
    assert_eq!(refused.code, SANDBOX_059);
    assert!(
        refused.why.contains("/work/.vscode in the project folder")
            && refused.why.contains("/home/u/shared"),
        "{}",
        refused.why
    );
    // Ohne den beschreibbaren Bind hat das Projekt dort nichts.
    assert_eq!(moved(root.path(), true, "/work/.vscode"), Some(None));

    let rows = vec![project(true), mask("/work/.env")];
    let refused = retargets(&rows, root.path(), Path::new("/work"), &[]).unwrap_err();
    assert!(refused.why.contains("does not exist"), "{}", refused.why);
}

/// Eine Maske auf dem Projektordner selbst oder auf einem Ordner über einem
/// geschützten Pfad verdeckte alles darin, und die Arbeit des Agenten ginge
/// ohne ein Wort verloren (GitHub #346). Auch wenn es den geschützten Pfad
/// noch nicht gibt oder ihn erst ein Verweis dorthin legt.
#[test]
fn a_project_link_never_hides_the_project_or_a_protected_parent() {
    let protected = [".vscode", ".git/hooks"].map(|path| Path::new("/work").join(path));
    for (to, git, word) in [
        (".", None, "the project folder itself"),
        ("../proj", None, "the project folder itself"),
        (".git", None, "holds the protected path /work/.git/hooks"),
        (
            "meta",
            Some("meta"),
            "holds the protected path /work/.git/hooks",
        ),
    ] {
        for writable in [true, false] {
            let root = tempfile::tempdir().unwrap();
            dir(root.path(), "/home/u/proj");
            match git {
                Some(place) => {
                    dir(root.path(), &format!("/home/u/proj/{place}"));
                    link(root.path(), "/home/u/proj/.git", place);
                }
                None => dir(root.path(), "/home/u/proj/.git"),
            }
            link(root.path(), "/home/u/proj/.vscode", to);
            let rows = vec![project(writable), mask("/work/.vscode")];
            let refused =
                retargets(&rows, root.path(), Path::new("/work"), &protected).unwrap_err();
            assert_eq!(refused.code, SANDBOX_059);
            for expected in [
                "/work/.vscode in the project folder is a link",
                word,
                "Replace",
            ] {
                assert!(refused.why.contains(expected), "{to}: {}", refused.why);
            }
        }
    }
}

/// Zwei Masken auf demselben Ordner und ein Ordner neben den geschützten
/// Pfaden bleiben erlaubt.
#[test]
fn a_project_link_onto_another_protected_path_itself_is_followed() {
    let protected = [".vscode", ".idea"].map(|path| Path::new("/work").join(path));
    let root = tempfile::tempdir().unwrap();
    dir(root.path(), "/home/u/proj/.idea");
    link(root.path(), "/home/u/proj/.vscode", ".idea");
    let rows = vec![project(true), mask("/work/.vscode")];
    assert_eq!(
        retargets(&rows, root.path(), Path::new("/work"), &protected)
            .unwrap()
            .get(Path::new("/work/.vscode")),
        Some(&Some(PathBuf::from("/work/.idea")))
    );
}

/// Der beschreibbare Bind liegt unter dem Ziel des Verweises: Auch dort
/// schriebe der Agent an der Maske vorbei (GitHub #346).
#[test]
fn a_project_link_above_a_writable_bind_stops_the_plan() {
    let root = tempfile::tempdir().unwrap();
    dir(root.path(), "/home/u/proj");
    dir(root.path(), "/home/u/shared/conf");
    link(root.path(), "/home/u/proj/.vscode", "../shared");
    let extra = PolicyRow::new(
        PolicyMode::ReadWrite,
        Some(PathBuf::from("/home/u/shared/conf")),
        PathBuf::from("/home/u/shared/conf"),
        PolicyOrigin::Profile,
    );
    let rows = vec![extra, project(true), mask("/work/.vscode")];
    let refused = retargets(&rows, root.path(), Path::new("/work"), &[]).unwrap_err();
    assert_eq!(refused.code, SANDBOX_059);
    assert!(
        refused.why.contains("/home/u/shared/conf"),
        "{}",
        refused.why
    );
}

/// Ein Ziel außerhalb des Projekts geht dorthin, wohin der Verweis in der
/// Sandbox zeigt; liegt dort nichts, hält der Plan an, und der Satz nennt
/// die Einstellungen, nicht das Projekt.
#[test]
fn a_link_outside_the_project_moves_or_stops_the_plan() {
    let root = tempfile::tempdir().unwrap();
    file(root.path(), "/etc/ssl/real.pem");
    link(root.path(), "/etc/ssl/linked.pem", "real.pem");
    link(root.path(), "/etc/ssl/gone.pem", "nowhere.pem");
    let rows = vec![bound("/etc/ssl"), bound("/etc/ssl/linked.pem")];
    assert_eq!(
        retargets(&rows, root.path(), Path::new("/work"), &[])
            .unwrap()
            .get(Path::new("/etc/ssl/linked.pem")),
        Some(&Some(PathBuf::from("/etc/ssl/real.pem")))
    );
    let rows = vec![bound("/etc/ssl"), bound("/etc/ssl/gone.pem")];
    let refused = retargets(&rows, root.path(), Path::new("/work"), &[]).unwrap_err();
    assert!(
        refused.why.contains("sandbox settings") && !refused.why.contains("project"),
        "{}",
        refused.why
    );
}
