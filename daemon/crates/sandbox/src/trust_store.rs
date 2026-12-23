//! Wo das Bundle der Sitzung in der Sandbox liegt, und welche Ziele einer
//! Einhängung auf dem Host ein Verweis sind (GitHub #346).
//!
//! Die Sandbox sieht ihr Dateisystem durch die Tabelle der Einhängungen:
//! Unter einem Bind vom Host (`/etc/ssl` aus `mounts.ro`) liegt, was der Host
//! dort hat, samt seiner Verweise; alles andere (`/etc` selbst, `/run`, die
//! tmpfs) legt `bwrap` neu an, und dort gibt es keinen Verweis, den nicht die
//! Tabelle selbst setzt. [`resolve_in_view`] löst einen Pfad so auf, wie ihn
//! ein Programm in der Sandbox auflöste: Komponente für Komponente, unter
//! einem Bind vom Host mit `lstat` auf dessen Quelle, unter einem Verweis der
//! Tabelle mit dessen Ziel.
//!
//! Daraus folgen zwei Dinge:
//!
//! - [`trust_targets`]: Unter jedem der üblichen Pfade des System-Bundles
//!   ([`TRUST_STORE_PATHS`]), den der Host hat, soll die Sandbox das Bundle
//!   der Sitzung lesen, nie das des Hosts. Ist der Pfad in der Sandbox ein
//!   Verweis, wie unter Fedora `/etc/ssl/certs/ca-certificates.crt` auf
//!   `/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`, liegt die
//!   Einhängung auf seinem Ziel. Ein neues `bwrap` (0.13) weigert sich, auf
//!   einen Verweis einzuhängen, ein altes folgte ihm; auf dem Ziel gelingt
//!   beides. Das Ziel liegt dann meist außerhalb jedes Binds vom Host, und
//!   `bwrap` legt nur diese eine Datei an: Von `/etc/pki` kommt nichts
//!   Weiteres in die Sandbox, auch nicht `/etc/pki/tls/private`.
//! - [`retargets`]: Jedes andere Ziel der Tabelle, das in der Sandbox durch
//!   einen Verweis vom Host führt, ließe `bwrap` 0.13 mit einer Zeile
//!   scheitern, die niemand versteht; ein älteres `bwrap` folgte dem Verweis
//!   dorthin, wohin er zeigte, auch aus dem Projekt hinaus. Ein Ziel außerhalb
//!   des Projekts geht auf das Ziel des Verweises. Eine Maske im Projekt,
//!   etwa über `/work/.vscode`, geht nie aus dem Projekt hinaus: Sie liegt auf
//!   dem, was ein Werkzeug auf dem Host dort liest, wenn das im Projekt ist,
//!   und entfällt sonst mit einem Hinweis im Plan, außer der Agent könnte den
//!   Ort über einen anderen beschreibbaren Bind erreichen.
//!   [`linked_target`] prüft die fertige Zeile danach noch einmal; was dann
//!   noch durch einen Verweis führt, nennt der Plan vor dem Start
//!   (`SANDBOX_059`).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use humanitl_core::diagnostics::codes::SANDBOX_059;
use humanitl_core::{Diagnostic, Severity};

use crate::launcher::{PolicyMode, PolicyRow};

/// Die üblichen Pfade des System-Bundles, in dieser Reihenfolge.
///
/// Debian, Ubuntu, Arch und Alpine lesen den ersten, Fedora und RHEL den
/// zweiten und dritten, openSUSE den fünften, `LibreSSL` und Alpine den
/// vierten. Eine Sandbox, die nur einen davon überdeckte, ließe ein Werkzeug,
/// das einen anderen liest, das Leaf des Proxys ablehnen.
pub const TRUST_STORE_PATHS: &[&str] = &[
    crate::profile::CA_BUNDLE_DST,
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    "/etc/ssl/cert.pem",
    "/etc/ssl/ca-bundle.pem",
];

/// Wie viele Verweise eine Auflösung höchstens folgt, wie `MAXSYMLINKS`
/// unter Linux.
const MAX_HOPS: usize = 40;

/// Wohin ein Pfad in der Sandbox führt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InView {
    /// Der Pfad ohne Verweise, wie die Sandbox ihn sieht.
    pub path: PathBuf,
    /// Was dort liegt.
    pub place: Place,
    /// Ob unterwegs ein Verweis vom Host lag.
    pub through_host_link: bool,
}

/// Was an einem aufgelösten Pfad in der Sandbox liegt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Unter einem Bind vom Host, und der Host hat dort eine Datei.
    HostFile,
    /// Unter einem Bind vom Host, und der Host hat dort ein Verzeichnis.
    HostDir,
    /// Unter einem Bind vom Host, und dort liegt nichts. Eine Einhängung
    /// dort scheitert in einem nur lesbaren Bind.
    HostMissing,
    /// Außerhalb jedes Binds vom Host: `bwrap` legt den Pfad selbst an.
    Own,
}

/// Löst `path` auf, wie die Sandbox ihn sähe, wenn die Einhängungen `rows`
/// in dieser Reihenfolge lägen. `root` ist die Wurzel des Hosts, `/` auf
/// einem Rechner, im Test ein Verzeichnis.
///
/// Wie der Kernel: Komponente für Komponente, und ein `..` gilt erst, wenn
/// das Stück davor aufgelöst ist. Aus `sub/../real` mit `sub` als Verweis auf
/// `other/dir` wird `other/real`, nicht `real`.
///
/// `None`, wenn mehr als 40 Verweise folgen, wie `MAXSYMLINKS` unter Linux.
#[must_use]
pub fn resolve_in_view(rows: &[PolicyRow], root: &Path, path: &Path) -> Option<InView> {
    let mut through_host_link = false;
    let mut hops = 0;
    let mut resolved = PathBuf::from("/");
    // Was noch aufzulösen ist, das nächste Stück zuletzt.
    let mut pending: Vec<Step> = steps(path);
    while let Some(step) = pending.pop() {
        let name = match step {
            Step::Up => {
                resolved.pop();
                continue;
            }
            Step::Name(name) => name,
        };
        let candidate = resolved.join(&name);
        let link =
            covering(rows, &candidate).and_then(|row| match (row.mode, &row.source, &row.link) {
                (PolicyMode::Symlink, _, Some(link)) if row.target == candidate => {
                    Some(link.clone())
                }
                // Die Quelle eines Binds selbst folgt `bwrap` ihrem Verweis: In
                // der Sandbox liegt an seinem Ziel, worauf sie zeigt. Erst
                // darunter sieht die Sandbox die Verweise des Hosts.
                (PolicyMode::ReadOnly | PolicyMode::ReadWrite, Some(source), _)
                    if row.target != candidate =>
                {
                    let link =
                        std::fs::read_link(host_path(root, source, &row.target, &candidate)).ok();
                    through_host_link |= link.is_some();
                    link
                }
                _ => None,
            });
        let Some(link) = link else {
            resolved = candidate;
            continue;
        };
        hops += 1;
        if hops > MAX_HOPS {
            return None;
        }
        if link.is_absolute() {
            resolved = PathBuf::from("/");
        }
        pending.extend(steps(&link));
    }
    let place = match covering(rows, &resolved) {
        Some(PolicyRow {
            mode: PolicyMode::ReadOnly | PolicyMode::ReadWrite,
            source: Some(source),
            target,
            ..
        }) => {
            let on_host = host_path(root, source, target, &resolved);
            if on_host.is_file() {
                Place::HostFile
            } else if on_host.is_dir() {
                Place::HostDir
            } else {
                Place::HostMissing
            }
        }
        _ => Place::Own,
    };
    Some(InView {
        path: resolved,
        place,
        through_host_link,
    })
}

/// Ein Stück eines Pfades: ein Name oder `..`.
enum Step {
    Name(OsString),
    Up,
}

/// Die Stücke von `path`, das erste zuletzt, für einen Stapel.
fn steps(path: &Path) -> Vec<Step> {
    let mut steps: Vec<Step> = path
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(Step::Name(name.to_os_string())),
            Component::ParentDir => Some(Step::Up),
            Component::RootDir | Component::CurDir | Component::Prefix(_) => None,
        })
        .collect();
    steps.reverse();
    steps
}

/// Die Pfade, auf die das Bundle der Sitzung kommt: je Pfad aus
/// [`TRUST_STORE_PATHS`], den der Host unter `root` hat, sein Ziel in der
/// Sandbox, wenn dort eine Datei des Hosts liegt oder `bwrap` es anlegt.
/// Ohne Doppelte, in der Reihenfolge der Liste. Hat der Host keinen davon,
/// [`crate::profile::CA_BUNDLE_DST`], sofern `bwrap` ihn anlegen kann; sonst
/// keinen, und die Sandbox hat dann auch kein Bundle des Hosts.
///
/// `rows` sind die Einhängungen, die vor dem Bundle liegen.
#[must_use]
pub fn trust_targets(rows: &[PolicyRow], root: &Path) -> Vec<PathBuf> {
    let mut targets: Vec<PathBuf> = Vec::new();
    let mut add = |found: Option<InView>| {
        if let Some(found) = found
            && matches!(found.place, Place::HostFile | Place::Own)
            && !targets.contains(&found.path)
        {
            targets.push(found.path);
        }
    };
    let present: Vec<&Path> = TRUST_STORE_PATHS
        .iter()
        .map(Path::new)
        // Ein Verweis zählt wie eine Datei: Wohin er zeigt, löst
        // [`resolve_in_view`] auf, so wie die Sandbox ihn sieht.
        .filter(|path| {
            std::fs::symlink_metadata(under_root(root, path)).is_ok_and(|found| !found.is_dir())
        })
        .collect();
    if present.is_empty() {
        add(resolve_in_view(
            rows,
            root,
            Path::new(crate::profile::CA_BUNDLE_DST),
        ));
    }
    for path in present {
        add(resolve_in_view(rows, root, path));
    }
    targets
}

/// Wohin die Einhängungen gehen, deren Ziel in der Sandbox durch einen
/// Verweis vom Host führt; jedes Ziel gegen die Einhängungen davor aufgelöst.
/// `Some` ist der neue Ort, `None` heißt: Die Einhängung entfällt.
///
/// - Ein Ziel außerhalb des Projektordners `work_dst` geht dorthin, wohin der
///   Verweis in der Sandbox zeigt. Liegt dort unter einem Bind vom Host
///   nichts, könnte `bwrap` nichts einhängen: `SANDBOX_059`.
/// - Ein Ziel im Projektordner, etwa die Maske über `/work/.vscode`, geht nie
///   aus dem Projektordner hinaus. Sonst legte ein Verweis des Projekts auf
///   `/etc` ein beschreibbares tmpfs über `/etc` der Sandbox oder verdeckte
///   das Bundle. Maßgeblich ist, was ein Werkzeug auf dem Host an diesem
///   Pfad liest: das kanonische Ziel auf dem Host. Liegt es im Projekt, geht
///   die Maske auf dieselbe Stelle unter `work_dst`, denn dort kann der Agent
///   sie schreiben. Ist es dort der Projektordner selbst oder ein Ordner
///   über einem geschützten Pfad (`.vscode` auf `.` oder auf `.git`), legte
///   die Maske ein leeres tmpfs über alles, und was der Agent schriebe, wäre
///   ohne ein Wort verloren: `SANDBOX_059`. Liegt es in einem anderen
///   beschreibbaren Bind oder über einem, schriebe der Agent an der Maske
///   vorbei: `SANDBOX_059`. Liegt es sonst außerhalb,
///   hat das Projekt dort nichts, die Einhängung entfällt, und der Plan nennt
///   den Pfad als ungeschützt. Einen Verweis ins Leere oder im Kreis sieht
///   der Start hier nie: Der Launcher rendert für ihn keine Maske und nennt
///   ihn als ungeschützt, wie einen fehlenden Pfad. Kommt doch einer:
///   `SANDBOX_059`.
///
/// `protected` sind die Pfade im Projekt, die das Profil schützt, auch die,
/// die es im Projekt noch nicht gibt.
///
/// # Errors
///
/// `SANDBOX_059` wie oben, und wenn mehr als 40 Verweise aufeinander folgen.
pub fn retargets(
    rows: &[PolicyRow],
    root: &Path,
    work_dst: &Path,
    protected: &[PathBuf],
) -> Result<BTreeMap<PathBuf, Option<PathBuf>>, Diagnostic> {
    let mut moved = BTreeMap::new();
    for (index, row) in rows.iter().enumerate() {
        if row.mode == PolicyMode::Symlink {
            continue;
        }
        let before = &rows[..index];
        let found = resolve_in_view(before, root, &row.target)
            .ok_or_else(|| linked(&row.target, work_dst, "more than 40 links in a row"))?;
        if !found.through_host_link {
            continue;
        }
        let to = if row.target.starts_with(work_dst) && row.target != work_dst {
            in_project(rows, before, root, &row.target, work_dst, protected)?
        } else if found.place == Place::HostMissing {
            return Err(linked(
                &row.target,
                work_dst,
                &format!("it leads to {}, which does not exist", found.path.display()),
            ));
        } else {
            Some(found.path)
        };
        moved.insert(row.target.clone(), to);
    }
    Ok(moved)
}

/// [`retargets`] für ein Ziel im Projektordner: nach dem kanonischen Ziel auf
/// dem Host.
fn in_project(
    rows: &[PolicyRow],
    before: &[PolicyRow],
    root: &Path,
    target: &Path,
    work_dst: &Path,
    protected: &[PathBuf],
) -> Result<Option<PathBuf>, Diagnostic> {
    let Some(PolicyRow {
        source: Some(source),
        target: bound,
        ..
    }) = covering(before, target)
    else {
        return Err(linked(
            target,
            work_dst,
            "no folder of this computer lies there",
        ));
    };
    let on_host = host_path(root, source, bound, target);
    let canonical = std::fs::canonicalize(&on_host).map_err(|_| {
        linked(
            target,
            work_dst,
            &format!("it leads to {}, which does not exist", on_host.display()),
        )
    })?;
    let base = std::fs::canonicalize(under_root(root, source))
        .map_err(|_| linked(target, work_dst, "the project folder cannot be resolved"))?;
    if let Ok(rel) = canonical.strip_prefix(&base) {
        let to = bound.join(rel);
        if work_dst.starts_with(&to) {
            return Err(linked(
                target,
                work_dst,
                "it leads to the project folder itself, and a mask there would hide the whole \
                 project",
            ));
        }
        let hidden = protected.iter().find(|path| {
            let place = path.strip_prefix(bound).map_or_else(
                |_| (*path).clone(),
                |rel| existing_canonical(&base.join(rel)),
            );
            [
                place.strip_prefix(&base).map(|rel| bound.join(rel)).ok(),
                Some((*path).clone()),
            ]
            .into_iter()
            .flatten()
            .any(|place| place != to && place.starts_with(&to))
        });
        if let Some(hidden) = hidden {
            return Err(linked(
                target,
                work_dst,
                &format!(
                    "it leads to {}, which holds the protected path {}, and a mask there would \
                     hide the whole folder",
                    to.display(),
                    hidden.display()
                ),
            ));
        }
        return Ok(Some(to));
    }
    // In beide Richtungen: Der beschreibbare Bind liegt über dem Ziel oder
    // darunter.
    let writable = rows.iter().find(|row| {
        row.mode == PolicyMode::ReadWrite
            && row.source.as_deref().is_some_and(|other| {
                std::fs::canonicalize(under_root(root, other)).is_ok_and(|other| {
                    canonical.starts_with(&other) || other.starts_with(&canonical)
                })
            })
    });
    if let Some(writable) = writable {
        return Err(linked(
            target,
            work_dst,
            &format!(
                "it leads to {}, which the sandbox can write, in whole or in part, through {}",
                canonical.display(),
                writable.target.display()
            ),
        ));
    }
    Ok(None)
}

/// `path` auf dem Host ohne Verweise, soweit es ihn gibt; was fehlt, hängt
/// unverändert hinten an.
fn existing_canonical(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|there| {
            let known = std::fs::canonicalize(there).ok()?;
            let rest = path.strip_prefix(there).ok()?;
            Some(if rest.as_os_str().is_empty() {
                known
            } else {
                known.join(rest)
            })
        })
        .unwrap_or_else(|| path.to_path_buf())
}

/// Prüft die fertige Tabelle: Das erste Ziel, das in der Sandbox durch einen
/// Verweis vom Host führt, als `SANDBOX_059`. Jedes Ziel wird gegen die
/// Einhängungen davor aufgelöst, so wie `bwrap` sie der Reihe nach
/// abarbeitet.
///
/// # Errors
///
/// `SANDBOX_059` mit dem Ziel und dem Verweis.
pub fn linked_target(rows: &[PolicyRow], root: &Path, work_dst: &Path) -> Result<(), Diagnostic> {
    for (index, row) in rows.iter().enumerate() {
        if row.mode == PolicyMode::Symlink {
            continue;
        }
        let Some(found) = resolve_in_view(&rows[..index], root, &row.target) else {
            return Err(linked(&row.target, work_dst, "more than 40 links in a row"));
        };
        if found.through_host_link {
            return Err(linked(
                &row.target,
                work_dst,
                &format!("it leads to {}", found.path.display()),
            ));
        }
    }
    Ok(())
}

/// `SANDBOX_059` für `target`; der Satz sagt, ob der Verweis im Projekt liegt
/// oder aus den Einstellungen der Sandbox kommt.
fn linked(target: &Path, work_dst: &Path, how: &str) -> Diagnostic {
    let why = if target.starts_with(work_dst) {
        format!(
            "{} in the project folder is a link ({how}); the sandbox masks that path, and it \
             cannot do so safely through this link, so no sandbox started. Replace the link in \
             the project with the file or folder itself, or remove it",
            target.display()
        )
    } else {
        format!(
            "the sandbox would mount onto {}, and on this computer that path is a link ({how}); \
             bwrap does not mount onto a link, so no sandbox started. Name the path the link \
             points to in the sandbox settings instead",
            target.display()
        )
    };
    Diagnostic::builder(SANDBOX_059, Severity::Blocking)
        .why(why)
        .build()
}

/// Der Hinweis im Plan, wenn eine Maske im Projekt entfällt, weil ihr Pfad
/// auf einen Ort außerhalb des Projekts zeigt (GitHub #346).
#[must_use]
pub fn dropped_mask(target: &Path) -> Diagnostic {
    Diagnostic::builder(SANDBOX_059, Severity::Warning)
        .why(format!(
            "{} in the project folder is a link to a place outside the project; nothing of the \
             project lies there, so the sandbox mounts no mask over it, and the agent could \
             replace the link. The path is listed as unprotected",
            target.display()
        ))
        .build()
}

/// Die Einhängung, die `path` in der Sandbox bestimmt: die letzte, deren
/// Ziel `path` oder ein Verzeichnis darüber ist. Eine spätere Einhängung
/// weiter oben verdeckt eine frühere darunter.
fn covering<'a>(rows: &'a [PolicyRow], path: &Path) -> Option<&'a PolicyRow> {
    rows.iter().rev().find(|row| path.starts_with(&row.target))
}

/// Der Ort auf dem Host, den `prefix` unter dem Bind `source` auf `target`
/// zeigt.
fn host_path(root: &Path, source: &Path, target: &Path, prefix: &Path) -> PathBuf {
    let below = prefix.strip_prefix(target).unwrap_or(Path::new(""));
    let source = under_root(root, source);
    if below.as_os_str().is_empty() {
        source
    } else {
        source.join(below)
    }
}

/// `path` unter `root`.
fn under_root(root: &Path, path: &Path) -> PathBuf {
    root.join(path.strip_prefix("/").unwrap_or(path))
}

#[cfg(test)]
#[path = "trust_store/tests.rs"]
mod tests;
