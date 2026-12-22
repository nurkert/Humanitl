//! Die entfallene Isolationsstufe mit Podman (GitHub #297, ADR-0031).
//!
//! Bis GitHub #297 gab es zwischen bubblewrap und dem eigenen Kern eine dritte
//! Wahl, eine Container-Engine. Sie teilte den Kern des Rechners wie
//! bubblewrap und bot dieselbe Stufe `namespaces`. Eine Wahl, die jemand
//! damals gespeichert hat, lädt weiter; hier steht, womit jeder Start sie
//! ablehnt: `SANDBOX_057`, mit einem Schritt zu einer Stufe, die es gibt.
//! Nie nimmt ein Start still eine andere.
//!
//! [`refuse_removed_level`] kennt die Herkunft der Wahl und nennt den Ort, an
//! dem sie sich ändern lässt. Wo ein Aufrufer nur die Gruppe `sandbox` hat,
//! lehnt [`crate::choose_backend`] dieselbe Wahl ohne diesen Ort ab.

use std::path::Path;

use humanitl_config::{
    MinIsolation, Origin, RemovedRuntime, Resolved, SandboxBackendName, SandboxRef,
};
use humanitl_core::diagnostics::codes::SANDBOX_057;
use humanitl_core::shell::shell_path;
use humanitl_core::{Diagnostic, FixAction, Severity};

/// Der Name der entfallenen Stufe in `sandbox.backend` und im Sandbox-Profil.
/// Kein Backend; er wird nur noch gelesen.
pub const REMOVED_BACKEND: &str = "podman";

/// Der Schlüssel der Wahl.
const BACKEND_KEY: &str = "sandbox.backend";

/// Was jeder Text über die Entfernung sagt.
const WHY: &str = "this version no longer has the Podman isolation level: it shared the kernel of \
                   this computer like bubblewrap and added no stronger boundary";

/// Ob dieses System den eigenen Kern als zweiten Ausweg hat.
const OWN_KERNEL_OFFERED: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));

/// Der Satz mit den Auswegen, die es auf diesem System gibt.
fn ways() -> String {
    let same = crate::PLATFORM_BACKEND_NAME;
    if !OWN_KERNEL_OFFERED {
        return format!(
            "Choose {same:?}, the backend of this system; the start never switches on its own"
        );
    }
    format!(
        "Choose {same:?}, the backend of this system, or \"{}\", the isolation level \"Own \
         kernel\"; the start never switches on its own",
        crate::VM_BACKEND
    )
}

/// Das Backend, das der Vorschlag nennt: ein eigener Kern, wo ihn die
/// Untergrenze oder die alte Laufzeit verlangt, sonst das des Systems. Immer
/// ein Name und nie `auto`, damit die Datei danach sagt, was gewählt ist.
/// `None`, wo ein eigener Kern verlangt ist und es ihn hier nicht gibt
/// (`offered`): Ein schwächeres Backend schlägt der Befund nie vor.
const fn replacement(needs_own_kernel: bool, offered: bool) -> Option<&'static str> {
    match (needs_own_kernel, offered) {
        (true, true) => Some(crate::VM_BACKEND),
        (true, false) => None,
        (false, _) => Some(crate::PLATFORM_BACKEND_NAME),
    }
}

/// Der Schritt, der die Wahl dort ändert, wo sie gilt: Ein Wert in
/// `config.toml` wirkte nicht, solange eine Ebene darüber einen anderen setzt.
/// Ohne Ersatz (`value`) nur ein Befehl, der zeigt, wer den eigenen Kern
/// verlangt. Eine Projektwahl ändert man im Projekt, mit dem Ordner im Befehl.
fn fix_for(origin: Option<&Origin>, value: Option<&str>, folder: Option<&Path>) -> FixAction {
    let show = |key: &str| FixAction::CopyCommand(format!("humanitl config get --origin {key}"));
    match (origin, value) {
        (Some(Origin::ProjectChoice), _) => FixAction::CopyCommand(folder.map_or_else(
            || "humanitl settings".to_owned(),
            |folder| format!("humanitl settings --project {}", shell_path(folder)),
        )),
        (Some(Origin::Cli), _) => FixAction::CopyCommand("humanitl sandbox backends".to_owned()),
        (_, None) => show("sandbox.min_isolation"),
        (Some(Origin::Env(key)), Some(value)) => FixAction::SetEnv {
            key: key.clone(),
            value: value.to_owned(),
        },
        (
            Some(Origin::ProfileGlobal(_) | Origin::ProfileProject(_) | Origin::Policy(_)),
            Some(_),
        ) => show(BACKEND_KEY),
        (
            Some(Origin::Default | Origin::Global | Origin::ProfileBuiltin(_)) | None,
            Some(value),
        ) => FixAction::ChangeSetting {
            key: BACKEND_KEY.to_owned(),
            value: value.to_owned(),
        },
    }
}

/// Lehnt eine Konfiguration ab, die noch die entfallene Stufe wählt.
///
/// Drei Fälle: `sandbox.backend` nennt sie; eine Laufzeit von ihr steht noch
/// da, die eine Stufe verlangte ([`Resolved::removed_runtime`]), und
/// `sandbox.backend` ist `auto`; oder diese Laufzeit verlangt aus der Umgebung
/// oder von der Kommandozeile einen eigenen Kern, und das genannte Backend hat
/// keinen. Umgebung und Kommandozeile gelten für genau diesen Start, also ist
/// der Wunsch so frisch wie das Backend. Aus einer Datei ist mit einem
/// genannten Backend neu gewählt; der Rest ist dann nur ein entfallener
/// Schlüssel (`CONFIG_005`).
///
/// # Errors
///
/// `SANDBOX_057`.
pub fn refuse_removed_level(resolved: &Resolved) -> Result<(), Diagnostic> {
    let sandbox = &resolved.config.sandbox;
    let origin = resolved.origin(BACKEND_KEY);
    let own_kernel = resolved
        .removed_runtime
        .as_ref()
        .is_some_and(|runtime| runtime.own_kernel);
    let named = match (&sandbox.backend, &resolved.removed_runtime) {
        (SandboxBackendName::Removed, _) => format!(
            "{BACKEND_KEY} = \"{REMOVED_BACKEND}\" ({})",
            origin.map_or_else(|| Origin::Default.label(), Origin::label)
        ),
        (SandboxBackendName::Auto, Some(runtime)) => {
            format!(
                "sandbox.podman.runtime ({}) still asks for it",
                runtime.origin.label()
            )
        }
        (backend, Some(runtime)) => {
            return refuse_less_than_asked(crate::backend_name(*backend), runtime);
        }
        (_, None) => return Ok(()),
    };
    let floor = sandbox.min_isolation;
    let value = replacement(
        own_kernel || floor == MinIsolation::Kernel,
        OWN_KERNEL_OFFERED,
    );
    let none = if value.is_none() {
        ". This system has no isolation level \"Own kernel\", which your settings ask for, so no \
         other choice is offered here"
    } else {
        ""
    };
    Err(Diagnostic::builder(SANDBOX_057, Severity::Blocking)
        .why(format!("{named}, and {WHY}. {}{none}", ways()))
        .fix(fix_for(origin, value, sandbox.work_dir.as_deref()))
        .build())
}

/// Ein Rest der Laufzeit neben einem genannten Backend: abgelehnt nur, wenn er
/// für diesen Start einen eigenen Kern verlangt und `backend` keinen hat.
fn refuse_less_than_asked(backend: &str, runtime: &RemovedRuntime) -> Result<(), Diagnostic> {
    let fix = match &runtime.origin {
        Origin::Env(key) => format!("unset {key}"),
        Origin::Cli => "humanitl sandbox backends".to_owned(),
        _ => return Ok(()),
    };
    if !runtime.own_kernel || backend == crate::VM_BACKEND {
        return Ok(());
    }
    Err(Diagnostic::builder(SANDBOX_057, Severity::Blocking)
        .why(format!(
            "sandbox.podman.runtime ({}) asks for an own kernel, {BACKEND_KEY} = \"{backend}\" \
             shares the kernel of this computer, and {WHY}. Remove the old value to keep \
             \"{backend}\". {}",
            runtime.origin.label(),
            ways()
        ))
        .fix(FixAction::CopyCommand(fix))
        .build())
}

/// `SANDBOX_057` für eine Gruppe `sandbox`, deren Herkunft der Aufrufer nicht
/// kennt.
pub(crate) fn chosen(sandbox: &SandboxRef) -> Diagnostic {
    let value = replacement(
        sandbox.min_isolation == MinIsolation::Kernel,
        OWN_KERNEL_OFFERED,
    );
    Diagnostic::builder(SANDBOX_057, Severity::Blocking)
        .why(format!(
            "{BACKEND_KEY} = \"{REMOVED_BACKEND}\", and {WHY}. {}",
            ways()
        ))
        .fix(fix_for(None, value, None))
        .build()
}

/// `SANDBOX_057` für ein Sandbox-Profil, das die entfallene Stufe verlangt.
pub(crate) fn required_by_the_profile() -> Diagnostic {
    Diagnostic::builder(SANDBOX_057, Severity::Blocking)
        .why(format!(
            "the sandbox profile requires backend = \"{REMOVED_BACKEND}\", and {WHY}. Set \
             [sandbox] backend in the profile to \"{}\", which requires none, or choose the \
             bundled profile; the start never switches on its own",
            crate::AUTO_BACKEND
        ))
        .fix(FixAction::ChangeSetting {
            key: "sandbox.profile".to_owned(),
            value: "default".to_owned(),
        })
        .build()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_config::{Env, Sources, load};

    use super::*;

    fn refused(resolved: &Resolved) -> Diagnostic {
        let err = refuse_removed_level(resolved).expect_err("the removed level starts nothing");
        assert_eq!(err.code.as_str(), "SANDBOX_057", "{}", err.why);
        assert_eq!(err.severity, Severity::Blocking);
        assert!(
            err.why.contains(crate::PLATFORM_BACKEND_NAME),
            "{}",
            err.why
        );
        assert_eq!(
            err.why.contains(crate::VM_BACKEND),
            OWN_KERNEL_OFFERED,
            "{}",
            err.why
        );
        err
    }

    fn setting(value: &str) -> FixAction {
        FixAction::ChangeSetting {
            key: BACKEND_KEY.to_owned(),
            value: value.to_owned(),
        }
    }

    fn from_file(text: &str) -> Resolved {
        let dir = tempfile::tempdir().expect("tempdir");
        let global = dir.path().join("config.toml");
        std::fs::write(&global, text).expect("written");
        load(&Sources {
            global_toml: Some(global),
            ..Sources::empty()
        })
        .expect("an old file loads")
    }

    /// Eine gespeicherte Wahl startet nichts, aus keiner Ebene, und der
    /// Vorschlag ändert sie dort, wo sie steht.
    ///
    /// Mutationsbeweis: Gibt `refuse_removed_level` für `Removed` `Ok`, fällt
    /// der erste Fall.
    #[test]
    fn a_saved_choice_is_refused_with_the_step_that_changes_it_where_it_stands() {
        let saved = from_file("[sandbox]\nbackend = \"podman\"\n");
        let err = refused(&saved);
        assert_eq!(err.fix, Some(setting(crate::PLATFORM_BACKEND_NAME)));
        assert!(err.why.contains("config.toml"), "{}", err.why);

        let key = "HUMANITL_SANDBOX__BACKEND";
        let env = load(&Sources::empty().with_env(Env::from_pairs([(key, "podman")])))
            .expect("the environment loads");
        assert_eq!(
            refused(&env).fix,
            Some(FixAction::SetEnv {
                key: key.to_owned(),
                value: crate::PLATFORM_BACKEND_NAME.to_owned(),
            })
        );

        let cli = load(&Sources::empty().with_cli([(BACKEND_KEY, "podman")])).expect("cli loads");
        assert!(matches!(refused(&cli).fix, Some(FixAction::CopyCommand(_))));

        let mut project = saved;
        project
            .origins
            .insert(BACKEND_KEY.to_owned(), Origin::ProjectChoice);
        assert_eq!(
            refused(&project).fix,
            Some(FixAction::CopyCommand("humanitl settings".to_owned()))
        );
        project.config.sandbox.work_dir = Some("/home/x/a b".into());
        assert_eq!(
            refused(&project).fix,
            Some(FixAction::CopyCommand(
                "humanitl settings --project '/home/x/a b'".to_owned()
            ))
        );
    }

    /// Verlangt die Untergrenze oder die alte Laufzeit einen eigenen Kern,
    /// schlägt der Befund keine schwächere Stufe vor.
    #[test]
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn a_wish_for_an_own_kernel_is_never_answered_with_less() {
        for text in [
            "[sandbox]\nbackend = \"podman\"\nmin_isolation = \"kernel\"\n",
            "[sandbox]\nbackend = \"podman\"\n[sandbox.podman]\nruntime = \"krun\"\n",
            "[sandbox.podman]\nruntime = \"krun\"\n",
        ] {
            assert_eq!(
                refused(&from_file(text)).fix,
                Some(setting(crate::VM_BACKEND)),
                "{text}"
            );
        }
    }

    /// Wo es keinen eigenen Kern gibt, bietet der Befund keinen schwächeren
    /// Wert zum Schreiben an.
    #[test]
    fn without_an_own_kernel_nothing_weaker_is_offered() {
        assert_eq!(replacement(true, true), Some(crate::VM_BACKEND));
        assert_eq!(replacement(true, false), None);
        assert_eq!(
            replacement(false, false),
            Some(crate::PLATFORM_BACKEND_NAME)
        );
        for origin in [
            None,
            Some(Origin::Global),
            Some(Origin::Env("KEY".to_owned())),
        ] {
            assert!(matches!(
                fix_for(origin.as_ref(), None, None),
                FixAction::CopyCommand(_)
            ));
        }
    }

    /// Verlangt die Umgebung oder die Kommandozeile für diesen Start einen
    /// eigenen Kern, startet kein genanntes Backend ohne einen; ein Rest in
    /// der Datei hält neben einem genannten Backend nichts auf.
    ///
    /// Mutationsbeweis: Gibt `refuse_less_than_asked` immer `Ok`, startet der
    /// erste Fall mit geteiltem Kern.
    #[test]
    fn a_wish_for_an_own_kernel_from_this_start_is_not_met_by_a_named_backend() {
        let key = "HUMANITL_SANDBOX__PODMAN__RUNTIME";
        let runtime = "sandbox.podman.runtime";
        let platform = crate::PLATFORM_BACKEND_NAME;
        let env = |backend: &str| {
            load(
                &Sources::empty()
                    .with_env(Env::from_pairs([(key, "krun")]))
                    .with_cli([(BACKEND_KEY, backend)]),
            )
            .expect("loads")
        };
        let err = refused(&env(platform));
        assert_eq!(
            err.fix,
            Some(FixAction::CopyCommand(format!("unset {key}")))
        );
        refuse_removed_level(&env(crate::VM_BACKEND)).expect("an own kernel");
        let cli = load(&Sources::empty().with_cli([(BACKEND_KEY, platform), (runtime, "krun")]))
            .expect("loads");
        refused(&cli);
        refuse_removed_level(&from_file(&format!(
            "[sandbox]\nbackend = {platform:?}\n[sandbox.podman]\nruntime = \"krun\"\n"
        )))
        .expect("chosen again in the file");
    }

    /// Ein Rest der Laufzeit hält nur an, solange niemand ein Backend nennt.
    ///
    /// Mutationsbeweis: Ohne den Zweig für `Auto` startete der erste Fall
    /// still das Backend des Systems.
    #[test]
    fn a_leftover_runtime_refuses_only_until_a_backend_is_named() {
        let key = "HUMANITL_SANDBOX__PODMAN__RUNTIME";
        let wish = |backend: &str| {
            load(
                &Sources::empty()
                    .with_env(Env::from_pairs([(key, "crun")]))
                    .with_cli([(BACKEND_KEY, backend)]),
            )
            .expect("loads")
        };
        refused(&wish("auto"));
        refuse_removed_level(&wish("bwrap")).expect("chosen again");
        refuse_removed_level(&wish(crate::VM_BACKEND)).expect("chosen again");
        // Aus einer Datei stellte `crun` nur ein.
        refuse_removed_level(&from_file("[sandbox.podman]\nruntime = \"crun\"\n"))
            .expect("a preset asks for nothing");
        refuse_removed_level(&from_file("")).expect("nothing left");
    }
}
