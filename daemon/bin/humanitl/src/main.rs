//! Kommandozeile: dünner gRPC-Client des Dienstes. Nur Verdrahtung, keine Fachlogik.
//!
//! `humanitl` ist erstklassig (ADR-013): Alles, was die Oberfläche kann, geht
//! auch von hier, und die Escape-Tests und das Demo-Skript nehmen denselben
//! Weg wie später der Nutzer. Was der Daemon kann, ruft die Kommandozeile über
//! gRPC ab; sie entscheidet nichts selbst (ADR-018). Die einzige Ausnahme sind
//! die drei `sandbox`-Kommandos, solange es die `Sandbox`-RPC nicht gibt; der
//! Grund steht in [`cmd::sandbox`] und in `backlog/CONVENTIONS.md` 4.12.
//!
//! Zwei Ausgabewege, immer beide bedient: `stdout` trägt das Ergebnis,
//! `stderr` trägt die Befunde. Mit `--json` wandert der Befund als eine Zeile
//! JSON nach `stdout`, damit ein Skript ihn ohne Textsuche lesen kann. Der
//! Exit-Code folgt `backlog/CONVENTIONS.md` 3.8; die Zuordnung steht in
//! [`cmd::exit_code`], und die Handbuchseite `humanitl(1)` schreibt sie hin
//! ([`man`], GitHub #137).
#![forbid(unsafe_code)]
#![deny(missing_docs)]

// Die Kommandozeile baut nie mit der Umgehung der Zulassung (HUM-431); siehe
// `humanitl_sandbox::UNADMITTED_BACKENDS_BUILT`.
const _: () = assert!(
    !humanitl_sandbox::UNADMITTED_BACKENDS_BUILT,
    "humanitl must not be built with the admission bypass of humanitl-sandbox (HUM-431)"
);

mod ask_terminal;
mod cli;
// Nur der Generator für `docs/reference/cli.md` und seine Prüfung (HUM-059);
// im Binary hat er keine Aufgabe.
#[cfg(test)]
mod cli_docs;
mod cmd;
// Die Handbuchseiten und `humanitl --man` (GitHub #137).
mod man;
// Nur die Tabelle für `cargo xtask docs` und ihre Prüfung gegen `clap`
// (HUM-078); im Binary hat sie keine Aufgabe.
#[cfg(test)]
mod parity;
// Die Präfixtaste im Terminal einer Sitzung mit ihrer Tabelle (GitHub #10).
mod prefix;
mod render;
// Die Ladeanimation von `humanitl go` (HUM-496).
mod splash;
mod status_text;
mod tty;
// Die Bildschirme im Terminal (GitHub #6): seit GitHub #7 die Einstellungen.
// Erststart von `go`, Interceptor und Hilfe der Präfixtaste kommen mit ihren
// eigenen Issues; bis dahin bleiben Teile des Fundaments ungenutzt.
#[allow(
    dead_code,
    unused_imports,
    reason = "the first screens arrive with their own issues (ADR-0024)"
)]
mod tui;

use std::process::ExitCode;

use clap::error::ErrorKind;
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction, Severity};

use crate::cli::{Cmd, Invocation};
use crate::cmd::{Context, EXIT_OK, EXIT_USER, Failure, ProfileMeaning};
use crate::render::Renderer;

/// Exit code when the reader of `stdout` went away, as a shell reports a
/// process ended by `SIGPIPE` (128 + 13).
const EXIT_PIPE: i32 = 141;

/// `humanitl doctor | head -5` closes the pipe early. Rust ignores `SIGPIPE`,
/// so the next `println!` panics with "failed printing to stdout: Broken pipe".
/// A reader that stopped reading is a normal end, not a crash (HUM-285):
/// this hook ends the process quietly with [`EXIT_PIPE`] for exactly that
/// panic and leaves every other panic to the default hook. Resetting the
/// signal instead would need `unsafe`, which this crate forbids.
fn end_quietly_when_stdout_closes() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let text = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or_default();
        if text.starts_with("failed printing to stdout") && text.contains("os error 32") {
            std::process::exit(EXIT_PIPE);
        }
        default(info);
    }));
}

fn main() -> ExitCode {
    end_quietly_when_stdout_closes();
    let argv: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if let Some(words) = man::requested(&argv) {
        return print_man_page(&words);
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            // Wie in [`report_usage`]: Ob `--json` gilt, steht in den rohen
            // Argumenten, denn gelesen ist die Kommandozeile hier noch nicht.
            let json = std::env::args_os().any(|arg| arg == "--json");
            Renderer::new(json, 0, false).diagnostic(&runtime_diagnostic(&error));
            return ExitCode::from(EXIT_USER);
        }
    };
    let code = runtime.block_on(async {
        let invocation = match cli::parse(std::env::args_os()) {
            Ok(invocation) => invocation,
            Err(error) => {
                // `humanitl` ohne ein Wort danach: an einem Terminal eines
                // Rechners, der noch nicht eingerichtet ist, das Angebot der
                // Einrichtung (GitHub #240); sonst die Hilfe wie vorher.
                if argv.len() == 1
                    && let Some(code) = Box::pin(offer_setup()).await
                {
                    return Ok(code);
                }
                return Err(report_usage(&error, &argv));
            }
        };
        // Auf dem Heap: Die Zukunft trägt die aufgelöste Konfiguration, und
        // seit den Schlüsseln und Optionen je Agent (GitHub #199) liegt sie
        // über der Grenze von `clippy::large_futures`.
        Ok(Box::pin(dispatch(invocation)).await)
    });
    // **Die Laufzeit wird nicht abgewartet, sondern im Hintergrund
    // fallengelassen.** `sandbox attach` liest die Tastatur über
    // `tokio::io::stdin`, und das ist ein blockierender Lesevorgang in einem
    // Thread der Laufzeit. Beim gewöhnlichen Fallenlassen wartet die Laufzeit
    // auf solche Threads: Nach `SIGTERM` gab der Befehl das Terminal zurück
    // und blieb dann für immer stehen, weil niemand mehr eine Taste drückte
    // (gemessen am 2026-09-07, `tests/tty.rs`). `run --ask terminal` hat das
    // Problem nicht -- sein Leser ist ein eigener Thread mit `poll`
    // (`cmd/moderate.rs`) --, und die Stelle hier gilt trotzdem für beide.
    // Alles, was zu tun war, ist an dieser Stelle getan: die Sitzung ist
    // gestoppt, das Terminal steht wieder, die Ausgabe ist geschrieben.
    runtime.shutdown_background();
    match code {
        Ok(code) => ExitCode::from(code),
        Err(exit) => exit,
    }
}

/// `humanitl --man [BEFEHL ...]`: die Handbuchseite als roff auf stdout, für
/// ein System ohne Man-Datenbank (`AppImage`, macOS). Ein unbekannter Befehl
/// ist ein Aufruffehler wie jeder andere.
fn print_man_page(words: &[String]) -> ExitCode {
    let json = std::env::args_os().any(|arg| arg == "--json");
    match man::page(words) {
        Ok(Some(page)) => {
            print!("{page}");
            ExitCode::from(EXIT_OK)
        }
        Ok(None) => {
            let command = std::iter::once("humanitl")
                .chain(words.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" ");
            let diagnostic = Diagnostic::builder(codes::CLI_004, Severity::Error)
                .why(format!("there is no manual page for `{command}`"))
                .fix(FixAction::CopyCommand("humanitl --man".to_owned()))
                .build();
            Renderer::new(json, 0, false).diagnostic(&diagnostic);
            ExitCode::from(EXIT_USER)
        }
        Err(error) => {
            let diagnostic = Diagnostic::builder(codes::CLI_004, Severity::Error)
                .why(format!("the manual page could not be rendered: {error}"))
                .build();
            Renderer::new(json, 0, false).diagnostic(&diagnostic);
            ExitCode::from(EXIT_USER)
        }
    }
}

/// Das Angebot der Einrichtung für ein nacktes `humanitl`
/// ([`cmd::setup::offer`]).
async fn offer_setup() -> Option<u8> {
    let ctx = Context::new(
        Vec::new(),
        None,
        None,
        ProfileMeaning::Session,
        Renderer::new(false, 0, false),
    );
    cmd::setup::offer(&ctx).await
}

/// Der Befund, wenn nicht einmal die Laufzeit entsteht.
fn runtime_diagnostic(error: &std::io::Error) -> Diagnostic {
    Diagnostic::builder(codes::CLI_006, Severity::Error)
        .why(format!("humanitl could not start its runtime: {error}"))
        .build()
}

/// Meldet, was `clap` beim Lesen der Kommandozeile gefunden hat.
///
/// `--help` und `--version` sind kein Fehler: sie gehen nach `stdout` und
/// enden mit 0. Alles andere ist ein Fehler des Aufrufers und wird ein
/// Diagnostic wie jeder andere Fehler der CLI, mit `--json` als eine Zeile auf
/// stdout; Exit 1, nicht die 2 von `clap`: die 2 gehört hier dem nicht
/// erreichbaren Daemon (`backlog/CONVENTIONS.md` 3.8). Ob `--json` gesetzt war,
/// muss aus den rohen Argumenten kommen, weil das Parsen gerade gescheitert ist.
fn report_usage(error: &clap::Error, argv: &[std::ffi::OsString]) -> ExitCode {
    if matches!(
        error.kind(),
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
    ) {
        let _ = error.print();
        return ExitCode::from(EXIT_OK);
    }
    let json = std::env::args_os().any(|arg| arg == "--json");
    Renderer::new(json, 0, false).diagnostic(&usage_diagnostic(error, argv));
    ExitCode::from(EXIT_USER)
}

/// Der Parse-Fehler von `clap` als Diagnostic: die erste nicht leere Zeile
/// der Meldung als Grund, `humanitl --help` als Abhilfe.
///
/// Ein unbekanntes erstes Wort, zu dem `clap` kein ähnliches Unterkommando
/// kennt und das einer Kennung eines eingebauten Agenten nahe ist, bekommt
/// den Hinweis auf die Liste der Agenten (GitHub #242): Code und Exit-Code
/// bleiben die eines jeden Aufruffehlers, und jedes andere Wort behält die
/// Abhilfe von heute.
fn usage_diagnostic(error: &clap::Error, argv: &[std::ffi::OsString]) -> Diagnostic {
    let mut why = error
        .to_string()
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map_or_else(
            || "the command line could not be read".to_owned(),
            |line| line.trim_start_matches("error: ").to_owned(),
        );
    let mut fix = "humanitl --help";
    if looks_like_an_agent(error, argv) {
        why.push_str(
            "; an agent starts with humanitl <agent>, and humanitl agents status lists the agents",
        );
        fix = "humanitl agents status";
    }
    Diagnostic::builder(codes::CLI_004, Severity::Error)
        .why(why)
        .fix(FixAction::CopyCommand(fix.to_owned()))
        .build()
}

/// Ob `clap` das erste Wort der Zeile als unbekanntes Unterkommando
/// abgelehnt hat, ohne ein ähnliches zu kennen, und das Wort einer Kennung
/// eines eingebauten Agenten nahe ist: höchstens zwei Zeichen Abstand (bei
/// einer kurzen Kennung wie `pi` höchstens die Hälfte ihrer Länge), oder der
/// Anfang einer Kennung.
fn looks_like_an_agent(error: &clap::Error, argv: &[std::ffi::OsString]) -> bool {
    use clap::error::ContextKind;

    let Some(word) = cli::unknown_subcommand(error) else {
        return false;
    };
    if error.get(ContextKind::SuggestedSubcommand).is_some()
        || first_word(argv).is_none_or(|first| first != word)
    {
        return false;
    }
    let word = word.to_ascii_lowercase();
    humanitl_sandbox::agent::AdapterRegistry::builtin()
        .ids()
        .iter()
        .any(|id| {
            (word.len() >= 2 && id.starts_with(word.as_str()))
                || distance(&word, id) <= 2.min(id.len() / 2)
        })
}

/// Der Abstand nach Levenshtein: Einfügen, Löschen, Ersetzen je eins.
fn distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (i, a) in left.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, b) in right.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(a != *b));
            diagonal = above;
        }
    }
    row[right.len()]
}

/// Das erste Wort nach den globalen Schaltern: das, an dem `clap` das
/// Unterkommando sucht. Jeder Schalter der obersten Ebene, der einen Wert
/// nimmt, nimmt ohne `=` das Wort danach; welche das sind, sagt `clap`.
fn first_word(argv: &[std::ffi::OsString]) -> Option<String> {
    let command = cli::command();
    let takes_value = |flag: &str| {
        command.get_arguments().any(|arg| {
            arg.get_action().takes_values()
                && (flag.strip_prefix("--").is_some_and(|long| {
                    arg.get_long() == Some(long)
                        || arg
                            .get_all_aliases()
                            .is_some_and(|aliases| aliases.contains(&long))
                }) || (flag.len() == 2
                    && flag.starts_with('-')
                    && arg.get_short().is_some_and(|short| flag.ends_with(short))))
        })
    };
    let mut words = argv.iter().skip(1).map(|arg| arg.to_string_lossy());
    while let Some(word) = words.next() {
        if word.starts_with('-') {
            if !word.contains('=') && takes_value(&word) {
                words.next();
            }
            continue;
        }
        return Some(word.into_owned());
    }
    None
}

/// Führt das Unterkommando aus und macht aus seinem Ergebnis einen Exit-Code.
async fn dispatch(invocation: Invocation) -> u8 {
    let global = invocation.cli.global;
    let render = Renderer::new(global.json, global.verbose, global.quiet);
    let ctx = Context::new(
        invocation.config,
        global.config,
        global.profile,
        profile_means(&invocation.cli.cmd),
        render,
    );

    match run(&ctx, invocation.cli.cmd).await {
        Ok(code) => code,
        Err(failure) => {
            ctx.render.diagnostic(&failure.diagnostic);
            failure.exit
        }
    }
}

/// Was `--profile` in diesem Aufruf benennt.
///
/// Eine Regel je Unterkommando, nicht eine, die von der Platte abhängt: Unter
/// `humanitl sandbox` meint `--profile` das bwrap-Profil unter
/// `profiles/sandbox/` (so rufen die Escape-Tests und `tests/e2e` es auf),
/// überall sonst das Profil der Sitzung. Wer unter `sandbox` das Sitzungsprofil
/// meint, setzt es über seine Konfigurations-Flags; wer unter `run` das
/// bwrap-Profil meint, schreibt `--sandbox-profile`.
///
/// `sandbox plan` ist die Ausnahme unter `sandbox` und spricht wie `run`
/// (HUM-400): Es zeigt, was ein `humanitl run` bekäme, und nimmt deshalb
/// dessen Flags; `--profile` ist dort das Profil der Sitzung, das auch einen
/// Server wählen kann, und das Profil des Sandbox-Backends heißt
/// `--sandbox-profile`.
const fn profile_means(cmd: &Cmd) -> ProfileMeaning {
    match cmd {
        Cmd::Sandbox {
            cmd: crate::cli::SandboxCmd::Plan,
        } => ProfileMeaning::Session,
        Cmd::Sandbox { .. } => ProfileMeaning::Sandbox,
        _ => ProfileMeaning::Session,
    }
}

/// Das Unterkommando selbst.
async fn run(ctx: &Context, command: Cmd) -> Result<u8, Failure> {
    match command {
        Cmd::Sandbox { cmd } => cmd::sandbox::run(ctx, &cmd).await,
        Cmd::Daemon { cmd } => cmd::daemon::run(ctx, &cmd).await,
        Cmd::Doctor(args) => cmd::doctor::run(ctx, &args).await,
        Cmd::Llm { cmd } => cmd::llm::run(ctx, &cmd).await,
        Cmd::Flows { cmd } => cmd::flows::run(ctx, &cmd).await,
        Cmd::Sessions { cmd } => cmd::sessions::run(ctx, cmd.as_ref()).await,
        Cmd::Rules { cmd } => cmd::rules::run(ctx, &cmd).await,
        Cmd::Config { cmd } => cmd::config::run(ctx, &cmd).await,
        Cmd::Run(args) => cmd::run::run(ctx, &args).await,
        Cmd::Go(args) => cmd::go::run(ctx, &args).await,
        Cmd::Audit { cmd } => cmd::audit::run(ctx, &cmd).await,
        Cmd::Update { cmd } => cmd::update::run(ctx, &cmd).await,
        Cmd::Intercept { cmd } => cmd::intercept::run(ctx, &cmd).await,
        Cmd::Egress { cmd } => cmd::egress::run(ctx, &cmd).await,
        Cmd::Agents { cmd } => cmd::agents::run(ctx, &cmd).await,
        Cmd::Projects { cmd } => cmd::projects::run(ctx, &cmd).await,
        Cmd::App(args) => cmd::app::run(ctx, &args).await,
        Cmd::Settings(args) => cmd::settings::run(ctx, &args).await,
        Cmd::Setup(args) => cmd::setup::run(ctx, &args).await,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use crate::cli::{Cmd, ConfigCmd};
    use crate::cmd::ProfileMeaning;

    use super::{profile_means, usage_diagnostic};

    /// Die Abhilfe eines Aufruffehlers für `argv`.
    fn fix_for(argv: &[&str]) -> String {
        let error = crate::cli::parse(argv.iter().copied()).expect_err("an error");
        let argv: Vec<std::ffi::OsString> = argv.iter().map(Into::into).collect();
        let found = usage_diagnostic(&error, &argv);
        assert_eq!(found.code, humanitl_core::diagnostics::codes::CLI_004);
        match found.fix {
            Some(humanitl_core::FixAction::CopyCommand(command)) => command,
            other => panic!("{other:?}"),
        }
    }

    /// Ein unbekanntes erstes Wort, das wie ein Agent aussieht, zeigt auf die
    /// Liste der Agenten; ein Tippfehler eines Unterkommandos, ein Wort an
    /// zweiter Stelle und ein Wort mit Großbuchstaben bleiben bei der Hilfe
    /// (GitHub #242).
    ///
    /// Mutation proof: dropping the `first_word` check sends `sandbox bogus`
    /// to the list of agents and fails the second assertion.
    #[test]
    fn an_unknown_word_that_looks_like_an_agent_points_at_the_agents() {
        assert_eq!(fix_for(&["humanitl", "cluade"]), "humanitl agents status");
        assert_eq!(fix_for(&["humanitl", "open"]), "humanitl agents status");
        assert_eq!(
            fix_for(&["humanitl", "--json", "cluade", "--dir", "x"]),
            "humanitl agents status"
        );
        assert_eq!(
            fix_for(&["humanitl", "--ask", "ui", "codx"]),
            "humanitl agents status",
            "the value of a global option is no command"
        );
        assert_eq!(fix_for(&["humanitl", "frobnicate"]), "humanitl --help");
        assert_eq!(
            fix_for(&["humanitl", "ls"]),
            "humanitl --help",
            "too far from pi"
        );
        assert_eq!(
            fix_for(&["humanitl", "sandbox", "bogus"]),
            "humanitl --help"
        );
        assert_eq!(fix_for(&["humanitl", "stup"]), "humanitl --help");
    }

    /// Unter `humanitl sandbox` benennt `--profile` das Profil des
    /// Sandbox-Backends, sonst das Profil der Sitzung (`backlog/CONVENTIONS.md` 4.23).
    #[test]
    fn the_profile_flag_keeps_its_meaning_per_subcommand() {
        assert_eq!(
            profile_means(&Cmd::Config {
                cmd: ConfigCmd::Edit
            }),
            ProfileMeaning::Session
        );
        assert_eq!(
            profile_means(&Cmd::Sandbox {
                cmd: crate::cli::SandboxCmd::Check
            }),
            ProfileMeaning::Sandbox
        );
        assert_eq!(
            profile_means(&Cmd::Sandbox {
                cmd: crate::cli::SandboxCmd::Plan
            }),
            ProfileMeaning::Session,
            "sandbox plan previews a run and takes its flags (HUM-400)"
        );
    }
}
