//! Die Handbuchseiten: `humanitl(1)` und eine Seite je Unterkommando
//! (GitHub #137).
//!
//! `--help` zeigt seit #137 nur, was man braucht, um den nächsten Befehl zu
//! tippen; die lange Referenz steht hier. Die Seiten entstehen mit
//! `clap_mangen` aus derselben `clap`-Struktur wie `--help` ([`cli::command`]),
//! dazu kommen auf `humanitl(1)` die Abschnitte, die `clap` nicht kennt:
//! Beschreibung von Sessions und Entscheidungen, die Konfigurations-Flags je
//! Abschnitt des Schemas mit ihrer englischen Beschreibung
//! ([`config_en`]), Umgebung, Dateien, Exit-Codes, Beispiele und Verweise.
//!
//! Die Seiten liegen erzeugt unter `docs/man/` im Repository, damit jedes
//! Paket sie ohne einen Lauf des Programms einpacken kann (auch beim
//! Kreuzbau). `make man` (oder `cargo xtask man`) schreibt sie neu, der Test
//! `man_pages_in_sync` vergleicht sie, und `cargo xtask docs --check` im
//! CI-Job `parity-check` fährt genau diesen Test. Reproduzierbar: kein Datum
//! und keine Version in der Seite, denn der Release-Lauf stempelt die Version
//! erst in CI, und eine Seite mit Version oder Datum wäre in jedem Paketbau
//! eine andere.
//!
//! Wo keine Man-Datenbank ist (`AppImage`, macOS), gibt `humanitl --man
//! [BEFEHL ...]` die Seite als roff aus ([`requested`], [`page`]).

pub mod config_en;

use std::ffi::OsString;
use std::io;

use clap::Command;
use clap_mangen::Man;
use clap_mangen::roff::{Inline, Roff, bold, italic, roman};
use humanitl_config::schema;

use crate::cli;

#[cfg(test)]
/// Das Verzeichnis der Seiten, vom Repository aus gesehen.
pub const OUTPUT: &str = "docs/man";

/// Der Schalter, mit dem `humanitl --man` eine Seite ausgibt.
pub const MAN_FLAG: &str = "--man";

/// Die Quelle im Kopf jeder Seite (`.TH`), ohne Version: siehe Moduldoku.
const SOURCE: &str = "Humanitl";

/// Der Name des Handbuchs im Kopf jeder Seite.
const MANUAL: &str = "Humanitl Manual";

#[cfg(test)]
/// Eine erzeugte Seite: Dateiname (`humanitl-sandbox-check.1`) und roff-Text.
#[derive(Debug)]
pub struct Page {
    /// Der Dateiname unter [`OUTPUT`].
    pub file: String,
    /// Die Seite als roff.
    pub text: String,
}

/// Die Kommandozeile, wie die Seiten sie beschreiben: ohne das eingebaute
/// Unterkommando `help`, das keine eigene Seite braucht.
fn man_command() -> Command {
    let mut cmd = plain_backticks(cli::command().disable_help_subcommand(true));
    cmd.build();
    cmd
}

/// Die Hilfetexte schreiben Befehle, Schlüssel und Werte in Backticks.
/// `clap_mangen` setzt Text wörtlich, eine Seite zeigte sonst die Backticks.
/// Die Beschreibung eines Befehls rendert [`description_of`] selbst und
/// macht daraus fett; im Namen, in der Liste der Unterkommandos und bei den
/// Schaltern fallen die Backticks weg.
fn plain_backticks(cmd: Command) -> Command {
    let mut cmd = cmd.mut_args(|arg| {
        let help = arg.get_help().map(|text| text.to_string().replace('`', ""));
        let long = arg
            .get_long_help()
            .map(|text| text.to_string().replace('`', ""));
        let mut arg = arg;
        if let Some(help) = help {
            arg = arg.help(help);
        }
        if let Some(long) = long {
            arg = arg.long_help(long);
        }
        arg
    });
    if let Some(about) = cmd.get_about().map(ToString::to_string) {
        if cmd.get_long_about().is_none() {
            cmd = cmd.long_about(about.clone());
        }
        cmd = cmd.about(about.replace('`', ""));
    }
    cmd.mut_subcommands(plain_backticks)
}

/// DESCRIPTION einer Seite aus dem langen Text des Befehls: Absätze als
/// Fließtext mit fetten Backtick-Stellen, ein eingerückter Block (eine
/// Tabelle wie die der Präfixtaste) so, wie er steht.
fn description_of(cmd: &Command) -> Roff {
    let mut roff = Roff::new();
    roff.control("SH", ["DESCRIPTION"]);
    let text = cmd
        .get_long_about()
        .or_else(|| cmd.get_about())
        .map(ToString::to_string)
        .unwrap_or_default();
    for block in text.split("\n\n").filter(|block| !block.trim().is_empty()) {
        if block.lines().any(|line| line.starts_with(' ')) {
            roff.control("PP", [] as [&str; 0]);
            roff.control("nf", [] as [&str; 0]);
            for line in block.lines() {
                roff.text(inline(line));
            }
            roff.control("fi", [] as [&str; 0]);
        } else {
            paragraph(&mut roff, &block.replace('\n', " "));
        }
    }
    roff
}

#[cfg(test)]
/// Alle Seiten: zuerst `humanitl.1`, dann je Unterkommando eine, in
/// Deklarationsreihenfolge und rekursiv.
///
/// # Errors
///
/// Nur wenn `clap_mangen` beim Schreiben in den Puffer scheitert oder kein
/// UTF-8 liefert; beides kommt bei einem Puffer im Speicher nicht vor.
pub fn pages() -> io::Result<Vec<Page>> {
    let root = man_command();
    let mut pages = vec![Page {
        file: page_file(&root),
        text: render_root(&root)?,
    }];
    collect(&root, &mut pages)?;
    Ok(pages)
}

#[cfg(test)]
/// Die Seiten unterhalb von `cmd`.
fn collect(cmd: &Command, pages: &mut Vec<Page>) -> io::Result<()> {
    for sub in visible_subcommands(cmd) {
        pages.push(Page {
            file: page_file(sub),
            text: render_subcommand(sub, cmd)?,
        });
        collect(sub, pages)?;
    }
    Ok(())
}

/// Die Unterkommandos, die eine Seite bekommen.
fn visible_subcommands(cmd: &Command) -> impl Iterator<Item = &Command> {
    cmd.get_subcommands().filter(|sub| !sub.is_hide_set())
}

/// Der Name einer Seite ohne Abschnitt: `humanitl-sandbox-check`.
fn page_name(cmd: &Command) -> String {
    cmd.get_display_name()
        .unwrap_or_else(|| cmd.get_name())
        .to_owned()
}

#[cfg(test)]
/// Der Dateiname einer Seite: `humanitl-sandbox-check.1`.
fn page_file(cmd: &Command) -> String {
    format!("{}.1", page_name(cmd))
}

/// Der Kopf einer Seite mit fester Quelle und ohne Datum.
fn man_of(cmd: &Command) -> Man {
    Man::new(cmd.clone()).source(SOURCE).manual(MANUAL)
}

/// Ob `humanitl --man [BEFEHL ...]` aufgerufen wurde, und wenn ja, mit
/// welchen Wörtern: `humanitl --man sandbox check` gibt `["sandbox",
/// "check"]`.
///
/// Der Schalter steht vor `clap`, weil jeder andere Aufruf ein Unterkommando
/// braucht; er gilt nur als erstes Argument. `--help` nennt ihn nicht, die
/// Handbuchseite und `docs/cli.md` tun es.
#[must_use]
pub fn requested(argv: &[OsString]) -> Option<Vec<String>> {
    if argv.get(1).is_none_or(|first| first != MAN_FLAG) {
        return None;
    }
    Some(
        argv.iter()
            .skip(2)
            .map(|word| word.to_string_lossy().into_owned())
            .collect(),
    )
}

/// Die Seite zu den Wörtern eines Befehls: keine Wörter ist `humanitl(1)`,
/// `["sandbox", "check"]` ist `humanitl-sandbox-check(1)`. `None`, wenn es
/// den Befehl nicht gibt.
///
/// # Errors
///
/// Nur wenn `clap_mangen` beim Schreiben in den Puffer scheitert oder kein
/// UTF-8 liefert.
pub fn page(words: &[String]) -> io::Result<Option<String>> {
    let root = man_command();
    if words.is_empty() {
        return render_root(&root).map(Some);
    }
    let mut parent = &root;
    let mut cmd = &root;
    for word in words {
        let Some(sub) = visible_subcommands(cmd).find(|sub| sub.get_name() == word) else {
            return Ok(None);
        };
        parent = cmd;
        cmd = sub;
    }
    render_subcommand(cmd, parent).map(Some)
}

/// Der Vorspann, den `roff` vor jedes Stück schreibt; auf einer Seite genügt
/// er einmal.
const PREAMBLE: &str = ".ie \\n(.g .ds Aq \\(aq\n.el .ds Aq '\n";

/// Schreibt die Teile einer Seite in einen Puffer und gibt ihn als Text.
fn render_with(parts: impl FnOnce(&mut Vec<u8>) -> io::Result<()>) -> io::Result<String> {
    let mut buffer = Vec::new();
    parts(&mut buffer)?;
    String::from_utf8(buffer)
        .map(|text| tidy(&text))
        .map_err(io::Error::other)
}

/// Räumt die Ausgabe von `clap_mangen` auf: den Vorspann nur einmal, und den
/// Kopf `.TH` mit einem leeren Datum in Anführungszeichen. `clap_mangen`
/// schreibt das leere Datum als Lücke, und `groff` nähme dann die Quelle als
/// Datum. Ein Satzzeichen, das allein zwischen Leerzeichen steht (die Taste
/// `?` in der Tabelle der Präfixtaste), bekommt `\&` dahinter, damit `groff`
/// darin kein Satzende sieht.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut seen = false;
    while let Some(at) = rest.find(PREAMBLE) {
        out.push_str(&rest[..at]);
        if !seen {
            out.push_str(PREAMBLE);
            seen = true;
        }
        rest = &rest[at + PREAMBLE.len()..];
    }
    out.push_str(rest);
    out.lines()
        .map(|line| match line.strip_prefix(".TH ") {
            Some(head) => {
                let title = head.split_whitespace().next().unwrap_or_default();
                format!(".TH {title} 1 \"\" {SOURCE} \"{MANUAL}\"\n")
            }
            None if line.starts_with('.') => format!("{line}\n"),
            None => {
                let mut line = line.to_owned();
                for mark in [" ? ", " . ", " ! "] {
                    let marked = format!("{}\\& ", mark.trim_end());
                    line = line.replace(mark, &marked);
                }
                format!("{line}\n")
            }
        })
        .collect()
}

/// Hängt eigenen roff-Text an den Puffer.
fn push_roff(buffer: &mut Vec<u8>, roff: &Roff) -> io::Result<()> {
    roff.to_writer(buffer)
}

/// `humanitl(1)`: der Teil aus `clap` und die geschriebenen Abschnitte.
fn render_root(root: &Command) -> io::Result<String> {
    let man = man_of(root);
    render_with(|buffer| {
        man.render_title(buffer)?;
        man.render_name_section(buffer)?;
        man.render_synopsis_section(buffer)?;
        push_roff(buffer, &description())?;
        man.render_options_section(buffer)?;
        man.render_subcommands_section(buffer)?;
        push_roff(buffer, &configuration_overrides())?;
        push_roff(buffer, &environment())?;
        push_roff(buffer, &files())?;
        push_roff(buffer, &exit_status())?;
        push_roff(buffer, &examples())?;
        push_roff(buffer, &see_also_root())
    })
}

/// Die Seite eines Unterkommandos, mit dem Verweis auf die Seite darüber.
fn render_subcommand(cmd: &Command, parent: &Command) -> io::Result<String> {
    let man = man_of(cmd);
    render_with(|buffer| {
        man.render_title(buffer)?;
        man.render_name_section(buffer)?;
        man.render_synopsis_section(buffer)?;
        push_roff(buffer, &description_of(cmd))?;
        if cmd.get_arguments().any(|arg| !arg.is_hide_set()) {
            man.render_options_section(buffer)?;
        }
        if visible_subcommands(cmd).next().is_some() {
            man.render_subcommands_section(buffer)?;
        }
        if cmd.get_after_long_help().is_some() || cmd.get_after_help().is_some() {
            man.render_extra_section(buffer)?;
        }
        let mut see_also = Roff::new();
        see_also.control("SH", ["SEE ALSO"]);
        let mut refs = vec![bold("humanitl"), roman("(1)")];
        if parent.get_display_name().is_some() {
            refs.push(roman(", "));
            refs.push(bold(page_name(parent)));
            refs.push(roman("(1)"));
        }
        see_also.text(refs);
        push_roff(buffer, &see_also)
    })
}

/// Ein Absatz Fließtext. Was in Backticks steht (`humanitl go`,
/// `hold.timeout_secs`), wird fett: ein Befehl, ein Schlüssel, ein Wert.
fn paragraph(roff: &mut Roff, text: &str) {
    roff.control("PP", [] as [&str; 0]);
    roff.text(inline(text));
}

/// Text mit Backticks als roff-Stücke: gerade Stücke normal, ungerade fett.
fn inline(text: &str) -> Vec<Inline> {
    text.split('`')
        .enumerate()
        .filter(|(_, piece)| !piece.is_empty())
        .map(|(index, piece)| {
            if index % 2 == 1 {
                bold(piece)
            } else {
                roman(piece)
            }
        })
        .collect()
}

/// Ein Eintrag mit Kopfzeile (`.TP`): `head` als roff-Stücke, `body` als
/// Fließtext mit Backticks.
fn tagged(roff: &mut Roff, head: Vec<Inline>, body: &str) {
    roff.control("TP", [] as [&str; 0]);
    roff.text(head);
    roff.text(inline(body));
}

/// DESCRIPTION: was Humanitl ist, Sessions und Entscheidungen.
fn description() -> Roff {
    let mut roff = Roff::new();
    roff.control("SH", ["DESCRIPTION"]);
    for text in [
        "Humanitl runs an AI agent in a sandbox and moderates its network traffic. Every \
         request the agent sends goes through a local proxy of the background service \
         (`humanitld`). A rule allows it, blocks it or asks a person; a request without a \
         rule waits for a decision.",
        "`humanitl` is a thin client of the background service: every command calls it or \
         reads a local file, and formats the answer. The result goes to stdout, a \
         diagnostic with what went wrong, why and how to fix it goes to stderr; with \
         `--json` both are one JSON value on stdout.",
    ] {
        paragraph(&mut roff, text);
    }
    roff.control("SS", ["Sessions"]);
    for text in [
        "A session is one agent in one project folder, inside a sandbox. `humanitl go` \
         starts an agent in a project folder and hands it this terminal; `humanitl run` \
         starts a session in the current directory. A project folder may be written \
         directly or through a working copy (`sandbox.mode`): with a working copy, the \
         changes of the agent wait after the session until you apply or discard them \
         (`humanitl sandbox changes`).",
        "When the terminal of `humanitl go` closes, the session keeps running in the \
         background (`terminal.on_close`). `humanitl go` in the same folder, `humanitl \
         sandbox attach` or the app open it again; `humanitl sessions` shows it.",
    ] {
        paragraph(&mut roff, text);
    }
    roff.control("SS", ["Decisions"]);
    for text in [
        "A request that waits for a decision appears in the app, in the view Decisions \
         over the agent's terminal (the prefix key, then `i`), and under `humanitl \
         intercept`. Allow sends it, block refuses it, and either can become a rule \
         (`humanitl rules`). A request nobody decides ends after `hold.timeout_secs`. \
         Where the question is asked is `hold.ask_mode`.",
        "Every request and every decision is recorded (`humanitl flows`) and written to \
         the tamper-evident log (`humanitl audit verify`).",
    ] {
        paragraph(&mut roff, text);
    }
    roff
}

/// CONFIGURATION OVERRIDES: jeder Schlüssel des Schemas, je Abschnitt.
fn configuration_overrides() -> Roff {
    let mut roff = Roff::new();
    roff.control("SH", ["CONFIGURATION OVERRIDES"]);
    for text in [
        "Every key of the configuration schema can be set for one invocation with a flag \
         of its own: `hold.timeout_secs` becomes `--hold-timeout-secs`. These flags work \
         with every command, before or after it, and `--help` does not list them. A \
         boolean flag without a value means `true`; `--KEY=false` switches it off.",
        "A flag wins over the environment (`HUMANITL_*`, see ENVIRONMENT), which wins over \
         a profile and `config.toml`, which win over the defaults. `humanitl config get \
         KEY --origin` shows which source a value comes from, `humanitl config schema` \
         prints the schema with types and defaults. A table without fixed keys has no \
         flag; it is set in `config.toml` or the environment.",
    ] {
        paragraph(&mut roff, text);
    }
    let flags = cli::flags();
    let mut section = "";
    for field in schema::leaves() {
        let top = field.path.split('.').next().unwrap_or_default();
        if top != section {
            section = top;
            roff.control("SS", [section]);
        }
        let description = config_en::description(&field.path).unwrap_or_default();
        let default = field.default_literal();
        let env = env_name(&field.path);
        let Some(flag) = flags.iter().find(|flag| flag.path == field.path) else {
            let body = format!(
                "{description} Only in `config.toml` and the environment (`{env}`); \
                 there is no flag."
            );
            tagged(&mut roff, vec![bold(field.path.as_str())], &body);
            continue;
        };
        let mut head = vec![bold(format!("--{}", flag.long))];
        if let Some(allowed) = flag.allowed.as_ref() {
            head.push(roman(" "));
            head.push(italic(allowed.join("|")));
        } else if flag.boolean {
            head.push(roman("[="));
            head.push(italic("true|false"));
            head.push(roman("]"));
        } else {
            head.push(roman(" "));
            head.push(italic("VALUE"));
        }
        if let Some(short) = flag.short {
            head.push(roman(", "));
            head.push(bold(format!("--{short}")));
        }
        let kind = field.type_label.trim();
        let body = format!(
            "{description} Key `{}`, type {kind}, default `{default}`, environment `{env}`.",
            field.path
        );
        tagged(&mut roff, head, &body);
    }
    roff
}

/// Die Umgebungsvariable eines Schema-Pfads: `hold.timeout_secs` wird
/// `HUMANITL_HOLD__TIMEOUT_SECS`.
fn env_name(path: &str) -> String {
    format!("HUMANITL_{}", path.to_uppercase().replace('.', "__"))
}

/// ENVIRONMENT.
fn environment() -> Roff {
    let mut roff = Roff::new();
    roff.control("SH", ["ENVIRONMENT"]);
    for (name, text) in [
        (
            "HUMANITL_SECTION__KEY",
            "Sets a configuration key, named as its path in capitals with `__` between the \
             levels: `hold.timeout_secs` is `HUMANITL_HOLD__TIMEOUT_SECS`. A flag wins over \
             it; it wins over a profile and `config.toml`. An unknown key in the environment \
             is a warning, not an error.",
        ),
        (
            "XDG_CONFIG_HOME, XDG_DATA_HOME, XDG_RUNTIME_DIR",
            "Where the configuration, the data and the socket of the background service \
             live (see FILES).",
        ),
        ("VISUAL, EDITOR", "The editor of `humanitl config edit`."),
        (
            "NO_COLOR",
            "Output without colour, also the loading animation of `humanitl go`.",
        ),
    ] {
        tagged(&mut roff, vec![bold(name)], text);
    }
    roff
}

/// FILES, wie in `docs/CONFIG.md` „Pfade".
fn files() -> Roff {
    let mut roff = Roff::new();
    roff.control("SH", ["FILES"]);
    for (path, text) in [
        (
            "$XDG_CONFIG_HOME/humanitl/config.toml",
            "The configuration.",
        ),
        ("$XDG_CONFIG_HOME/humanitl/rules.yaml", "The rules."),
        (
            "$XDG_CONFIG_HOME/humanitl/profiles/NAME.toml",
            "Your profiles (`--profile NAME`).",
        ),
        (
            "PROJECT/.humanitl/profile.toml",
            "The profile in the repository of a project; it may set only the keys the \
             schema admits for a project.",
        ),
        (
            "$XDG_DATA_HOME/humanitl/",
            "The recording (`humanitl.db`, `blobs/`), the tamper-evident log \
             (`audit/audit.jsonl`), the local CA (`ca/`) and the agents installed in \
             isolation.",
        ),
        (
            // terms: keep: the file name of the socket
            "$XDG_RUNTIME_DIR/humanitl/daemon.sock",
            "The socket of the background service; without `XDG_RUNTIME_DIR`, \
             `/run/user/UID` applies.",
        ),
    ] {
        tagged(&mut roff, vec![bold(path)], text);
    }
    paragraph(
        &mut roff,
        "`humanitl config paths` prints the directories of this computer, on macOS under \
         `~/Library`. `humanitl daemon logs` shows the log of the background service.",
    );
    roff
}

/// EXIT STATUS, wie in `backlog/CONVENTIONS.md` 3.8.
fn exit_status() -> Roff {
    let mut roff = Roff::new();
    roff.control("SH", ["EXIT STATUS"]);
    for (code, text) in [
        ("0", "The command did what it says."),
        (
            "1",
            "A user error; the diagnostic on stderr says what and why.",
        ),
        ("2", "The background service is not reachable."),
        ("3", "A sandbox isolation check failed."),
        (
            "4",
            "A security violation, for example an authority mismatch.",
        ),
        ("10", "`humanitl rules test`: the request would be blocked."),
        (
            "11",
            "`humanitl rules test`: the request would wait for a decision.",
        ),
    ] {
        tagged(&mut roff, vec![bold(code)], text);
    }
    paragraph(
        &mut roff,
        "`humanitl run` and `humanitl go` pass on the exit code of the agent; a signal \
         becomes 128 + n. A failing command writes a diagnostic block to stderr, or with \
         `--json` one line of JSON to stdout.",
    );
    roff
}

/// EXAMPLES.
fn examples() -> Roff {
    let mut roff = Roff::new();
    roff.control("SH", ["EXAMPLES"]);
    for (command, text) in [
        (
            "humanitl daemon install && humanitl sandbox check",
            "Set up the background service and check the sandbox on this computer.",
        ),
        (
            "humanitl go claude",
            "Start Claude Code in the current folder and land in its terminal.",
        ),
        (
            "humanitl claude",
            "The same as humanitl go claude; at a terminal, Claude Code is installed and \
             signed in first when it is not yet, after one question.",
        ),
        (
            "humanitl run --ask terminal -- bash",
            "A shell in the sandbox; requests wait for a decision in this terminal.",
        ),
        (
            "humanitl --hold-timeout-secs 60 run",
            "A session whose requests wait at most one minute for a decision.",
        ),
        (
            "humanitl rules add --action allow --host '**.github.com'",
            "Allow every request to GitHub from now on.",
        ),
        (
            "humanitl help sandbox",
            "The short help of one command; `man humanitl-sandbox` is the long one.",
        ),
    ] {
        tagged(&mut roff, vec![bold(command)], text);
    }
    roff
}

/// SEE ALSO von `humanitl(1)`.
fn see_also_root() -> Roff {
    let mut roff = Roff::new();
    roff.control("SH", ["SEE ALSO"]);
    paragraph(
        &mut roff,
        "Each command has a page of its own, such as `humanitl-go`(1) and \
         `humanitl-sandbox-check`(1). Without a man database, as from the AppImage or on \
         macOS, `humanitl --man [COMMAND ...]` prints a page as roff: `humanitl --man | \
         man -l -` on Linux, `humanitl --man | mandoc -a` on macOS. `--man` must be the \
         first argument: `humanitl --man sandbox check` prints `humanitl-sandbox-check`(1).",
    );
    paragraph(
        &mut roff,
        "The documentation of Humanitl: `https://github.com/nurkert/Humanitl/tree/main/docs`.",
    );
    roff
}

/// Fällt bei einem deutschen Wort in `text`: Umlaute, ß und die häufigsten
/// Funktionswörter. Für die Seiten hier und für `--help` in [`crate::cli`].
#[cfg(test)]
#[allow(clippy::panic, reason = "a test helper")]
pub(crate) fn assert_no_german(name: &str, text: &str) {
    const WORDS: &[&str] = &[
        "und", "oder", "nicht", "der", "das", "wird", "ist", "mit", "für", "eine", "einen", "auf",
        "wenn", "nur", "auch", "werden", "soll", "Sitzung",
    ];
    assert!(
        !text.contains(['ä', 'ö', 'ü', 'Ä', 'Ö', 'Ü', 'ß']),
        "{name} contains an umlaut or a sharp s"
    );
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        assert!(
            !WORDS.contains(&word),
            "{name} contains the German word {word:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeSet;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use clap_mangen::roff::Roff;
    use humanitl_config::schema;

    use super::{OUTPUT, PREAMBLE, assert_no_german, config_en, inline, page, pages, requested};

    /// Das Verzeichnis der Seiten im Repository.
    fn man_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .join(OUTPUT)
    }

    /// Die Seiten auf der Platte sind die, die aus der `clap`-Struktur
    /// entstehen; mit `UPDATE_MAN_PAGES=1` schreibt der Test sie neu und
    /// löscht Seiten, die es nicht mehr gibt.
    #[test]
    fn man_pages_in_sync() {
        let dir = man_dir();
        let pages = pages().unwrap();
        let expected: BTreeSet<String> = pages.iter().map(|page| page.file.clone()).collect();
        let on_disk: BTreeSet<String> = std::fs::read_dir(&dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.ends_with(".1"))
                    .collect()
            })
            .unwrap_or_default();

        if std::env::var_os("UPDATE_MAN_PAGES").is_some() {
            std::fs::create_dir_all(&dir).unwrap();
            for stale in on_disk.difference(&expected) {
                std::fs::remove_file(dir.join(stale)).unwrap();
            }
            for page in &pages {
                let path = dir.join(&page.file);
                if std::fs::read_to_string(&path).ok().as_deref() != Some(page.text.as_str()) {
                    std::fs::write(&path, &page.text).unwrap();
                }
            }
            return;
        }

        assert_eq!(
            on_disk, expected,
            "docs/man/ holds other pages than the command line has; run `make man`"
        );
        for page in &pages {
            let current = std::fs::read_to_string(dir.join(&page.file)).unwrap();
            assert!(
                current == page.text,
                "docs/man/{} is stale; run `make man` and commit the result",
                page.file
            );
        }
    }

    /// Eine Seite je Unterkommando, auch tief geschachtelt, und keine für
    /// das eingebaute `help`.
    #[test]
    fn every_subcommand_has_a_page() {
        let files: BTreeSet<String> = pages().unwrap().into_iter().map(|page| page.file).collect();
        for file in [
            "humanitl.1",
            "humanitl-run.1",
            "humanitl-go.1",
            "humanitl-sandbox.1",
            "humanitl-sandbox-check.1",
            "humanitl-llm-key-set.1",
        ] {
            assert!(files.contains(file), "{file} missing");
        }
        assert!(
            !files.iter().any(|file| file.contains("-help")),
            "no page for the built-in help: {files:?}"
        );
    }

    /// Ein Text so, wie er als Fließtext auf einer Seite steht.
    fn rendered(text: &str) -> String {
        let mut roff = Roff::new();
        roff.text(inline(text));
        let mut buffer = Vec::new();
        roff.to_writer(&mut buffer).unwrap();
        String::from_utf8(buffer)
            .unwrap()
            .replace(PREAMBLE, "")
            .trim_end()
            .to_owned()
    }

    /// Jeder Schlüssel des Schemas steht mit seiner englischen Beschreibung
    /// auf `humanitl(1)`, und jeder Eintrag der englischen Tabelle gehört
    /// zu einem Schlüssel des Schemas.
    #[test]
    fn every_schema_key_has_an_english_description() {
        let root = page(&[]).unwrap().unwrap();
        let mut used = BTreeSet::new();
        for field in schema::leaves() {
            let text = config_en::description(&field.path)
                .unwrap_or_else(|| panic!("{} has no English description", field.path));
            used.insert(config_en::entry_key(&field.path));
            assert!(
                root.contains(&rendered(&format!("`{}`", field.path))),
                "{} is missing from humanitl(1)",
                field.path
            );
            let expected = rendered(text);
            assert!(
                root.contains(&expected),
                "the description of {} is missing from humanitl(1): {expected}",
                field.path
            );
        }
        let entries: BTreeSet<String> = config_en::descriptions().keys().cloned().collect();
        let stale: Vec<_> = entries.difference(&used).collect();
        assert!(
            stale.is_empty(),
            "English descriptions without a schema key: {stale:?}"
        );
    }

    /// Keine deutschen Wörter auf einer Seite.
    #[test]
    fn no_german_text_in_the_pages() {
        for page in pages().unwrap() {
            assert_no_german(&page.file, &page.text);
        }
    }

    /// Die Exit-Codes aus `backlog/CONVENTIONS.md` 3.8 stehen auf
    /// `humanitl(1)`, seit `--help` sie nicht mehr zeigt.
    #[test]
    fn the_root_page_documents_the_exit_codes() {
        let root = page(&[]).unwrap().unwrap();
        assert!(root.contains(".SH \"EXIT STATUS\""));
        for code in ["0", "1", "2", "3", "4", "10", "11"] {
            assert!(
                root.contains(&format!(".TP\n\\fB{code}\\fR\n")),
                "exit code {code} is missing"
            );
        }
    }

    /// Reproduzierbar: kein Datum, keine Version im Kopf einer Seite.
    #[test]
    fn the_pages_carry_no_date_and_no_version() {
        for page in pages().unwrap() {
            let head = page
                .text
                .lines()
                .find(|line| line.starts_with(".TH"))
                .unwrap();
            assert!(
                head.contains("\"\" Humanitl \"Humanitl Manual\""),
                "{}: {head}",
                page.file
            );
            assert!(!page.text.contains(".SH VERSION"), "{}", page.file);
        }
    }

    /// `humanitl --man` gilt nur als erstes Argument.
    #[test]
    fn man_is_requested_only_as_the_first_argument() {
        let argv = |words: &[&str]| -> Vec<OsString> { words.iter().map(OsString::from).collect() };
        assert_eq!(requested(&argv(&["humanitl", "--man"])), Some(vec![]));
        assert_eq!(
            requested(&argv(&["humanitl", "--man", "sandbox", "check"])),
            Some(vec!["sandbox".to_owned(), "check".to_owned()])
        );
        assert_eq!(requested(&argv(&["humanitl", "run", "--man"])), None);
        assert_eq!(requested(&argv(&["humanitl"])), None);
        assert!(
            page(&["sandbox".to_owned(), "check".to_owned()])
                .unwrap()
                .is_some()
        );
        assert!(
            page(&["sandbox".to_owned(), "nope".to_owned()])
                .unwrap()
                .is_none()
        );
    }

    /// `groff -man -ww -z` rendert jede Seite ohne Warnung. Ohne groff (macOS)
    /// wird der Test übersprungen, in der CI unter Linux nicht.
    #[test]
    fn groff_renders_every_page_without_warnings() {
        let groff = Command::new("groff").arg("--version").output();
        if groff.is_err() {
            assert!(
                !(cfg!(target_os = "linux") && std::env::var_os("CI").is_some()),
                "groff is missing on a Linux CI runner"
            );
            eprintln!("SKIP: groff not found");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut failures = Vec::new();
        for page in pages().unwrap() {
            let path = dir.path().join(&page.file);
            std::fs::write(&path, &page.text).unwrap();
            let output = Command::new("groff")
                .args(["-man", "-ww", "-z"])
                .arg(&path)
                .env("LC_ALL", "C")
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !output.status.success() || !stderr.trim().is_empty() {
                failures.push(format!("{}: {stderr}", page.file));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
